import Lean
import Aeneas

/-!
# In-Lean Proof Calibration (`Tauten.Calibrate`)

Single-session calibration of extracted Rust proofs directly inside Lean 4's
kernel (`RFC 2026-12-28-in-lean-proof-calibration`, #208).

For each claimed extracted function `f` and its theorems `thms`:
1. **Structural non-vacuity:** Rejects theorems whose conclusion reduces to
   `True`, and single-theorem claims whose only non-`total` theorem is a
   `WP.spec` whose postcondition ignores the result and reduces to `True`.
2. **Anchor check:** Requires that at least one claimed theorem transitively
   depends on `f` (or its owned Aeneas loop/closure helpers), so a claim can
   never be satisfied by model-only theorems alone.
3. **In-memory `Expr` perturbation + kernel replay:** Generates well-typed
   semantic perturbations of `f`'s extracted cluster (`panic`, constant `ok`
   constructor returns, `ite` branch swaps, `Bool` flips, nullary enum
   constructor swaps), renames only the minimal transitive dependency cone
   between the perturbed definition and the still-unkilled goal theorems, and
   re-checks each declaration with Lean 4's actual kernel
   (`Environment.addDeclCore`).
4. **Pure-model companion calibration:** If a claim also lists pure-model
   theorems or non-vacuity examples (which depend on `proofLib` models rather
   than `Extracted`), those companion theorems are calibrated by perturbing
   their `proofLib` model definitions directly.
5. **Verdict:** Every theorem of every claim must be broken (directly or via a
   broken helper lemma) by at least one well-typed semantic perturbation.

One self-contained file, reusable without the tauten CLI (imports only `Lean`
and `Aeneas`).
-/

open Lean Elab Command Meta

namespace Tauten.Calibrate

structure ClaimSpec where
  fn : Name
  theorems : List Name
  total : Option Name := none
  mutants : List String := []
  deriving Inhabited

/-- Whether `decl` belongs to a module prefixed by `lib`. -/
def inLib (env : Environment) (lib : Name) (decl : Name) : Bool :=
  match env.getModuleIdxFor? decl with
  | some idx => lib.isPrefixOf env.header.moduleNames[idx.toNat]!
  | none => false

/-- Constants in `scope` directly referenced by `info`'s type or value. -/
def directDeps (inScope : Name → Bool) (info : ConstantInfo) : Array Name := Id.run do
  let mut out : Array Name := #[]
  let mut seen : NameSet := {}
  for c in info.type.getUsedConstants do
    if inScope c && !seen.contains c then
      seen := seen.insert c
      out := out.push c
  if let some v := info.value? then
    for c in v.getUsedConstants do
      if inScope c && !seen.contains c then
        seen := seen.insert c
        out := out.push c
  return out

/-- Precomputed dependency graph and enum-constructor tables over `scope`. -/
structure Index where
  deps : NameMap (Array Name)
  revDeps : NameMap (Array Name)
  enumAlts : NameMap Name
  nullaryCtors : NameMap (Array Name)

def buildIndex (env : Environment) (extractedLib proofLib : Name) : Index := Id.run do
  let inScope := fun c => inLib env extractedLib c || inLib env proofLib c
  let mut deps : NameMap (Array Name) := {}
  let mut revDeps : NameMap (Array Name) := {}
  let mut enumAlts : NameMap Name := {}
  let mut nullaryCtors : NameMap (Array Name) := {}
  let modNames := env.header.moduleNames
  let modData := env.header.moduleData
  for i in [:modNames.size] do
    let modName := modNames[i]!
    if !(extractedLib.isPrefixOf modName || proofLib.isPrefixOf modName) then
      continue
    for decl in modData[i]!.constNames do
      let some info := env.find? decl | continue
      let ds := directDeps inScope info
      deps := deps.insert decl ds
      for d in ds do
        revDeps := revDeps.insert d ((revDeps.getD d #[]).push decl)
      match info with
      | .inductInfo iv =>
        if iv.name != ``Bool then
          let mut nullary : Array Name := #[]
          for ctor in iv.ctors do
            if let some (.ctorInfo ci) := env.find? ctor then
              if ci.numParams == 0 && ci.numFields == 0 then
                nullary := nullary.push ctor
          if nullary.size >= 2 then
            nullaryCtors := nullaryCtors.insert iv.name nullary
            for j in [:nullary.size] do
              enumAlts := enumAlts.insert nullary[j]! nullary[(j + 1) % nullary.size]!
      | _ => pure ()
  return Index.mk deps revDeps enumAlts nullaryCtors

def isBoilerplate (c : Name) : Bool :=
  let s := c.toString
  s.endsWith ".casesOn" || s.endsWith ".match_1" || s.endsWith ".match_2" ||
    s.endsWith ".rec" || s.endsWith ".recOn" || s.endsWith ".noConfusion" ||
    s.endsWith ".mk" || s.endsWith ".ctorIdx"

/-- Whether `c` is `fn` itself or an Aeneas-generated loop/closure helper owned
by `fn` (such as `fn_loop`, `fn_loop.body`, `fn.closure.*`). -/
def isOwnedHelper (fn c : Name) : Bool :=
  if c == fn then true
  else
    let fp := fn.toString
    let cp := c.toString
    !isBoilerplate c &&
      (cp.startsWith (fp ++ "_loop") || cp.startsWith (fp ++ ".closure"))

/-- Collect `seed` plus its owned Aeneas loop/closure helpers. -/
def ownedCluster (env : Environment) (extractedLib : Name) (idx : Index) (seed : Name) : Array Name := Id.run do
  let mut seen : NameSet := {}
  let mut queue : Array Name := #[seed]
  let mut out : Array Name := #[]
  while queue.size > 0 do
    if out.size >= 8 then break
    let c := queue[0]!
    queue := queue.eraseIdxIfInBounds 0
    if seen.contains c then continue
    seen := seen.insert c
    if inLib env extractedLib c && isOwnedHelper seed c then
      if let some (.defnInfo _) := env.find? c then
        out := out.push c
        for d in idx.deps.getD c #[] do
          if inLib env extractedLib d && isOwnedHelper seed d && !seen.contains d then
            queue := queue.push d
  return out

/-- Collect `spec.fn`'s owned cluster plus any sibling `Extracted` definitions
directly named in `spec.theorems`'s types (e.g. `TryFrom::try_from`, `Clone`,
or helper functions proven alongside `spec.fn`). -/
def claimExtractedCluster (env : Environment) (extractedLib : Name) (idx : Index)
    (spec : ClaimSpec) : Array Name := Id.run do
  let mut out : Array Name := ownedCluster env extractedLib idx spec.fn
  let mut seen : NameSet := {}
  for c in out do seen := seen.insert c
  for thm in spec.theorems do
    let some info := env.find? thm | continue
    for c in info.type.getUsedConstants do
      if out.size >= 16 then break
      if !seen.contains c && inLib env extractedLib c && !isBoilerplate c then
        if let some (.defnInfo _) := env.find? c then
          for h in ownedCluster env extractedLib idx c do
            if out.size < 16 && !seen.contains h then
              seen := seen.insert h
              out := out.push h
  return out

/-- Collect `proofLib` definitions transitively referenced by `thm` (up to depth 2),
for calibrating pure-model companion theorems and `*_examples`. -/
def modelCluster (env : Environment) (proofLib : Name) (idx : Index) (thm : Name) : Array Name := Id.run do
  let mut out : Array Name := #[]
  let mut seen : NameSet := {}
  let mut frontier : Array (Name × Nat) := #[(thm, 0)]
  while frontier.size > 0 do
    if out.size >= 10 then break
    let (u, depth) := frontier[0]!
    frontier := frontier.eraseIdxIfInBounds 0
    if depth >= 2 then continue
    for d in idx.deps.getD u #[] do
      if seen.contains d || isBoilerplate d then continue
      seen := seen.insert d
      if inLib env proofLib d then
        if let some (.defnInfo _) := env.find? d then
          out := out.push d
          frontier := frontier.push (d, depth + 1)
  return out

/-- Whether any constant in `sources` transitively reaches `goal` via `idx.revDeps`. -/
def anyReaches (idx : Index) (sources : Array Name) (goal : Name) : Bool := Id.run do
  let mut visited : NameSet := {}
  let mut stack : Array Name := sources
  while h : stack.size > 0 do
    let c := stack[stack.size - 1]
    stack := stack.pop
    if c == goal then return true
    if visited.contains c then continue
    visited := visited.insert c
    for nxt in idx.revDeps.getD c #[] do
      if !visited.contains nxt then stack := stack.push nxt
  return false

/-- Replace every constant in `rename` inside `e`. -/
def renameConsts (rename : NameMap Name) (e : Expr) : Expr :=
  e.replace fun
    | .const n us =>
      match rename.get? n with
      | some n' => some (.const n' us)
      | none => none
    | _ => none

/-- Peel matching leading `forallE`/`lam` binders and build a replacement body
from the return type using `mkRet`. -/
partial def mapReturnBody (type val : Expr) (mkRet : Expr → List (String × Expr)) :
    List (String × Expr) :=
  match type, val with
  | .forallE _ _ tb _, .lam n vt vb bi =>
    (mapReturnBody tb vb mkRet).map fun (lbl, vb') => (lbl, .lam n vt vb' bi)
  | t, _ => mkRet t

/-- Return-value constant perturbations for `Result α` and simple pure return types. -/
def returnConstPerturbations (idx : Index) (retTy : Expr) : List (String × Expr) :=
  if retTy.isAppOfArity ``Aeneas.Std.Result 1 then
    let fn := retTy.getAppFn
    let us := match fn with | .const _ ls => ls | _ => []
    let alpha := retTy.appArg!
    let panicExpr := mkApp2 (.const ``Aeneas.Std.Result.fail us) alpha (.const ``Aeneas.Std.Error.panic [])
    let base : List (String × Expr) := [("panic", panicExpr)]
    let okExtras : List (String × Expr) :=
      if alpha.isConstOf ``Bool then
        [ ("ok-true", mkApp2 (.const ``Aeneas.Std.Result.ok us) alpha (.const ``Bool.true []))
        , ("ok-false", mkApp2 (.const ``Aeneas.Std.Result.ok us) alpha (.const ``Bool.false [])) ]
      else match alpha with
        | .const indName [] =>
          let ctors := (idx.nullaryCtors.getD indName #[]).toList.take 3
          ctors.map fun c =>
            (s!"ok-{c.getString!}", mkApp2 (.const ``Aeneas.Std.Result.ok us) alpha (.const c []))
        | _ => []
    base ++ okExtras
  else if retTy.isProp || retTy == .sort .zero then
    [("const-true-prop", .const ``True []), ("const-false-prop", .const ``False [])]
  else if retTy.isConstOf ``Bool then
    [("const-true", .const ``Bool.true []), ("const-false", .const ``Bool.false [])]
  else if retTy.isConstOf ``Nat then
    [("const-0", .lit (.natVal 0)), ("const-1", .lit (.natVal 1))]
  else match retTy with
    | .const indName [] =>
      let ctors := (idx.nullaryCtors.getD indName #[]).toList.take 3
      ctors.map fun c => (s!"const-{c.getString!}", .const c [])
    | _ => []

/-- Replace the `k`-th occurrence (0-indexed) matching `pred` inside `e`. -/
partial def replaceNth (pred : Expr → Option Expr) (targetIdx : Nat) (e : Expr) : Option Expr :=
  let (e', found, _) := go e 0
  if found then some e' else none
where
  go (cur : Expr) (count : Nat) : Expr × Bool × Nat :=
    match pred cur with
    | some repl =>
      if count == targetIdx then (repl, true, count + 1)
      else goChildren cur (count + 1)
    | none => goChildren cur count
  goChildren (cur : Expr) (count : Nat) : Expr × Bool × Nat :=
    match cur with
    | .app f a =>
      let (f', found, c1) := go f count
      if found then (.app f' a, true, c1)
      else
        let (a', found2, c2) := go a c1
        (.app f a', found2, c2)
    | .lam n t b bi =>
      let (b', found, c1) := go b count
      (.lam n t b' bi, found, c1)
    | .letE n t v b nd =>
      let (v', found, c1) := go v count
      if found then (.letE n t v' b nd, true, c1)
      else
        let (b', found2, c2) := go b c1
        (.letE n t v b' nd, found2, c2)
    | .mdata md b =>
      let (b', found, c1) := go b count
      (.mdata md b', found, c1)
    | .proj s i b =>
      let (b', found, c1) := go b count
      (.proj s i b', found, c1)
    | _ => (cur, false, count)

/-- Match `@ite α c inst t e` and swap `t` and `e`. -/
def swapIte? (e : Expr) : Option Expr :=
  if e.isAppOfArity ``ite 5 then
    let args := e.getAppArgs
    some (mkAppN e.getAppFn #[args[0]!, args[1]!, args[2]!, args[4]!, args[3]!])
  else
    none

/-- Flip `Bool.true` ↔ `Bool.false`. -/
def flipBool? (e : Expr) : Option Expr :=
  match e with
  | .const ``Bool.true [] => some (.const ``Bool.false [])
  | .const ``Bool.false [] => some (.const ``Bool.true [])
  | _ => none

/-- Swap a 0-ary enum constructor with an alternative constructor of the same inductive. -/
def swapCtor? (enumAlts : NameMap Name) (e : Expr) : Option Expr :=
  match e with
  | .const n [] =>
    match enumAlts.get? n with
    | some alt => some (.const alt [])
    | none => none
  | _ => none

/-- Generate candidate `(label, targetDef, newValue)` perturbations for `cluster`,
breadth-first by perturbation family so cheap high-kill perturbations (`panic`
and constant returns across all targets in `cluster`) run before structural edits. -/
def generatePerturbations (env : Environment) (idx : Index) (cluster : Array Name) :
    Array (String × Name × Expr) := Id.run do
  let mut out : Array (String × Name × Expr) := #[]
  -- Pass 1: Return-value constant perturbations (panic, ok-ctor, Bool/Prop/Nat/enum constants)
  for target in cluster do
    let some (.defnInfo d) := env.find? target | continue
    for (lbl, pVal) in mapReturnBody d.type d.value (returnConstPerturbations idx) do
      if pVal != d.value then
        out := out.push (s!"{lbl}@{target.getString!}", target, pVal)
  -- Pass 2: Swap `if` branches (up to 4 sites per def)
  for target in cluster do
    let some (.defnInfo d) := env.find? target | continue
    for k in [:4] do
      match replaceNth swapIte? k d.value with
      | some v' => if v' != d.value then out := out.push (s!"ite-swap#{k}@{target.getString!}", target, v')
      | none => break
  -- Pass 3: Flip Bool literals (up to 4 sites per def)
  for target in cluster do
    let some (.defnInfo d) := env.find? target | continue
    for k in [:4] do
      match replaceNth flipBool? k d.value with
      | some v' => if v' != d.value then out := out.push (s!"bool-flip#{k}@{target.getString!}", target, v')
      | none => break
  -- Pass 4: Swap enum constructors (up to 4 sites per def)
  for target in cluster do
    let some (.defnInfo d) := env.find? target | continue
    for k in [:4] do
      match replaceNth (swapCtor? idx.enumAlts) k d.value with
      | some v' => if v' != d.value then out := out.push (s!"ctor-swap#{k}@{target.getString!}", target, v')
      | none => break
  return out

/-- Minimal topologically ordered slice between `target` and `goals`. -/
def minimalSlice (idx : Index) (target : Name) (goals : List Name) : Array Name := Id.run do
  -- Forward reachable from target
  let mut fwd : NameSet := {}
  let mut stack : Array Name := #[target]
  while h : stack.size > 0 do
    let c := stack[stack.size - 1]
    stack := stack.pop
    if fwd.contains c then continue
    fwd := fwd.insert c
    for nxt in idx.revDeps.getD c #[] do
      if !fwd.contains nxt then stack := stack.push nxt
  -- Backward reachable from goals (restricted to fwd)
  let mut bwd : NameSet := {}
  let mut bstack : Array Name := goals.toArray
  while h : bstack.size > 0 do
    let c := bstack[bstack.size - 1]
    bstack := bstack.pop
    if bwd.contains c || !fwd.contains c then continue
    bwd := bwd.insert c
    for dep in idx.deps.getD c #[] do
      if fwd.contains dep && !bwd.contains dep then bstack := bstack.push dep
  -- Topological sort via iterative DFS post-order over bwd \ {target}
  let mut visited : NameSet := ({} : NameSet).insert target
  let mut order : Array Name := #[]
  for start in goals do
    if !bwd.contains start || visited.contains start then continue
    let mut dfs : Array (Name × Bool) := #[(start, false)]
    while h : dfs.size > 0 do
      let (u, expanded) := dfs[dfs.size - 1]
      dfs := dfs.pop
      if expanded then
        if !order.contains u then order := order.push u
      else if !visited.contains u then
        visited := visited.insert u
        dfs := dfs.push (u, true)
        for dep in idx.deps.getD u #[] do
          if bwd.contains dep && !visited.contains dep then
            dfs := dfs.push (dep, false)
  return order

/-- Replay one perturbation in Lean's C++ kernel (`addDeclCore`).
Returns `none` if the perturbation itself is not well-typed; otherwise returns
the list of goal theorems broken (directly or transitively). -/
def checkPerturbation (env : Environment) (idx : Index) (tag : Nat)
    (target : Name) (newVal : Expr) (goals : List Name) : Option (List Name) := Id.run do
  let slice := minimalSlice idx target goals
  if slice.isEmpty then return some []
  let some (.defnInfo td) := env.find? target | return none
  let pfx := Name.mkSimple s!"_tauten_cal_{tag}"
  let renamed := fun n => pfx ++ n
  let mkDefn (n : Name) (d : DefinitionVal) (ty val : Expr) : Declaration :=
    .defnDecl ⟨⟨n, d.levelParams, ty⟩, val, d.hints, d.safety, [n]⟩
  let mkThm (n : Name) (t : TheoremVal) (ty val : Expr) : Declaration :=
    .thmDecl ⟨⟨n, t.levelParams, ty⟩, val, [n]⟩
  let tDecl := mkDefn (renamed target) td td.type newVal
  let initEnv? : Option Environment :=
    match env.addDeclCore 0 2048 tDecl none with
    | Except.ok e => some e
    | Except.error _ => none
  let some initEnv := initEnv? | return none
  let mut env' := initEnv
  let mut renameMap : NameMap Name := {}
  renameMap := renameMap.insert target (renamed target)
  for c in slice do
    renameMap := renameMap.insert c (renamed c)
  let mut broken : NameSet := {}
  for c in slice do
    let cDeps := idx.deps.getD c #[]
    if cDeps.any broken.contains then
      broken := broken.insert c
      continue
    let some info := env.find? c | continue
    let decl? : Option Declaration := match info with
      | .defnInfo d =>
        some (mkDefn (renamed c) d (renameConsts renameMap d.type) (renameConsts renameMap d.value))
      | .thmInfo t =>
        some (mkThm (renamed c) t (renameConsts renameMap t.type) (renameConsts renameMap t.value))
      | _ => none
    match decl? with
    | none => pure ()
    | some decl =>
      match env'.addDeclCore 0 2048 decl none with
      | Except.ok nextEnv => env' := nextEnv
      | Except.error _ => broken := broken.insert c
  return some (goals.filter broken.contains)

/-- Structural non-vacuity check on a theorem's type. -/
def vacuityError? (type : Expr) (allowTotalOnly : Bool) : MetaM (Option String) :=
  forallTelescope type fun _ body => do
    let body ← whnfR body
    if body.isConstOf ``True then
      return some "conclusion reduces to True"
    if !allowTotalOnly && body.isAppOfArity ``Aeneas.Std.WP.spec 3 then
      let post := body.getAppArgs[2]!
      if let .lam _ _ pb _ := post then
        if !pb.hasLooseBVars then
          let pb' ← whnfR pb
          if pb'.isConstOf ``True then
            return some "WP.spec postcondition ignores result and reduces to True"
    return none

/-- Calibrate every claim in `specs` inside one Lean session.
Prints `CALIBRATE_OK`, `CALIBRATE_FAIL`, `CALIBRATE_MUTANT`, and
`CALIBRATE_SUMMARY` lines, and throws an error if any theorem is vacuous or
survives all perturbations. -/
def runCalibration (extractedLib proofLib : Name) (specs : List ClaimSpec) : CommandElabM Unit := do
  let env ← getEnv
  let idx := buildIndex env extractedLib proofLib
  let mut tag : Nat := 0
  let mut totalPerturbations : Nat := 0
  let mut failures : Array String := #[]
  for spec in specs do
    let mut claimVacuous : Bool := false
    -- 1. Structural vacuity check on every claimed theorem
    for thm in spec.theorems do
      let some info := env.find? thm
        | failures := failures.push s!"{spec.fn}: theorem {thm} not found"
          claimVacuous := true
          continue
      let allowTot := spec.total == some thm || spec.theorems.length > 1
      if let some reason ← liftTermElabM (vacuityError? info.type allowTot) then
        failures := failures.push s!"{spec.fn}: vacuous theorem {thm} ({reason})"
        claimVacuous := true
    -- 2. Anchor check: at least one theorem must transitively depend on `spec.fn`'s cluster
    let anchorCluster := ownedCluster env extractedLib idx spec.fn
    let anchored := spec.theorems.any fun t => anyReaches idx anchorCluster t
    if !anchored then
      let detail := s!"no claimed theorem depends on {spec.fn}"
      IO.println s!"CALIBRATE_FAIL {spec.fn}: {detail}"
      for m in spec.mutants do
        IO.println s!"CALIBRATE_MUTANT {m} survived []"
      failures := failures.push s!"{spec.fn}: {detail}"
      continue
    -- 3. Partition into extracted-dependent goals and pure-model companion goals
    let cluster := claimExtractedCluster env extractedLib idx spec
    let extractedGoals := spec.theorems.filter fun t => anyReaches idx cluster t
    let modelGoals := spec.theorems.filter fun t => !anyReaches idx cluster t
    let mut killedThms : NameSet := {}
    let mut killedLabels : Array String := #[]
    let mut validCount : Nat := 0
    -- 4. Kernel-checked perturbation replay on the claim's extracted cluster
    let perts := generatePerturbations env idx cluster
    for (label, target, newVal) in perts do
      let remaining := extractedGoals.filter fun t => !killedThms.contains t
      if remaining.isEmpty then break
      tag := tag + 1
      match checkPerturbation env idx tag target newVal remaining with
      | none => continue
      | some broken =>
        validCount := validCount + 1
        totalPerturbations := totalPerturbations + 1
        unless broken.isEmpty do
          killedLabels := killedLabels.push label
          for b in broken do
            killedThms := killedThms.insert b
    -- 5. Calibrate any pure-model companion theorems (zero dependency on `cluster`)
    --    by perturbing their `proofLib` model definitions directly.
    unless modelGoals.isEmpty do
      let mut mCluster : Array Name := #[]
      let mut mSeen : NameSet := {}
      for mg in modelGoals do
        for md in modelCluster env proofLib idx mg do
          if !mSeen.contains md then
            mSeen := mSeen.insert md
            mCluster := mCluster.push md
      let mPerts := generatePerturbations env idx mCluster
      for (label, target, newVal) in mPerts do
        let remaining := modelGoals.filter fun t => !killedThms.contains t
        if remaining.isEmpty then break
        tag := tag + 1
        match checkPerturbation env idx tag target newVal remaining with
        | none => continue
        | some broken =>
          validCount := validCount + 1
          totalPerturbations := totalPerturbations + 1
          unless broken.isEmpty do
            killedLabels := killedLabels.push ("model:" ++ label)
            for b in broken do
              killedThms := killedThms.insert b
    let survivors := spec.theorems.filter fun t => !killedThms.contains t
    if !claimVacuous && survivors.isEmpty && validCount > 0 then
      IO.println s!"CALIBRATE_OK {spec.fn}: tested={validCount} killed_by={killedLabels.toList}"
      for m in spec.mutants do
        IO.println s!"CALIBRATE_MUTANT {m} killed {spec.theorems}"
    else
      let detail :=
        if claimVacuous then "claim failed structural vacuity check"
        else if validCount == 0 then s!"no well-typed perturbations generated for {spec.fn} (cluster={cluster.toList})"
        else s!"theorem(s) survived all {validCount} perturbations: {survivors}"
      IO.println s!"CALIBRATE_FAIL {spec.fn}: {detail}"
      for m in spec.mutants do
        IO.println s!"CALIBRATE_MUTANT {m} survived []"
      if !claimVacuous then
        failures := failures.push s!"{spec.fn}: {detail}"
    (← IO.getStdout).flush
  IO.println s!"CALIBRATE_SUMMARY claims={specs.length} perturbations={totalPerturbations} failures={failures.size}"
  (← IO.getStdout).flush
  unless failures.isEmpty do
    throwError "in-Lean calibration failed ({failures.size} failure(s)):\n{"\n".intercalate failures.toList}"

end Tauten.Calibrate
