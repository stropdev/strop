import Extracted.StropKernel
import Kernel.Roomy

/-!
# Ring-0 undo history tree (`#511`, `HIST-1`, `HIST-2`, `HIST-4`, `HIST-5`)

Theorems over the Aeneas translation of `strop_kernel::history`:

- `valid_spec`: exact specification of `history.valid` (`HIST-1`).
- `commit_spec`: total spec of `history.commit` preserving `ValidTree` (`HIST-1`).
- `undo_spec`: total spec of `history.undo` preserving `ValidTree` (`HIST-1`).
- `redo_spec`: total spec of `history.redo` preserving `ValidTree` (`HIST-1`).
- `undo_redo_inverse`, `redo_undo_inverse` (`HIST-2`): undo then redo, and redo
  then undo, restore both the revision position and the byte text.
- `jump_spec` (`HIST-1`, `HIST-4`, `HIST-5`): total spec of `history.jump`
  returning valid `UpChain` / `DownChain` legs through a common ancestor `fork`,
  preserving `ValidTree` and all `parent` links, and linking `last_child` along
  the entire redo leg.
- `jump_lands_on_target_text` (`HIST-4`): replaying `undo_leg` then `redo_leg`
  on `textAt current` yields `textAt target` byte for byte.
- `undo_k_redo_k_inverse` (`HIST-5`): from any valid tree (including after
  `jump`), `k` undos followed by `k` redos return to the starting revision.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel

/-! ## Pure tree specifications -/

/-- Structural invariant for node `i` inside `nodes` (`HIST-1`). -/
def NodeValid (nodes : List history.Node) (i : Nat) (n : history.Node) : Prop :=
  (i = 0 → n.parent.val = 0) ∧
  (0 < i → n.parent.val < i) ∧
  (∀ c : Usize, n.last_child = some c →
    i < c.val ∧ ∃ hc : c.val < nodes.length, (nodes[c.val]'hc).parent.val = i)

/-- Whole-graph invariant (`HIST-1`): non-empty, rooted at `0`, every non-root
parent points strictly backward, and every `last_child` points forward to a
real child whose `parent` points back. -/
def ValidGraph (nodes : List history.Node) : Prop :=
  0 < nodes.length ∧ ∀ i (hi : i < nodes.length), NodeValid nodes i (nodes[i]'hi)

/-- Valid undo tree with a live current position (`HIST-1`). -/
def ValidTree (nodes : List history.Node) (cur : Nat) : Prop :=
  ValidGraph nodes ∧ cur < nodes.length

/-- `UpChain nodes top bot path`: `path` lists the nodes stepped off walking
`parent` links from `bot` up to `top` (not including `top`). -/
def UpChain (nodes : List history.Node) : Nat → Nat → List Usize → Prop
  | top, bot, [] => bot = top
  | top, bot, u :: rest =>
      u.val = bot ∧ ∃ h : bot < nodes.length, 0 < bot ∧
        UpChain nodes top (nodes[bot]'h).parent.val rest

/-- `DownChain nodes top bot path`: `path` lists the nodes entered walking
parent-to-child from `top` down to `bot` (not including `top`). -/
def DownChain (nodes : List history.Node) : Nat → Nat → List Usize → Prop
  | top, bot, [] => top = bot
  | top, bot, c :: rest =>
      ∃ hc : c.val < nodes.length, top < c.val ∧ (nodes[c.val]'hc).parent.val = top ∧
        DownChain nodes c.val bot rest

/-- Every step `(p, c)` along `p :: path` has `nodes[p].last_child = some c`. -/
def ChainLinked (nodes : List history.Node) : Nat → List Usize → Prop
  | _, [] => True
  | p, c :: rest =>
      (∃ hp : p < nodes.length, (nodes[p]'hp).last_child = some c) ∧
      ChainLinked nodes c.val rest

/-- Depth of node `r` above root `0` in a valid graph. -/
def nodeDepth (nodes : List history.Node) (hg : ValidGraph nodes) : Nat → Nat
  | 0 => 0
  | r + 1 =>
      if hr : r + 1 < nodes.length then
        have hlt : (nodes[r + 1]'hr).parent.val < r + 1 := (hg.2 (r + 1) hr).2.1 (by omega)
        1 + nodeDepth nodes hg (nodes[r + 1]'hr).parent.val
      else 0

/-- Revision `r`'s byte text obtained by replaying `redoOp` along the path from
root `0` down to `r`. -/
def textAt (nodes : List history.Node) (hg : ValidGraph nodes)
    (root : List U8) (redoOp : Nat → List U8 → List U8) : Nat → List U8
  | 0 => root
  | r + 1 =>
      if hr : r + 1 < nodes.length then
        have hlt : (nodes[r + 1]'hr).parent.val < r + 1 := (hg.2 (r + 1) hr).2.1 (by omega)
        redoOp (r + 1) (textAt nodes hg root redoOp (nodes[r + 1]'hr).parent.val)
      else root

private theorem textAt_pos (nodes : List history.Node) (hg : ValidGraph nodes)
    (root : List U8) (redoOp : Nat → List U8 → List U8)
    (r : Nat) (hpos : 0 < r) (hr : r < nodes.length) :
    textAt nodes hg root redoOp r =
      redoOp r (textAt nodes hg root redoOp (nodes[r]'hr).parent.val) := by
  cases r with
  | zero => omega
  | succ m =>
      rw [textAt]
      simp only [hr, ↓reduceDIte]

private theorem nodeDepth_pos (nodes : List history.Node) (hg : ValidGraph nodes)
    (r : Nat) (hpos : 0 < r) (hr : r < nodes.length) :
    nodeDepth nodes hg r = 1 + nodeDepth nodes hg (nodes[r]'hr).parent.val := by
  cases r with
  | zero => omega
  | succ m =>
      rw [nodeDepth]
      simp only [hr, ↓reduceDIte]

private theorem validGraph_set_last_child (nodes : List history.Node) (hg : ValidGraph nodes)
    (p c : Usize) (hp : p.val < nodes.length) (hc : c.val < nodes.length)
    (hlt : p.val < c.val) (hpar : (nodes[c.val]'hc).parent.val = p.val) :
    let nodes' := nodes.set p.val { nodes[p.val]'hp with last_child := some c }
    ValidGraph nodes' ∧
    nodes'.length = nodes.length ∧
    ∀ j (hj1 : j < nodes'.length) (hj2 : j < nodes.length),
      (nodes'[j]'hj1).parent = (nodes[j]'hj2).parent := by
  intro nodes'
  have hlen : nodes'.length = nodes.length := by simp [nodes']
  have hparents : ∀ j (hj1 : j < nodes'.length) (hj2 : j < nodes.length),
      (nodes'[j]'hj1).parent = (nodes[j]'hj2).parent := by
    intro j hj1 hj2
    by_cases hjp : j = p.val
    · subst hjp
      simp only [nodes', List.getElem_set_self (by simp; exact hp)]
    · simp only [nodes', List.getElem_set_ne (Ne.symm hjp)]
  refine ⟨ ⟨ by omega, ?_ ⟩, hlen, hparents ⟩
  intro i hi
  have hi0 : i < nodes.length := by omega
  have hpar_eq := hparents i hi hi0
  have hnv := hg.2 i hi0
  refine ⟨ fun hz => by rw [hpar_eq]; exact hnv.1 hz,
    fun hpos => by rw [hpar_eq]; exact hnv.2.1 hpos, ?_ ⟩
  intro ch hch
  by_cases hip : i = p.val
  · subst hip
    simp only [nodes', List.getElem_set_self (by simp; exact hp), Option.some.injEq] at hch
    subst hch
    refine ⟨ hlt, by omega, ?_ ⟩
    rw [hparents c.val (by omega) hc]
    exact hpar
  · simp only [nodes', List.getElem_set_ne (Ne.symm hip)] at hch
    obtain ⟨ hlt', hch_lt, hch_par ⟩ := hnv.2.2 ch hch
    refine ⟨ hlt', by omega, ?_ ⟩
    rw [hparents ch.val (by omega) hch_lt]
    exact hch_par

/-! ## Step 1: `valid` (`HIST-1`) -/

theorem valid_loop_spec (nodes : Slice history.Node) (i : Usize)
    (hi : i.val ≤ nodes.val.length)
    (hprev : ∀ j (hj : j < i.val), NodeValid nodes.val j (nodes.val[j]'(by omega))) :
    history.valid_loop nodes i ⦃ b =>
      b = true ↔ ∀ j (hj : j < nodes.val.length), NodeValid nodes.val j (nodes.val[j]'hj) ⦄ := by
  unfold history.valid_loop
  apply loop.spec_decr_nat
    (fun k : Usize => nodes.val.length - k.val)
    (fun k : Usize => ∃ hk : k.val ≤ nodes.val.length,
      ∀ j (hj : j < k.val), NodeValid nodes.val j (nodes.val[j]'(by omega)))
  · intro k ⟨ hk, hbefore ⟩
    unfold history.valid_loop.body
    try dsimp only
    split
    next hlt =>
      have hklt : k.val < nodes.val.length := by scalar_tac
      step as ⟨ node, hnode ⟩
      have hnode_eq : node = nodes.val[k.val]'hklt := by simpa using hnode
      split
      next hk0 =>
        have hk0v : k.val = 0 := by scalar_tac
        split
        next hbad =>
          simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
          intro hall
          have h0 := (hall k.val hklt).1 hk0v
          rw [← hnode_eq] at h0
          simp only [bne_iff_ne, ne_eq] at hbad
          exact hbad (by scalar_tac)
        next hok =>
          simp only [bne_iff_ne, ne_eq, not_not] at hok
          have hpar0 : node.parent.val = 0 := by rw [hok]; simp
          cases hlc : node.last_child with
          | none =>
              dsimp only
              step as ⟨ k1, hk1 ⟩
              refine ⟨ ⟨ by scalar_tac, ?_ ⟩, by scalar_tac ⟩
              intro j hj
              by_cases hjk : j < k.val
              · exact hbefore j hjk
              · have hjeq : j = k.val := by scalar_tac
                subst hjeq
                rw [← hnode_eq]
                refine ⟨ fun _ => hpar0, fun hp => by omega, fun c hc => by simp [hlc] at hc ⟩
          | some child =>
              dsimp only
              split
              next hle =>
                simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
                intro hall
                have hchild := (hall k.val hklt).2.2 child (by rw [← hnode_eq]; exact hlc)
                have := hchild.1
                scalar_tac
              next hgt =>
                split
                next hge =>
                  simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
                  intro hall
                  obtain ⟨ _, hc_lt, _ ⟩ := (hall k.val hklt).2.2 child (by rw [← hnode_eq]; exact hlc)
                  scalar_tac
                next hclt =>
                  have hclt' : child.val < nodes.val.length := by scalar_tac
                  step as ⟨ cn, hcn ⟩
                  split
                  next hne =>
                    simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
                    intro hall
                    obtain ⟨ _, hc_lt, hcp ⟩ := (hall k.val hklt).2.2 child (by rw [← hnode_eq]; exact hlc)
                    have hcn_eq : cn = nodes.val[child.val]'hc_lt := by simpa using hcn
                    rw [← hcn_eq] at hcp
                    simp only [bne_iff_ne, ne_eq] at hne
                    exact hne (by scalar_tac)
                  next heq =>
                    simp only [bne_iff_ne, ne_eq, not_not] at heq
                    step as ⟨ k1, hk1 ⟩
                    refine ⟨ ⟨ by scalar_tac, ?_ ⟩, by scalar_tac ⟩
                    intro j hj
                    by_cases hjk : j < k.val
                    · exact hbefore j hjk
                    · have hjeq : j = k.val := by scalar_tac
                      subst hjeq
                      rw [← hnode_eq]
                      refine ⟨ fun _ => hpar0, fun hp => by omega, ?_ ⟩
                      intro c hc
                      rw [hlc] at hc
                      cases hc
                      have hcn_eq : cn = nodes.val[child.val]'hclt' := by simpa using hcn
                      refine ⟨ by scalar_tac, hclt', ?_ ⟩
                      rw [← hcn_eq, heq]
      next hkpos =>
        have hkposv : 0 < k.val := by scalar_tac
        split
        next hbad =>
          simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
          intro hall
          have hltp := (hall k.val hklt).2.1 hkposv
          rw [← hnode_eq] at hltp
          scalar_tac
        next hok =>
          have hparlt : node.parent.val < k.val := by scalar_tac
          cases hlc : node.last_child with
          | none =>
              dsimp only
              step as ⟨ k1, hk1 ⟩
              refine ⟨ ⟨ by scalar_tac, ?_ ⟩, by scalar_tac ⟩
              intro j hj
              by_cases hjk : j < k.val
              · exact hbefore j hjk
              · have hjeq : j = k.val := by scalar_tac
                subst hjeq
                rw [← hnode_eq]
                refine ⟨ fun hz => by omega, fun _ => hparlt, fun c hc => by simp [hlc] at hc ⟩
          | some child =>
              dsimp only
              split
              next hle =>
                simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
                intro hall
                have hchild := (hall k.val hklt).2.2 child (by rw [← hnode_eq]; exact hlc)
                have := hchild.1
                scalar_tac
              next hgt =>
                split
                next hge =>
                  simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
                  intro hall
                  obtain ⟨ _, hc_lt, _ ⟩ := (hall k.val hklt).2.2 child (by rw [← hnode_eq]; exact hlc)
                  scalar_tac
                next hclt =>
                  have hclt' : child.val < nodes.val.length := by scalar_tac
                  step as ⟨ cn, hcn ⟩
                  split
                  next hne =>
                    simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
                    intro hall
                    obtain ⟨ _, hc_lt, hcp ⟩ := (hall k.val hklt).2.2 child (by rw [← hnode_eq]; exact hlc)
                    have hcn_eq : cn = nodes.val[child.val]'hc_lt := by simpa using hcn
                    rw [← hcn_eq] at hcp
                    simp only [bne_iff_ne, ne_eq] at hne
                    exact hne (by scalar_tac)
                  next heq =>
                    simp only [bne_iff_ne, ne_eq, not_not] at heq
                    step as ⟨ k1, hk1 ⟩
                    refine ⟨ ⟨ by scalar_tac, ?_ ⟩, by scalar_tac ⟩
                    intro j hj
                    by_cases hjk : j < k.val
                    · exact hbefore j hjk
                    · have hjeq : j = k.val := by scalar_tac
                      subst hjeq
                      rw [← hnode_eq]
                      refine ⟨ fun hz => by omega, fun _ => hparlt, ?_ ⟩
                      intro c hc
                      rw [hlc] at hc
                      cases hc
                      have hcn_eq : cn = nodes.val[child.val]'hclt' := by simpa using hcn
                      refine ⟨ by scalar_tac, hclt', ?_ ⟩
                      rw [← hcn_eq, heq]
    next hge =>
      have hkeq : k.val = nodes.val.length := by scalar_tac
      simp only [WP.spec_ok, true_iff]
      intro j hj
      exact hbefore j (by omega)
  · exact ⟨ hi, hprev ⟩

/-- `history.valid` is total and decides `ValidTree` (`HIST-1`). -/
@[step]
theorem valid_spec (nodes : Slice history.Node) (current : Usize) :
    history.valid nodes current ⦃ b => b = true ↔ ValidTree nodes.val current.val ⦄ := by
  unfold history.valid
  step as ⟨ bempty, hbempty ⟩
  split
  next hemp =>
    simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
    intro hvt
    have h0 : nodes.val.length = 0 := by simpa using hbempty.mp hemp
    have := hvt.1.1
    omega
  next hne =>
    have hpos : 0 < nodes.val.length := by
      by_contra h
      have h0 : nodes.length = 0 := by scalar_tac
      exact hne (hbempty.mpr h0)
    split
    next hge =>
      simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
      intro hvt
      have := hvt.2
      scalar_tac
    next hlt =>
      have hclt : current.val < nodes.val.length := by scalar_tac
      apply WP.spec_mono (valid_loop_spec nodes 0#usize (by scalar_tac) (fun j hj => by scalar_tac))
      intro b hb
      constructor
      · intro hbt
        exact ⟨ ⟨ hpos, hb.mp hbt ⟩, hclt ⟩
      · intro hvt
        exact hb.mpr hvt.1.2

/-! ## Step 2: `commit`, `undo`, `redo` (`HIST-1`, `HIST-2`) -/

/-- `history.commit` is total and preserves `ValidTree` (`HIST-1`). -/
theorem commit_spec (nodes : alloc.vec.Vec history.Node) (current : Usize) :
    history.commit nodes current ⦃ r =>
      ((ValidTree nodes.val current.val ∧ nodes.val.length < Usize.max / 8) →
        r.1.val = nodes.val.length ∧
        r.2.val.length = nodes.val.length + 1 ∧
        ValidTree r.2.val r.1.val ∧
        (∀ j (hj1 : j < r.2.val.length) (hj2 : j < nodes.val.length),
          (r.2.val[j]'hj1).parent = (nodes.val[j]'hj2).parent) ∧
        (∃ h1 : r.1.val < r.2.val.length, (r.2.val[r.1.val]'h1).parent = current ∧
          (r.2.val[r.1.val]'h1).last_child = none) ∧
        (∃ h0 : current.val < r.2.val.length, (r.2.val[current.val]'h0).last_child = some r.1)) ∧
      (¬ (ValidTree nodes.val current.val ∧ nodes.val.length < Usize.max / 8) →
        r.1 = current ∧ r.2 = nodes) ⦄ := by
  unfold history.commit
  have hge := usize_max_ge
  step as ⟨ bound, hbound ⟩
  case hy => rcases System.Platform.numBits_eq with h | h <;> simp [h]
  have hbv : bound.val = Usize.max / 8 := by simpa [Nat.shiftRight_eq_div_pow] using hbound
  have hderef_val : (alloc.vec.Vec.deref nodes).val = nodes.val := by simp [alloc.vec.Vec.deref]
  step with valid_spec (alloc.vec.Vec.deref nodes) current as ⟨ bv, hbv_iff ⟩
  rw [hderef_val] at hbv_iff
  split
  next hvalid_b =>
    have hvt : ValidTree nodes.val current.val := hbv_iff.mp hvalid_b
    split
    next hbig =>
      simp only [WP.spec_ok]
      refine ⟨ fun h => by have := h.2; scalar_tac, fun _ => ⟨ trivial, trivial ⟩ ⟩
    next hsmall =>
      have hlen_lt : nodes.val.length < Usize.max / 8 := by scalar_tac
      have hcur_lt : current.val < nodes.val.length := hvt.2
      step as ⟨ ncur, hncur ⟩
      step as ⟨ nodes1, hnodes1 ⟩
      have hnodes1_len : nodes1.val.length = nodes.val.length + 1 := by
        rw [hnodes1, List.length_append, List.length_singleton]
      step as ⟨ _, back, _, hback ⟩
      set newNode : history.Node := { ncur with last_child := some (alloc.vec.Vec.len nodes) }
      set nodes2 := back newNode
      have hnodes2_val : nodes2.val = nodes1.val.set current.val newNode := by
        simp [nodes2, hback]
      have hnodes2_len : nodes2.val.length = nodes.val.length + 1 := by
        rw [hnodes2_val, List.length_set, hnodes1_len]
      have hidx_val : (alloc.vec.Vec.len nodes).val = nodes.val.length := by scalar_tac
      have hncur_eq : ncur = nodes.val[current.val]'hcur_lt := by simpa using hncur
      have hget2 : ∀ j (hj : j < nodes2.val.length),
          nodes2.val[j]'hj = (nodes1.val.set current.val newNode)[j]'(by rw [← hnodes2_val]; exact hj) := by
        intro j hj; simp [hnodes2_val]
      have hpars : ∀ j (hj1 : j < nodes2.val.length) (hj2 : j < nodes.val.length),
          (nodes2.val[j]'hj1).parent = (nodes.val[j]'hj2).parent := by
        intro j hj1 hj2
        rw [hget2 j hj1]
        by_cases hjc : j = current.val
        · subst hjc
          rw [List.getElem_set_self (by simp [hnodes1_len]; omega)]
          simp [newNode, hncur_eq]
        · rw [List.getElem_set_ne (Ne.symm hjc)]
          have h1 : nodes1.val[j]'(by omega) = (nodes.val ++ [{ parent := current, last_child := none }])[j]'(by rw [← hnodes1]; omega) := by
            simp [hnodes1]
          rw [h1, List.getElem_append_left hj2]
      have hnew_elem : nodes2.val[nodes.val.length]'(by omega) =
          { parent := current, last_child := none } := by
        rw [hget2 nodes.val.length (by omega), List.getElem_set_ne (by omega : current.val ≠ nodes.val.length)]
        have h1 : nodes1.val[nodes.val.length]'(by omega) =
            (nodes.val ++ [{ parent := current, last_child := none }])[nodes.val.length]'(by rw [← hnodes1]; omega) := by
          simp [hnodes1]
        rw [h1, List.getElem_append_right (Nat.le_refl _)]
        simp
      have hcur_elem : nodes2.val[current.val]'(by omega) = newNode := by
        rw [hget2 current.val (by omega), List.getElem_set_self (by simp [hnodes1_len]; omega)]
      have hvt2 : ValidTree nodes2.val (alloc.vec.Vec.len nodes).val := by
        refine ⟨ ⟨ by omega, ?_ ⟩, by omega ⟩
        intro i hi
        by_cases hinew : i = nodes.val.length
        · subst hinew
          rw [hnew_elem]
          have hpos : 0 < nodes.val.length := hvt.1.1
          refine ⟨ fun hz => by omega, fun _ => hcur_lt, fun c hc => by simp at hc ⟩
        · have hi0 : i < nodes.val.length := by omega
          have hnv := hvt.1.2 i hi0
          have hpeq := hpars i hi hi0
          refine ⟨ fun hz => by rw [hpeq]; exact hnv.1 hz,
            fun hpos => by rw [hpeq]; exact hnv.2.1 hpos, ?_ ⟩
          intro c hc
          by_cases hic : i = current.val
          · subst hic
            rw [hcur_elem] at hc
            simp only [newNode, Option.some.injEq] at hc
            subst hc
            refine ⟨ by omega, by omega, ?_ ⟩
            have he : nodes2.val[(alloc.vec.Vec.len nodes).val]'(by omega) =
                { parent := current, last_child := none } := by
              simpa [hidx_val] using hnew_elem
            rw [he]
          · rw [hget2 i hi, List.getElem_set_ne (Ne.symm hic)] at hc
            have h1 : nodes1.val[i]'(by omega) =
                (nodes.val ++ [{ parent := current, last_child := none }])[i]'(by rw [← hnodes1]; omega) := by
              simp [hnodes1]
            rw [h1, List.getElem_append_left hi0] at hc
            obtain ⟨ hltc, hclt, hcpar ⟩ := hnv.2.2 c hc
            refine ⟨ hltc, by omega, ?_ ⟩
            rw [hpars c.val (by omega) hclt]
            exact hcpar
      refine ⟨ fun _ _ => ⟨ hidx_val, hnodes2_len, hvt2, hpars, ?_, ?_ ⟩,
        fun hneg => False.elim (hneg ⟨ hvt, hlen_lt ⟩) ⟩
      · refine ⟨ by omega, ?_, ?_ ⟩
        · have he : nodes2.val[(alloc.vec.Vec.len nodes).val]'(by omega) =
              { parent := current, last_child := none } := by
            simpa [hidx_val] using hnew_elem
          rw [he]
        · have he : nodes2.val[(alloc.vec.Vec.len nodes).val]'(by omega) =
              { parent := current, last_child := none } := by
            simpa [hidx_val] using hnew_elem
          rw [he]
      · refine ⟨ by omega, ?_ ⟩
        rw [hcur_elem]
  next hinv_b =>
    simp only [WP.spec_ok]
    refine ⟨ fun hvt _ => False.elim (hinv_b (hbv_iff.mpr hvt)), fun _ => ⟨ trivial, trivial ⟩ ⟩

/-- `history.undo` is total and preserves `ValidTree` (`HIST-1`). -/
theorem undo_spec (nodes : Slice history.Node) (current : Usize) :
    history.undo nodes current ⦃ r =>
      ((h : ValidTree nodes.val current.val ∧ 0 < current.val) →
        let parent := (nodes.val[current.val]'h.1.2).parent
        r.1 = (parent, some current) ∧
        r.2.val.length = nodes.val.length ∧
        ValidTree r.2.val parent.val ∧
        (∀ j (hj1 : j < r.2.val.length) (hj2 : j < nodes.val.length),
          (r.2.val[j]'hj1).parent = (nodes.val[j]'hj2).parent) ∧
        (∃ hp : parent.val < r.2.val.length, (r.2.val[parent.val]'hp).last_child = some current) ∧
        (∀ j (hj1 : j < r.2.val.length) (hj2 : j < nodes.val.length), j ≠ parent.val →
          r.2.val[j]'hj1 = nodes.val[j]'hj2)) ∧
      (¬ (ValidTree nodes.val current.val ∧ 0 < current.val) →
        r.1 = (current, none) ∧ r.2 = nodes) ⦄ := by
  unfold history.undo
  step with valid_spec nodes current as ⟨ bv, hbv ⟩
  split
  next hvalid_b =>
    have hvt : ValidTree nodes.val current.val := hbv.mp hvalid_b
    split
    next hzero =>
      simp only [WP.spec_ok]
      refine ⟨ fun h => by have := h.2; scalar_tac, fun _ => ⟨ trivial, trivial ⟩ ⟩
    next hpos_b =>
      have hpos : 0 < current.val := by scalar_tac
      have hcur_lt : current.val < nodes.val.length := hvt.2
      step as ⟨ ncur, hncur ⟩
      have hncur_eq : ncur = nodes.val[current.val]'hcur_lt := by simpa using hncur
      have hpar_lt_cur : ncur.parent.val < current.val := by
        rw [hncur_eq]; exact (hvt.1.2 current.val hcur_lt).2.1 hpos
      have hpar_lt : ncur.parent.val < nodes.val.length := by omega
      step as ⟨ npar, hnpar ⟩
      have hnpar_eq : npar = nodes.val[ncur.parent.val]'hpar_lt := by simpa using hnpar
      step as ⟨ nodes1, hnodes1 ⟩
      set updated := nodes.val.set ncur.parent.val
        { nodes.val[ncur.parent.val]'hpar_lt with last_child := some current }
      have hnodes1_eq : nodes1.val = updated := by
        simp [updated, hnodes1, hnpar_eq]
      have hget_upd : ∀ k (hk1 : k < nodes1.val.length) (hk2 : k < updated.length),
          nodes1.val[k]'hk1 = updated[k]'hk2 := by
        intro k hk1 hk2
        exact List.getElem_of_eq hnodes1_eq hk1
      have hpar_back : (nodes.val[current.val]'hcur_lt).parent.val = ncur.parent.val := by
        rw [hncur_eq]
      obtain ⟨ hg1, hlen1, hpars1 ⟩ :=
        validGraph_set_last_child nodes.val hvt.1 ncur.parent current hpar_lt hcur_lt hpar_lt_cur hpar_back
      have hlen1' : nodes1.val.length = nodes.val.length := by rw [hnodes1_eq]; exact hlen1
      have hg1' : ValidGraph nodes1.val := by rw [hnodes1_eq]; exact hg1
      have hpars1' : ∀ j (hj1 : j < nodes1.val.length) (hj2 : j < nodes.val.length),
          (nodes1.val[j]'hj1).parent = (nodes.val[j]'hj2).parent := by
        intro j hj1 hj2
        have hj_upd : j < updated.length := by simpa [updated] using hj2
        rw [hget_upd j hj1 hj_upd]
        exact hpars1 j hj_upd hj2
      refine ⟨ fun _ => ⟨ by rw [hncur_eq], hlen1', ⟨ hg1', by rw [← hncur_eq]; omega ⟩,
        hpars1', ?_, ?_ ⟩, fun hneg => False.elim (hneg ⟨ hvt, hpos ⟩) ⟩
      · refine ⟨ by rw [← hncur_eq]; omega, ?_ ⟩
        have hpe : (nodes.val[current.val]'hcur_lt).parent.val = ncur.parent.val := by rw [hncur_eq]
        have he : nodes1.val[(nodes.val[current.val]'hcur_lt).parent.val]'(by rw [hpe]; omega) =
            updated[ncur.parent.val]'(by simp [updated]; exact hpar_lt) := by
          rw [hget_upd _ (by rw [hpe]; omega) (by rw [hpe]; simp [updated]; exact hpar_lt)]
          congr 1
        rw [he]
        simp only [updated, List.getElem_set_self (by simp; exact hpar_lt)]
      · intro j hj1 hj2 hne
        have hj_upd : j < updated.length := by simpa [updated] using hj2
        rw [hget_upd j hj1 hj_upd]
        have hne' : ncur.parent.val ≠ j := by rw [hncur_eq]; exact Ne.symm hne
        simp only [updated]
        exact List.getElem_set_ne hne' hj_upd
  next hinv_b =>
    simp only [WP.spec_ok]
    refine ⟨ fun h => False.elim (hinv_b (hbv.mpr h.1)), fun _ => ⟨ trivial, trivial ⟩ ⟩

/-- `history.redo` is total and preserves `ValidTree` (`HIST-1`). -/
theorem redo_spec (nodes : Slice history.Node) (current : Usize) :
    history.redo nodes current ⦃ r =>
      ((h : ValidTree nodes.val current.val) →
        match (nodes.val[current.val]'h.2).last_child with
        | some child =>
            r = (child, some child) ∧
            ValidTree nodes.val child.val ∧
            current.val < child.val ∧
            ∃ hc : child.val < nodes.val.length, (nodes.val[child.val]'hc).parent.val = current.val
        | none => r = (current, none)) ∧
      (¬ ValidTree nodes.val current.val → r = (current, none)) ⦄ := by
  unfold history.redo
  step with valid_spec nodes current as ⟨ bv, hbv ⟩
  split
  next hvalid_b =>
    have hvt : ValidTree nodes.val current.val := hbv.mp hvalid_b
    step as ⟨ ncur, hncur ⟩
    have hncur_eq : ncur = nodes.val[current.val]'hvt.2 := by simpa using hncur
    cases hlc : ncur.last_child with
    | none =>
        dsimp only
        simp only [WP.spec_ok]
        refine ⟨ fun _ => ?_, fun hneg => False.elim (hneg hvt) ⟩
        simp only [← hncur_eq, hlc]
    | some child =>
        dsimp only
        simp only [WP.spec_ok]
        refine ⟨ fun _ => ?_, fun hneg => False.elim (hneg hvt) ⟩
        simp only [← hncur_eq, hlc]
        obtain ⟨ hlt, hclt, hcpar ⟩ := (hvt.1.2 current.val hvt.2).2.2 child (by rw [← hncur_eq]; exact hlc)
        exact ⟨ trivial, ⟨ hvt.1, hclt ⟩, hlt, hclt, hcpar ⟩
  next hinv_b =>
    simp only [WP.spec_ok]
    refine ⟨ fun hvt => False.elim (hinv_b (hbv.mpr hvt)), fun _ => trivial ⟩

/-- `HIST-2` (undo then redo): on any valid tree above the root, `undo` followed
by `redo` returns to `current` and replays the same node's forward edit. -/
theorem undo_redo_inverse (nodes : Slice history.Node) (current : Usize)
    (hvt : ValidTree nodes.val current.val) (hpos : 0 < current.val) :
    (do
      let ((parent, stepped), nodes1) ← history.undo nodes current
      let (restored, replayed) ← history.redo nodes1 parent
      ok (restored, stepped, replayed)) ⦃ r =>
        r = (current, some current, some current) ⦄ := by
  step with undo_spec nodes current as ⟨ parent, stepped, nodes1, hr1_ok, _ ⟩
  obtain ⟨ hpar_eq, hstep_eq, _, hvt1, _, ⟨ hp, hlc ⟩, _ ⟩ := hr1_ok ⟨ hvt, hpos ⟩
  subst hpar_eq hstep_eq
  step with redo_spec nodes1 (nodes.val[current.val]'hvt.2).parent as ⟨ restored, replayed, hr2_ok, _ ⟩
  have hr2 := hr2_ok hvt1
  rw [hlc] at hr2
  dsimp only at hr2
  obtain ⟨ hrest, hrepl, _ ⟩ := hr2
  subst hrest hrepl
  simp

/-- `HIST-2` (redo then undo): on any valid tree with a visited child, `redo`
followed by `undo` restores the exact original `current` and `nodes`. -/
theorem redo_undo_inverse (nodes : Slice history.Node) (current : Usize)
    (hvt : ValidTree nodes.val current.val) (child : Usize)
    (hlc : (nodes.val[current.val]'hvt.2).last_child = some child) :
    (do
      let (next, replayed) ← history.redo nodes current
      let ((restored, undone), nodes1) ← history.undo nodes next
      ok (restored, replayed, undone, nodes1.val)) ⦃ r =>
        r = (current, some child, some child, nodes.val) ⦄ := by
  step with redo_spec nodes current as ⟨ next, replayed, hr1_ok, _ ⟩
  have hr1 := hr1_ok hvt
  rw [hlc] at hr1
  dsimp only at hr1
  obtain ⟨ hnext, hrepl, hvt_c, hlt_c, hclt, hcpar ⟩ := hr1
  subst next replayed
  step with undo_spec nodes child as ⟨ restored, undone, nodes1, hr2_ok, _ ⟩
  obtain ⟨ hrest, hund, hlen2, _, hpars2, ⟨ hp2, hlc2 ⟩, hother2 ⟩ := hr2_ok ⟨ hvt_c, by omega ⟩
  have hpar_eq : (nodes.val[child.val]'hclt).parent = current := by scalar_tac
  subst hrest hund
  simp only [hpar_eq, true_and]
  apply List.ext_getElem hlen2
  intro i hi1 hi2
  by_cases hic : i = current.val
  · subst hic
    have hpe := hpars2 current.val hi1 hi2
    have hle : (nodes1.val[current.val]'hi1).last_child = (nodes.val[current.val]'hi2).last_child := by
      have : (nodes1.val[current.val]'hi1).last_child = some child := by
        simpa [hpar_eq] using hlc2
      rw [this, hlc]
    cases h1 : nodes1.val[current.val]'hi1
    cases h2 : nodes.val[current.val]'hi2
    simp only [h1, h2] at hpe hle
    simp only [hpe, hle]
  · rw [hpar_eq] at hother2
    exact hother2 i hi1 hi2 hic

/-! ## Step 3: `jump` (`HIST-1`, `HIST-4`, `HIST-5`) -/

private theorem upChain_snoc (nodes : List history.Node) (top mid cur : Nat)
    (path : List Usize) (u : Usize) (hu : u.val = mid)
    (hmid : mid < nodes.length) (hpos : 0 < mid)
    (hpar : (nodes[mid]'hmid).parent.val = top)
    (hchain : UpChain nodes mid cur path) :
    UpChain nodes top cur (path ++ [u]) := by
  induction path generalizing cur with
  | nil =>
      simp only [UpChain] at hchain
      subst hchain
      simp only [List.nil_append, UpChain]
      exact ⟨ hu, hmid, hpos, hpar ⟩
  | cons x xs ih =>
      simp only [UpChain] at hchain
      obtain ⟨ hx, hcur, hcur_pos, hrest ⟩ := hchain
      simp only [List.cons_append, UpChain]
      exact ⟨ hx, hcur, hcur_pos, ih _ hrest ⟩

private theorem downChain_snoc (nodes : List history.Node) (top mid bot : Nat)
    (path : List Usize) (c : Usize) (hc : c.val = bot)
    (hbot : bot < nodes.length) (hlt : mid < bot)
    (hpar : (nodes[bot]'hbot).parent.val = mid)
    (hchain : DownChain nodes top mid path) :
    DownChain nodes top bot (path ++ [c]) := by
  induction path generalizing top with
  | nil =>
      simp only [DownChain] at hchain
      subst hchain
      simp only [List.nil_append, DownChain]
      exact ⟨ by omega, by omega, by simp [hc, hpar], hc ⟩
  | cons x xs ih =>
      simp only [DownChain] at hchain
      obtain ⟨ hx, hlt', hpar', hrest ⟩ := hchain
      simp only [List.cons_append, DownChain]
      exact ⟨ hx, hlt', hpar', ih _ hrest ⟩

private theorem downChain_of_upChain_reverse (nodes : List history.Node) (hg : ValidGraph nodes)
    (top bot : Nat) (path : List Usize) (hchain : UpChain nodes top bot path) :
    DownChain nodes top bot path.reverse := by
  induction path generalizing bot with
  | nil =>
      simp only [UpChain] at hchain
      simp only [List.reverse_nil, DownChain]
      exact hchain.symm
  | cons u us ih =>
      simp only [UpChain] at hchain
      obtain ⟨ hu, hbot, hpos, hrest ⟩ := hchain
      have hlt : (nodes[bot]'hbot).parent.val < bot := (hg.2 bot hbot).2.1 hpos
      have hdown := ih _ hrest
      rw [List.reverse_cons]
      exact downChain_snoc nodes top (nodes[bot]'hbot).parent.val bot us.reverse u hu hbot hlt rfl hdown

private theorem downChain_transport (nodes1 nodes2 : List history.Node)
    (hlen : nodes1.length = nodes2.length)
    (hpars : ∀ j (hj1 : j < nodes2.length) (hj2 : j < nodes1.length),
      (nodes2[j]'hj1).parent = (nodes1[j]'hj2).parent)
    (top bot : Nat) (path : List Usize) (h : DownChain nodes1 top bot path) :
    DownChain nodes2 top bot path := by
  induction path generalizing top with
  | nil => exact h
  | cons c cs ih =>
      obtain ⟨ hc, hlt, hpar, hrest ⟩ := h
      refine ⟨ by omega, hlt, ?_, ih c.val hrest ⟩
      rw [hpars c.val (by omega) hc]; exact hpar

private theorem chainLinked_snoc (nodes : List history.Node) (top mid : Nat)
    (path : List Usize) (c : Usize)
    (hlink : ChainLinked nodes top path)
    (hmid_eq : (if h : path = [] then top else (path.getLast h).val) = mid)
    (hstep : ∃ hm : mid < nodes.length, (nodes[mid]'hm).last_child = some c) :
    ChainLinked nodes top (path ++ [c]) := by
  induction path generalizing top with
  | nil =>
      simp only [↓reduceDIte] at hmid_eq
      subst hmid_eq
      simp only [List.nil_append, ChainLinked]
      exact ⟨ hstep, trivial ⟩
  | cons x xs ih =>
      simp only [ChainLinked] at hlink
      simp only [List.cons_append, ChainLinked]
      refine ⟨ hlink.1, ih x.val hlink.2 ?_ ⟩
      cases xs with
      | nil => simpa using hmid_eq
      | cons y ys => simpa using hmid_eq

private theorem chainLinked_preserve_lt (nodes1 nodes2 : List history.Node)
    (top : Nat) (path : List Usize) (p : Nat)
    (hlen : nodes1.length = nodes2.length)
    (hkeep : ∀ j (hj1 : j < nodes2.length) (hj2 : j < nodes1.length),
      j < p → nodes2[j]'hj1 = nodes1[j]'hj2)
    (hlink : ChainLinked nodes1 top path)
    (hbound : top < p ∧ ∀ x ∈ path.dropLast, x.val < p) :
    ChainLinked nodes2 top path := by
  induction path generalizing top with
  | nil => trivial
  | cons c cs ih =>
      obtain ⟨ ⟨ htop, hlc ⟩, hrest ⟩ := hlink
      refine ⟨ ⟨ by omega, ?_ ⟩, ?_ ⟩
      · rw [hkeep top (by omega) htop hbound.1]; exact hlc
      · cases cs with
        | nil => trivial
        | cons d ds =>
            apply ih c.val hrest
            refine ⟨ hbound.2 c (by simp), fun x hx => hbound.2 x (by simp [hx]) ⟩

theorem jump_loop0_spec (nodes : Slice history.Node) (hg : ValidGraph nodes.val)
    (hroom : nodes.val.length < Usize.max / 8)
    (current target a b : Usize)
    (hcur : current.val < nodes.val.length) (htar : target.val < nodes.val.length)
    (ha : a.val < nodes.val.length) (hb : b.val < nodes.val.length)
    (undo_leg up_path : alloc.vec.Vec Usize)
    (hulen : undo_leg.val.length + a.val ≤ current.val)
    (hplen : up_path.val.length + b.val ≤ target.val)
    (hu : UpChain nodes.val a.val current.val undo_leg.val)
    (hp : UpChain nodes.val b.val target.val up_path.val) :
    history.jump_loop0 nodes a b undo_leg up_path ⦃ r =>
      r.1.val < nodes.val.length ∧
      r.2.2.val.length ≤ target.val ∧
      UpChain nodes.val r.1.val current.val r.2.1.val ∧
      UpChain nodes.val r.1.val target.val r.2.2.val ⦄ := by
  unfold history.jump_loop0
  have hge := usize_max_ge
  apply loop.spec_decr_nat
    (fun st : Usize × Usize × alloc.vec.Vec Usize × alloc.vec.Vec Usize => st.1.val + st.2.1.val)
    (fun st : Usize × Usize × alloc.vec.Vec Usize × alloc.vec.Vec Usize =>
      st.1.val < nodes.val.length ∧ st.2.1.val < nodes.val.length ∧
      st.2.2.1.val.length + st.1.val ≤ current.val ∧
      st.2.2.2.val.length + st.2.1.val ≤ target.val ∧
      UpChain nodes.val st.1.val current.val st.2.2.1.val ∧
      UpChain nodes.val st.2.1.val target.val st.2.2.2.val)
  · intro ⟨ a1, b1, ul, up ⟩ ⟨ ha1, hb1, hul_len, hup_len, hul, hup ⟩
    simp only at ha1 hb1 hul_len hup_len hul hup
    unfold history.jump_loop0.body
    try dsimp only
    split
    next hne =>
      split
      next hgt =>
        have ha1_pos : 0 < a1.val := by scalar_tac
        have hul_cap : ul.val.length < Usize.max := by omega
        step as ⟨ ul1, hul1 ⟩
        step as ⟨ na, hna ⟩
        have hna_eq : na = nodes.val[a1.val]'ha1 := by simpa using hna
        have hpar_lt : na.parent.val < a1.val := by
          rw [hna_eq]; exact (hg.2 a1.val ha1).2.1 ha1_pos
        refine ⟨ by omega, hb1, ?_, hup_len, ?_, hup, by omega ⟩
        · rw [hul1, List.length_append, List.length_singleton]; omega
        · rw [hul1]
          exact upChain_snoc nodes.val na.parent.val a1.val current.val ul.val a1 rfl ha1 ha1_pos
            (by rw [hna_eq]) hul
      next hle =>
        have hb1_pos : 0 < b1.val := by scalar_tac
        have hup_cap : up.val.length < Usize.max := by omega
        step as ⟨ up1, hup1 ⟩
        step as ⟨ nb, hnb ⟩
        have hnb_eq : nb = nodes.val[b1.val]'hb1 := by simpa using hnb
        have hpar_lt : nb.parent.val < b1.val := by
          rw [hnb_eq]; exact (hg.2 b1.val hb1).2.1 hb1_pos
        refine ⟨ ha1, by omega, hul_len, ?_, hul, ?_, by omega ⟩
        · rw [hup1, List.length_append, List.length_singleton]; omega
        · rw [hup1]
          exact upChain_snoc nodes.val nb.parent.val b1.val target.val up.val b1 rfl hb1 hb1_pos
            (by rw [hnb_eq]) hup
    next heq =>
      have hab : a1.val = b1.val := by scalar_tac
      simp only [WP.spec_ok]
      exact ⟨ ha1, by omega, hul, by rw [hab]; exact hup ⟩
  · exact ⟨ ha, hb, hulen, hplen, hu, hp ⟩

theorem jump_loop1_spec (up_path redo_leg : alloc.vec.Vec Usize) (k : Usize)
    (hk : k.val ≤ up_path.val.length)
    (hcap : redo_leg.val.length + k.val ≤ Usize.max) :
    history.jump_loop1 up_path redo_leg k ⦃ r =>
      r.val = redo_leg.val ++ (up_path.val.take k.val).reverse ⦄ := by
  unfold history.jump_loop1
  apply loop.spec_decr_nat
    (fun st : alloc.vec.Vec Usize × Usize => st.2.val)
    (fun st : alloc.vec.Vec Usize × Usize =>
      st.2.val ≤ up_path.val.length ∧
      st.1.val.length + st.2.val ≤ Usize.max ∧
      st.1.val ++ (up_path.val.take st.2.val).reverse =
        redo_leg.val ++ (up_path.val.take k.val).reverse)
  · intro ⟨ rl, j ⟩ ⟨ hj, hcap', heq ⟩
    simp only at hj hcap' heq
    unfold history.jump_loop1.body
    try dsimp only
    split
    next hgt =>
      step as ⟨ j1, hj1 ⟩
      have hjsucc : j.val = j1.val + 1 := by scalar_tac
      have hj1_lt : j1.val < up_path.val.length := by omega
      step as ⟨ elem, helem ⟩
      step as ⟨ rl1, hrl1 ⟩
      refine ⟨ by omega, ?_, ?_, by omega ⟩
      · rw [hrl1, List.length_append, List.length_singleton]; omega
      · rw [← heq, hjsucc, List.take_succ_eq_append_getElem hj1_lt, List.reverse_append,
          List.reverse_singleton, hrl1, List.append_assoc, List.singleton_append, List.singleton_append]
        have heq_e : elem = up_path.val[j1.val]'hj1_lt := by simpa using helem
        rw [heq_e]
    next hle =>
      have hj0 : j.val = 0 := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hj0, List.take_zero, List.reverse_nil, List.append_nil]
  · exact ⟨ hk, hcap, rfl ⟩

theorem jump_loop2_spec (nodes0 : Slice history.Node) (hg0 : ValidGraph nodes0.val)
    (fork target : Usize) (hfork : fork.val < nodes0.val.length)
    (redo_leg : alloc.vec.Vec Usize)
    (hdown0 : DownChain nodes0.val fork.val target.val redo_leg.val) :
    history.jump_loop2 nodes0 redo_leg fork 0#usize ⦃ s =>
      s.val.length = nodes0.val.length ∧
      ValidGraph s.val ∧
      (∀ j (hj1 : j < s.val.length) (hj2 : j < nodes0.val.length),
        (s.val[j]'hj1).parent = (nodes0.val[j]'hj2).parent) ∧
      ChainLinked s.val fork.val redo_leg.val ⦄ := by
  unfold history.jump_loop2
  apply loop.spec_decr_nat
    (fun st : Slice history.Node × Usize × Usize => redo_leg.val.length - st.2.2.val)
    (fun st : Slice history.Node × Usize × Usize =>
      ∃ hi : st.2.2.val ≤ redo_leg.val.length,
      st.1.val.length = nodes0.val.length ∧
      ValidGraph st.1.val ∧
      (∀ j (hj1 : j < st.1.val.length) (hj2 : j < nodes0.val.length),
        (st.1.val[j]'hj1).parent = (nodes0.val[j]'hj2).parent) ∧
      st.2.1.val < nodes0.val.length ∧
      st.2.1.val = (if h : st.2.2.val = 0 then fork.val else (redo_leg.val[st.2.2.val - 1]'(by omega)).val) ∧
      DownChain st.1.val st.2.1.val target.val (redo_leg.val.drop st.2.2.val) ∧
      ChainLinked st.1.val fork.val (redo_leg.val.take st.2.2.val) ∧
      (st.2.2.val > 0 → fork.val < st.2.1.val ∧ ∀ j (hj : j + 1 < st.2.2.val),
        (redo_leg.val[j]'(by omega)).val < st.2.1.val))
  · intro ⟨ cur_nodes, p, i ⟩ ⟨ hi, hlen, hg, hpars, hp_lt, hp_eq, hdown, hlink, hlt_prev ⟩
    simp only at hi hlen hg hpars hp_lt hp_eq hdown hlink hlt_prev
    unfold history.jump_loop2.body
    try dsimp only
    split
    next hlt =>
      have hilt : i.val < redo_leg.val.length := by scalar_tac
      step as ⟨ child, hchild ⟩
      have hchild_eq : child = redo_leg.val[i.val]'hilt := by simpa using hchild
      have hdrop : redo_leg.val.drop i.val = child :: redo_leg.val.drop (i.val + 1) := by
        rw [List.drop_eq_getElem_cons hilt, ← hchild_eq]
      rw [hdrop] at hdown
      obtain ⟨ hchild_lt, hp_lt_c, hc_par, hdown_next ⟩ := hdown
      have hp_lt_cur : p.val < cur_nodes.val.length := by omega
      step as ⟨ np, hnp ⟩
      have hnp_eq : np = cur_nodes.val[p.val]'hp_lt_cur := by simpa using hnp
      step as ⟨ next_nodes, hnext_nodes ⟩
      step as ⟨ i1, hi1 ⟩
      have hi1v : i1.val = i.val + 1 := by scalar_tac
      set updated := cur_nodes.val.set p.val
        { cur_nodes.val[p.val]'hp_lt_cur with last_child := some child }
      have hnext_eq : next_nodes.val = updated := by
        simp [updated, hnext_nodes, hnp_eq]
      have hget_upd : ∀ k (hk1 : k < next_nodes.val.length) (hk2 : k < updated.length),
          next_nodes.val[k]'hk1 = updated[k]'hk2 := by
        intro k hk1 hk2
        exact List.getElem_of_eq hnext_eq hk1
      obtain ⟨ hg_next, hlen_next, hpars_step ⟩ :=
        validGraph_set_last_child cur_nodes.val hg p child hp_lt_cur hchild_lt hp_lt_c hc_par
      have hlen_next' : next_nodes.val.length = cur_nodes.val.length := by
        rw [hnext_eq]; exact hlen_next
      have hg_next' : ValidGraph next_nodes.val := by rw [hnext_eq]; exact hg_next
      have hpars_step' : ∀ j (hj1 : j < next_nodes.val.length) (hj2 : j < cur_nodes.val.length),
          (next_nodes.val[j]'hj1).parent = (cur_nodes.val[j]'hj2).parent := by
        intro j hj1 hj2
        have hj_upd : j < updated.length := by simpa [updated] using hj2
        rw [hget_upd j hj1 hj_upd]
        exact hpars_step j hj_upd hj2
      have hpars_next : ∀ j (hj1 : j < next_nodes.val.length) (hj2 : j < nodes0.val.length),
          (next_nodes.val[j]'hj1).parent = (nodes0.val[j]'hj2).parent := by
        intro j hj1 hj2
        rw [hpars_step' j hj1 (by omega), hpars j (by omega) hj2]
      have hdown_next' : DownChain next_nodes.val child.val target.val (redo_leg.val.drop i1.val) := by
        rw [hi1v]
        exact downChain_transport cur_nodes.val next_nodes.val hlen_next'.symm hpars_step'
          child.val target.val (redo_leg.val.drop (i.val + 1)) hdown_next
      have hlink_kept : ChainLinked next_nodes.val fork.val (redo_leg.val.take i.val) := by
        cases hiz : i.val with
        | zero => simp [ChainLinked]
        | succ m =>
            have hprev_b := hlt_prev (by omega)
            apply chainLinked_preserve_lt cur_nodes.val next_nodes.val fork.val
              (redo_leg.val.take (m + 1)) p.val hlen_next'.symm
              (fun j hj1 hj2 hjlt => by
                have hj_upd : j < updated.length := by simpa [updated] using hj2
                rw [hget_upd j hj1 hj_upd]
                simp only [updated]
                exact List.getElem_set_ne (by omega : p.val ≠ j) hj_upd)
              (by simpa [hiz] using hlink)
            refine ⟨ hprev_b.1, ?_ ⟩
            intro x hx
            obtain ⟨ idx, hidx, hget ⟩ := List.mem_iff_getElem.mp hx
            have hdl_len : (redo_leg.val.take (m + 1)).dropLast.length = m := by
              rw [List.length_dropLast, List.length_take, Nat.min_eq_left (by omega)]
              omega
            have hidx_lt : idx < m := by omega
            have hget_eq : (redo_leg.val.take (m + 1)).dropLast[idx]'hidx =
                redo_leg.val[idx]'(by omega) := by
              rw [List.getElem_dropLast, List.getElem_take]
            rw [← hget, hget_eq]
            exact hprev_b.2 idx (by omega)
      have hlink_next : ChainLinked next_nodes.val fork.val (redo_leg.val.take i1.val) := by
        rw [hi1v, List.take_succ_eq_append_getElem hilt, ← hchild_eq]
        apply chainLinked_snoc next_nodes.val fork.val p.val (redo_leg.val.take i.val) child hlink_kept
        · split_ifs with hemp
          · have hi0 : i.val = 0 := by
              have : (redo_leg.val.take i.val).length = 0 := by simp [hemp]
              rw [List.length_take, Nat.min_eq_left (by omega)] at this
              exact this
            simp only [hi0, ↓reduceDIte] at hp_eq
            exact hp_eq.symm
          · have hipos : i.val ≠ 0 := by
              intro hz; simp [hz] at hemp
            simp only [hipos, ↓reduceDIte] at hp_eq
            rw [List.getLast_eq_getElem]
            have htlen : (redo_leg.val.take i.val).length = i.val :=
              List.length_take_of_le (by omega)
            simp only [List.getElem_take, htlen, ← hp_eq]
        · refine ⟨ by omega, ?_ ⟩
          have he : next_nodes.val[p.val]'(by omega) = updated[p.val]'(by simp [updated]; exact hp_lt_cur) := by
            simp [hnext_eq]
          rw [he]
          simp only [updated, List.getElem_set_self (by simp; exact hp_lt_cur)]
      have hlt_prev_next : i1.val > 0 → fork.val < child.val ∧
          ∀ j (hj : j + 1 < i1.val), (redo_leg.val[j]'(by omega)).val < child.val := by
        intro _
        cases hiz : i.val with
        | zero =>
            simp only [hiz, ↓reduceDIte] at hp_eq
            refine ⟨ by omega, fun j hj => by omega ⟩
        | succ m =>
            have hprev_b := hlt_prev (by omega)
            refine ⟨ by omega, ?_ ⟩
            intro j hj
            by_cases hjm : j < m
            · have := hprev_b.2 j (by omega)
              omega
            · have hjeq : j = m := by omega
              subst hjeq
              simp only [hiz, Nat.succ_ne_zero, ↓reduceDIte, Nat.add_sub_cancel] at hp_eq
              omega
      refine ⟨ ⟨ by omega, by omega, hg_next', hpars_next, by omega, ?_, hdown_next', hlink_next,
        hlt_prev_next ⟩, by omega ⟩
      simp only [hi1v, Nat.succ_ne_zero, ↓reduceDIte, Nat.add_sub_cancel, hchild_eq]
    next hge =>
      have hieq : i.val = redo_leg.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [hieq, List.take_length] at hlink
      exact ⟨ hlen, hg, hpars, hlink ⟩
  · refine ⟨ by scalar_tac, rfl, hg0, fun _ _ _ => rfl, hfork, by simp, ?_, ?_, fun h => by scalar_tac ⟩
    · simpa using hdown0
    · simp [ChainLinked]

/-- `history.jump` is total, preserves `ValidTree` (`HIST-1`), returns valid
`UpChain` / `DownChain` legs through a common ancestor `fork` (`HIST-4`), and
updates `last_child` along the entire redo leg (`HIST-5`). -/
theorem jump_spec (nodes : Slice history.Node) (current target : Usize) :
    history.jump nodes current target ⦃ r =>
      ((ValidTree nodes.val current.val ∧ target.val < nodes.val.length ∧
        nodes.val.length < Usize.max / 8) →
        r.1.1 = target ∧
        r.2.val.length = nodes.val.length ∧
        ValidTree r.2.val target.val ∧
        (∀ j (hj1 : j < r.2.val.length) (hj2 : j < nodes.val.length),
          (r.2.val[j]'hj1).parent = (nodes.val[j]'hj2).parent) ∧
        ∃ fork : Nat, fork < nodes.val.length ∧
          UpChain nodes.val fork current.val r.1.2.1.val ∧
          DownChain nodes.val fork target.val r.1.2.2.val ∧
          ChainLinked r.2.val fork r.1.2.2.val) ∧
      (¬ (ValidTree nodes.val current.val ∧ target.val < nodes.val.length ∧
          nodes.val.length < Usize.max / 8) →
        r.1 = (current, alloc.vec.Vec.new Usize, alloc.vec.Vec.new Usize) ∧ r.2 = nodes) ⦄ := by
  unfold history.jump
  have hge := usize_max_ge
  step as ⟨ bound, hbound ⟩
  case hy => rcases System.Platform.numBits_eq with h | h <;> simp [h]
  have hbv : bound.val = Usize.max / 8 := by simpa [Nat.shiftRight_eq_div_pow] using hbound
  step with valid_spec nodes current as ⟨ bv, hbv_iff ⟩
  split
  next hvalid_b =>
    have hvt : ValidTree nodes.val current.val := hbv_iff.mp hvalid_b
    split
    next htar_oob =>
      simp only [WP.spec_ok]
      refine ⟨ fun _ htar _ => by scalar_tac, fun _ => ⟨ trivial, trivial ⟩ ⟩
    next htar_in =>
      have htar_lt : target.val < nodes.val.length := by scalar_tac
      split
      next hbig =>
        simp only [WP.spec_ok]
        refine ⟨ fun _ _ hlen => by scalar_tac, fun _ => ⟨ trivial, trivial ⟩ ⟩
      next hsmall =>
        have hlen_lt : nodes.val.length < Usize.max / 8 := by scalar_tac
        have hnew_val : (alloc.vec.Vec.new Usize).val = [] := rfl
        step with jump_loop0_spec nodes hvt.1 hlen_lt current target current target
          hvt.2 htar_lt hvt.2 htar_lt (alloc.vec.Vec.new Usize) (alloc.vec.Vec.new Usize)
          (by rw [hnew_val]; simp) (by rw [hnew_val]; simp)
          (by rw [hnew_val]; simp [UpChain]) (by rw [hnew_val]; simp [UpChain])
          as ⟨ fork, undo_leg, up_path, hfork_lt, hup_len, hu_chain, hp_chain ⟩
        step with jump_loop1_spec up_path (alloc.vec.Vec.new Usize) (alloc.vec.Vec.len up_path)
          (by scalar_tac) (by rw [hnew_val]; simp)
          as ⟨ redo_leg, hredo_eq ⟩
        have hredo_rev : redo_leg.val = up_path.val.reverse := by
          have hkl : (alloc.vec.Vec.len up_path).val = up_path.val.length := by scalar_tac
          rw [hredo_eq, hnew_val, List.nil_append, hkl, List.take_length]
        have hdown0 : DownChain nodes.val fork.val target.val redo_leg.val := by
          rw [hredo_rev]
          exact downChain_of_upChain_reverse nodes.val hvt.1 fork.val target.val up_path.val hp_chain
        step with jump_loop2_spec nodes hvt.1 fork target hfork_lt redo_leg hdown0
          as ⟨ nodes1, hlen1, hg1, hpars1, hlink1 ⟩
        refine ⟨ fun _ _ _ => ⟨ hlen1, ⟨ hg1, by omega ⟩, hpars1, fork.val, hfork_lt,
          hu_chain, hdown0, hlink1 ⟩, fun hneg => False.elim (hneg ⟨ hvt, htar_lt, hlen_lt ⟩) ⟩
  next hinv_b =>
    simp only [WP.spec_ok]
    refine ⟨ fun hvt _ _ => False.elim (hinv_b (hbv_iff.mpr hvt)), fun _ => ⟨ trivial, trivial ⟩ ⟩

/-! ## Step 4: Byte-text semantics (`HIST-4`) and multi-step retrace (`HIST-5`) -/

private theorem applyUpChain_textAt (nodes : List history.Node) (hg : ValidGraph nodes)
    (root : List U8) (undoOp redoOp : Nat → List U8 → List U8)
    (hinv : ∀ r t, undoOp r (redoOp r t) = t)
    (top bot : Nat) (path : List Usize) (h : UpChain nodes top bot path) :
    path.foldl (fun txt r => undoOp r.val txt) (textAt nodes hg root redoOp bot) =
      textAt nodes hg root redoOp top := by
  induction path generalizing bot with
  | nil =>
      simp only [UpChain] at h
      subst h
      rfl
  | cons u us ih =>
      simp only [UpChain] at h
      obtain ⟨ hu, hbot, hpos, hrest ⟩ := h
      simp only [List.foldl_cons, hu]
      rw [textAt_pos nodes hg root redoOp bot hpos hbot, hinv]
      exact ih _ hrest

private theorem applyDownChain_textAt (nodes : List history.Node) (hg : ValidGraph nodes)
    (root : List U8) (redoOp : Nat → List U8 → List U8)
    (top bot : Nat) (path : List Usize) (h : DownChain nodes top bot path) :
    path.foldl (fun txt r => redoOp r.val txt) (textAt nodes hg root redoOp top) =
      textAt nodes hg root redoOp bot := by
  induction path generalizing top with
  | nil =>
      simp only [DownChain] at h
      subst h
      rfl
  | cons c cs ih =>
      simp only [DownChain] at h
      obtain ⟨ hc, hlt, hpar, hrest ⟩ := h
      simp only [List.foldl_cons]
      have hpos : 0 < c.val := by omega
      have hstep : redoOp c.val (textAt nodes hg root redoOp top) =
          textAt nodes hg root redoOp c.val := by
        rw [textAt_pos nodes hg root redoOp c.val hpos hc, hpar]
      rw [hstep]
      exact ih c.val hrest

/-- `HIST-4`: `jump` to any valid revision `target` yields `undo_leg` and
`redo_leg` whose replay on `textAt current` lands byte-for-byte on
`textAt target`, and sets the current revision to `target`. -/
theorem jump_lands_on_target_text (nodes : Slice history.Node) (current target : Usize)
    (hvt : ValidTree nodes.val current.val)
    (htar : target.val < nodes.val.length)
    (hroom : nodes.val.length < Usize.max / 8)
    (root : List U8) (undoOp redoOp : Nat → List U8 → List U8)
    (hinv : ∀ r t, undoOp r (redoOp r t) = t) :
    history.jump nodes current target ⦃ r =>
      r.1.1 = target ∧
      let afterUndo := r.1.2.1.val.foldl (fun txt n => undoOp n.val txt)
        (textAt nodes.val hvt.1 root redoOp current.val)
      let afterRedo := r.1.2.2.val.foldl (fun txt n => redoOp n.val txt) afterUndo
      afterRedo = textAt nodes.val hvt.1 root redoOp target.val ⦄ := by
  apply WP.spec_mono (jump_spec nodes current target)
  intro r ⟨ hr_ok, _ ⟩
  obtain ⟨ hnew, _, _, _, fork, _, hu, hd, _ ⟩ := hr_ok ⟨ hvt, htar, hroom ⟩
  refine ⟨ hnew, ?_ ⟩
  dsimp only
  rw [applyUpChain_textAt nodes.val hvt.1 root undoOp redoOp hinv fork current.val r.1.2.1.val hu]
  exact applyDownChain_textAt nodes.val hvt.1 root redoOp fork target.val r.1.2.2.val hd

/-- Iterate `history.undo` `k` times. -/
def undoN (nodes : Slice history.Node) (cur : Usize) : Nat → Result (Usize × Slice history.Node)
  | 0 => ok (cur, nodes)
  | k + 1 => do
      let ((next, _), nodes1) ← history.undo nodes cur
      undoN nodes1 next k

/-- Iterate `history.redo` `k` times. -/
def redoN (nodes : Slice history.Node) (cur : Usize) : Nat → Result Usize
  | 0 => ok cur
  | k + 1 => do
      let mid ← redoN nodes cur k
      let (next, _) ← history.redo nodes mid
      ok next

private theorem nodeDepth_transport (nodes1 nodes2 : List history.Node)
    (hg1 : ValidGraph nodes1) (hg2 : ValidGraph nodes2)
    (hlen : nodes1.length = nodes2.length)
    (hpars : ∀ j (hj1 : j < nodes2.length) (hj2 : j < nodes1.length),
      (nodes2[j]'hj1).parent = (nodes1[j]'hj2).parent)
    (r : Nat) (hr : r < nodes1.length) :
    nodeDepth nodes2 hg2 r = nodeDepth nodes1 hg1 r := by
  induction r using Nat.strong_induction_on with
  | h r ih =>
      cases r with
      | zero => simp [nodeDepth]
      | succ m =>
          have hpos : 0 < m + 1 := Nat.succ_pos m
          rw [nodeDepth_pos nodes2 hg2 (m + 1) hpos (by omega),
            nodeDepth_pos nodes1 hg1 (m + 1) hpos hr, hpars (m + 1) (by omega) hr]
          have hlt : (nodes1[m + 1]'hr).parent.val < m + 1 := (hg1.2 (m + 1) hr).2.1 hpos
          rw [ih _ hlt (by omega)]

private theorem redoN_snoc (k : Nat) (nodes : Slice history.Node) (cur mid target : Usize)
    (h1 : redoN nodes cur k ⦃ r => r = mid ⦄)
    (h2 : history.redo nodes mid ⦃ r => r.1 = target ⦄) :
    redoN nodes cur (k + 1) ⦃ r => r = target ⦄ := by
  unfold redoN
  step with h1 as ⟨ m, hm ⟩
  subst hm
  step with h2 as ⟨ next, _, hnext ⟩
  exact hnext

private theorem undoN_spec (k : Nat) (nodes : Slice history.Node) (cur : Usize)
    (hvt : ValidTree nodes.val cur.val)
    (hk : k ≤ nodeDepth nodes.val hvt.1 cur.val) :
    undoN nodes cur k ⦃ r =>
      r.2.val.length = nodes.val.length ∧
      ValidTree r.2.val r.1.val ∧
      r.1.val ≤ cur.val ∧
      (∀ j (hj1 : j < r.2.val.length) (hj2 : j < nodes.val.length),
        cur.val ≤ j → r.2.val[j]'hj1 = nodes.val[j]'hj2) ∧
      redoN r.2 r.1 k ⦃ endCur => endCur = cur ⦄ ⦄ := by
  induction k generalizing nodes cur with
  | zero =>
      simp only [undoN, WP.spec_ok]
      exact ⟨ trivial, hvt, Nat.le_refl _, fun _ _ _ _ => trivial, by simp [redoN, WP.spec_ok] ⟩
  | succ m ih =>
      have hpos : 0 < cur.val := by
        cases hcz : cur.val with
        | zero => simp [hcz, nodeDepth] at hk
        | succ _ => omega
      unfold undoN
      step with undo_spec nodes cur as ⟨ parent, stepped, nodes1, hr1_ok, _ ⟩
      obtain ⟨ hpar_eq, _, hlen1, hvt1, hpars1, ⟨ hp1, hlc1 ⟩, hother1 ⟩ := hr1_ok ⟨ hvt, hpos ⟩
      subst hpar_eq
      have hpar_lt : (nodes.val[cur.val]'hvt.2).parent.val < cur.val :=
        (hvt.1.2 cur.val hvt.2).2.1 hpos
      have hdepth_par : m ≤ nodeDepth nodes1.val hvt1.1 (nodes.val[cur.val]'hvt.2).parent.val := by
        rw [nodeDepth_pos nodes.val hvt.1 cur.val hpos hvt.2] at hk
        rw [nodeDepth_transport nodes.val nodes1.val hvt.1 hvt1.1 hlen1.symm hpars1
          (nodes.val[cur.val]'hvt.2).parent.val (by omega)]
        omega
      step with ih nodes1 (nodes.val[cur.val]'hvt.2).parent hvt1 hdepth_par
        as ⟨ res, hlen2, hvt2, hlow_le, hkeep2, hredo_m ⟩
      obtain ⟨ low, nodes2 ⟩ := res
      simp only at hlen2 hvt2 hlow_le hkeep2 hredo_m
      dsimp only
      refine ⟨ by omega, hvt2, by omega, ?_, ?_ ⟩
      · intro j hj1 hj2 hge
        have h1 := hkeep2 j hj1 (by omega) (by omega)
        have h2 := hother1 j (by omega) hj2 (by omega)
        rw [h1, h2]
      · have hpar_node2 : nodes2.val[(nodes.val[cur.val]'hvt.2).parent.val]'(by omega) =
            nodes1.val[(nodes.val[cur.val]'hvt.2).parent.val]'hp1 :=
          hkeep2 _ (by omega) hp1 (Nat.le_refl _)
        have hlc2 : (nodes2.val[(nodes.val[cur.val]'hvt.2).parent.val]'(by omega)).last_child =
            some cur := by
          rw [hpar_node2]; exact hlc1
        have hvt2_par : ValidTree nodes2.val (nodes.val[cur.val]'hvt.2).parent.val :=
          ⟨ hvt2.1, by omega ⟩
        have hlast_redo : history.redo nodes2 (nodes.val[cur.val]'hvt.2).parent ⦃ r => r.1 = cur ⦄ := by
          apply WP.spec_mono (redo_spec nodes2 (nodes.val[cur.val]'hvt.2).parent)
          intro rr ⟨ hrr_ok, _ ⟩
          have hrr := hrr_ok hvt2_par
          simp only [hlc2] at hrr
          rw [hrr.1]
        exact redoN_snoc m nodes2 low (nodes.val[cur.val]'hvt.2).parent cur hredo_m hlast_redo

/-- `HIST-5`: on any valid tree (including the tree left by `jump`), `k` undos
followed by `k` redos (for `k ≤ depth current`) return to `current`. -/
theorem undo_k_redo_k_inverse (k : Nat) (nodes : Slice history.Node) (current : Usize)
    (hvt : ValidTree nodes.val current.val)
    (hk : k ≤ nodeDepth nodes.val hvt.1 current.val) :
    (do
      let (low, nodes1) ← undoN nodes current k
      redoN nodes1 low k) ⦃ r => r = current ⦄ := by
  step with undoN_spec k nodes current hvt hk as ⟨ low, nodes1, _, _, _, _, hredo ⟩
  exact hredo

end Strop.Kernel
