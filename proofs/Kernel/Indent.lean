import Extracted.StropKernel

/-!
# Indentation detection and resolution (indent detection RFC, #331)

Theorems over the Aeneas translation of `strop_kernel::indent`. The engine
samples a file into `Lead`s, `tally` counts them, `verdict` reads the counts,
and `resolve` takes each property of the buffer's indent from the strongest
source that names it.

- `tally_spec`: the counts of the model, held at `u32::MAX`: tab-led,
  space-led and wide lines, the space-led lines off each width's grid, and
  for each width the adjacent pairs without a tab whose second line is
  exactly that width deeper.
- `verdict_no_evidence`, `verdict_tabs_only`: no indented line gives
  `Unknown`; tab-led lines alone give `Tabs`.
- `verdict_width_witnessed`: a space width is one of `WIDTHS`, some line
  steps exactly that far past the line before it, and four fifths of the
  space-led lines sit on its grid. `verdict_widest`: no wider candidate has
  both (for a sample whose counts fit a `u32`).
- `verdict_uniform`: a sample printed at one width `k`, with no tab and at
  least one increase, every increase exactly `k`, detects as `Spaces k`.
- `verdict_mixed_majority`: with both kinds present, tabs win only two to
  one, and spaces only two to one.
- `resolve_first_say`: each property from the first source naming it, else
  the fallback, with that source's index; `resolve_tabs_one_width`: a tab
  style has one width; `resolve_bounds`: both widths are 1 to 16.
- `reach_spec`: `reach` is the column a line's leading blanks reach, a tab
  advancing to the next tab stop (Vim's indent of a line); `layout_reach`:
  the whitespace `layout` writes for a column reaches exactly that column,
  and a space style writes no tab. `>>`, `<<` and `:>` measure with the
  first and write with the second.

This file holds the counts and `tally_spec`; the verdict's claims are in
`Kernel/IndentVerdict.lean`, resolution and columns in
`Kernel/IndentResolve.lean`.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel.Indent

/-! ## The candidate widths and the counts -/

/-- `WIDTHS[j]`, the shipped constant. -/
def W (j : Nat) : Nat := (indent.WIDTHS.val[j]!).val

theorem widths_val : indent.WIDTHS.val = [8#u32, 4#u32, 3#u32, 2#u32] := by
  unfold indent.WIDTHS
  simp

theorem W_values : W 0 = 8 ∧ W 1 = 4 ∧ W 2 = 3 ∧ W 3 = 2 := by
  simp [W, widths_val]

/-- A count held at `u32::MAX`, as `saturating_add` holds it. -/
def sat (n : Nat) : Nat := min n U32.max

theorem u32_saturating_add_val (x y : U32) :
    (core.num.U32.saturating_add x y).val = min (x.val + y.val) U32.max := by
  simp only [core.num.U32.saturating_add, UScalar.saturating_add, UScalar.val,
    BitVec.toNat_ofNat]
  rw [UScalar.max_U32_eq, U32.max_eq]
  simp only [UScalarTy.numBits]
  omega

theorem u32_saturating_sub_val (x y : U32) :
    (core.num.U32.saturating_sub x y).val = x.val - y.val := by
  simp only [core.num.U32.saturating_sub, UScalar.saturating_sub, UScalar.val, BitVec.toNat_ofNat]
  simp only [UScalarTy.numBits]
  have := x.hBounds
  omega

theorem sat_succ (x : U32) (n : Nat) (h : x.val = sat n) :
    (core.num.U32.saturating_add x 1#u32).val = sat (n + 1) := by
  rw [u32_saturating_add_val, h]; simp only [sat]; scalar_tac

theorem W_pos (j : Nat) (hj : j < 4) : 0 < W j := by
  obtain ⟨ h0, h1, h2, h3 ⟩ := W_values
  rcases (by omega : j = 0 ∨ j = 1 ∨ j = 2 ∨ j = 3) with rfl | rfl | rfl | rfl <;> omega

theorem W_get (w : U32) (m : Usize) (hm : m.val < 4) (h : w = indent.WIDTHS.val[m.val]'(by simp; omega)) :
    w.val = W m.val := by
  rw [W, getElem!_pos indent.WIDTHS.val m.val (by simp; omega), h]

theorem set_get (v : Array U32 4#usize) (i : Usize) (x : U32) (j : Nat) (hi : i.val < 4) :
    (v.set i x).val[j]! = if j = i.val then x else v.val[j]! := by
  have hl : v.val.length = 4 := by simp
  simp only [Array.set_val_eq]
  by_cases hj : j < 4
  · rw [getElem!_pos _ _ (by simp; omega), getElem!_pos _ _ (by omega)]
    split <;> simp_all
  · rw [getElem!_neg _ _ (by simp; omega), getElem!_neg _ _ (by omega)]
    split <;> simp_all

/-- One count per width, bumped (saturating) where `hit` holds from `lo` on
below `hi`. -/
def bumped (hit : Nat → Prop) [DecidablePred hit] (a : Array U32 4#usize) (lo hi j : Nat) : Nat :=
  if lo ≤ j ∧ j < hi ∧ hit j then min ((a.val[j]!).val + 1) U32.max else (a.val[j]!).val

theorem count_off_loop_ok (spaces : U32) (off : Array U32 4#usize) (k : Usize) (hk : k.val ≤ 4) :
    indent.count_off_loop off spaces k ⦃ r => ∀ j < 4,
      (r.val[j]!).val = bumped (fun j => spaces.val % W j ≠ 0) off k.val 4 j ⦄ := by
  unfold indent.count_off_loop
  apply loop.spec_decr_nat
    (fun s : Array U32 4#usize × Usize => 4 - s.2.val)
    (fun s => k.val ≤ s.2.val ∧ s.2.val ≤ 4 ∧ ∀ j < 4,
      (s.1.val[j]!).val = bumped (fun j => spaces.val % W j ≠ 0) off k.val s.2.val j)
  · intro ⟨ cur, m ⟩ ⟨ hkm, hm4, hinv ⟩
    simp only at hkm hm4 hinv
    unfold indent.count_off_loop.body
    try dsimp only
    split
    next hlt =>
      have hpos := W_pos m.val (by scalar_tac)
      step as ⟨ w, hw ⟩
      have hwv := W_get w m (by scalar_tac) hw
      step as ⟨ r, hr ⟩
      split
      next hne =>
        simp only [lift, bind_ok]
        have hhit : spaces.val % W m.val ≠ 0 := by
          rw [← hwv, ← hr]; intro h; simp_all
        step as ⟨ c, hc ⟩
        step as ⟨ cur1, hcur1 ⟩
        step as ⟨ m1, hm1 ⟩
        refine ⟨ by scalar_tac, by scalar_tac, fun j hj => ?_, by scalar_tac ⟩
        rw [hcur1, set_get _ _ _ _ (by scalar_tac)]
        split
        next he =>
          subst he
          rw [u32_saturating_add_val, hc, ← getElem!_pos cur.val m.val (by simp; omega), hinv m.val hj]
          simp only [bumped, hm1]
          simp [hhit, hkm]
        next he =>
          rw [hinv j hj]
          simp only [bumped, hm1]
          by_cases h : j < m.val <;> simp [h, show j < m.val + 1 ↔ j < m.val by omega]
      next heq =>
        simp only [bind_ok]
        have hmiss : ¬ spaces.val % W m.val ≠ 0 := by
          rw [← hwv, ← hr]; simp_all
        step as ⟨ m1, hm1 ⟩
        refine ⟨ by scalar_tac, by scalar_tac, fun j hj => ?_, by scalar_tac ⟩
        rw [hinv j hj]
        simp only [bumped, hm1]
        by_cases h : j = m.val
        · subst h; simp [hmiss]
        · simp [show j < m.val + 1 ↔ j < m.val by omega]
    next hge =>
      simp only [WP.spec_ok]
      intro j hj
      rw [hinv j hj]
      have : m.val = 4 := by scalar_tac
      rw [this]
  · refine ⟨ le_refl _, hk, fun j _ => ?_ ⟩
    simp only [bumped]
    split_ifs <;> first | rfl | omega

theorem count_step_loop_ok (rise : U32) (off : Array U32 4#usize) (k : Usize) (hk : k.val ≤ 4) :
    indent.count_step_loop off rise k ⦃ r => ∀ j < 4,
      (r.val[j]!).val = bumped (fun j => rise.val = W j) off k.val 4 j ⦄ := by
  unfold indent.count_step_loop
  apply loop.spec_decr_nat
    (fun s : Array U32 4#usize × Usize => 4 - s.2.val)
    (fun s => k.val ≤ s.2.val ∧ s.2.val ≤ 4 ∧ ∀ j < 4,
      (s.1.val[j]!).val = bumped (fun j => rise.val = W j) off k.val s.2.val j)
  · intro ⟨ cur, m ⟩ ⟨ hkm, hm4, hinv ⟩
    simp only at hkm hm4 hinv
    unfold indent.count_step_loop.body
    try dsimp only
    split
    next hlt =>
      have hpos := W_pos m.val (by scalar_tac)
      step as ⟨ w, hw ⟩
      have hwv := W_get w m (by scalar_tac) hw
      split
      next hne =>
        simp only [lift, bind_ok]
        have hhit : rise.val = W m.val := by rw [← hwv, hne]
        step as ⟨ c, hc ⟩
        step as ⟨ cur1, hcur1 ⟩
        step as ⟨ m1, hm1 ⟩
        refine ⟨ by scalar_tac, by scalar_tac, fun j hj => ?_, by scalar_tac ⟩
        rw [hcur1, set_get _ _ _ _ (by scalar_tac)]
        split
        next he =>
          subst he
          rw [u32_saturating_add_val, hc, ← getElem!_pos cur.val m.val (by simp; omega), hinv m.val hj]
          simp only [bumped, hm1]
          simp [hhit, hkm]
        next he =>
          rw [hinv j hj]
          simp only [bumped, hm1]
          by_cases h : j < m.val <;> simp [h, show j < m.val + 1 ↔ j < m.val by omega]
      next heq =>
        simp only [bind_ok]
        have hmiss : ¬ rise.val = W m.val := by
          rw [← hwv]; intro h; exact heq (UScalar.eq_of_val_eq h)
        step as ⟨ m1, hm1 ⟩
        refine ⟨ by scalar_tac, by scalar_tac, fun j hj => ?_, by scalar_tac ⟩
        rw [hinv j hj]
        simp only [bumped, hm1]
        by_cases h : j = m.val
        · subst h; simp [hmiss]
        · simp [show j < m.val + 1 ↔ j < m.val by omega]
    next hge =>
      simp only [WP.spec_ok]
      intro j hj
      rw [hinv j hj]
      have : m.val = 4 := by scalar_tac
      rw [this]
  · refine ⟨ le_refl _, hk, fun j _ => ?_ ⟩
    simp only [bumped]
    split_ifs <;> first | rfl | omega

theorem count_off_ok (off : Array U32 4#usize) (spaces : U32) :
    indent.count_off off spaces ⦃ r => ∀ j < 4, (r.val[j]!).val =
      if spaces.val % W j ≠ 0 then min ((off.val[j]!).val + 1) U32.max else (off.val[j]!).val ⦄ := by
  unfold indent.count_off
  apply WP.spec_mono (count_off_loop_ok spaces off 0#usize (by simp))
  intro r h j hj
  rw [h j hj]
  simp [bumped, hj]

theorem count_step_ok (steps : Array U32 4#usize) (rise : U32) :
    indent.count_step steps rise ⦃ r => ∀ j < 4, (r.val[j]!).val =
      if rise.val = W j then min ((steps.val[j]!).val + 1) U32.max else (steps.val[j]!).val ⦄ := by
  unfold indent.count_step
  apply WP.spec_mono (count_step_loop_ok rise steps 0#usize (by simp))
  intro r h j hj
  rw [h j hj]
  simp [bumped, hj]

/-! ## The model of a sample -/

/-- How many spaces deeper `b` is than `a`, when neither starts with a tab. -/
def riseModel (a b : indent.Lead) : Nat :=
  if a.tabs.val ≠ 0 ∨ b.tabs.val ≠ 0 then 0
  else b.spaces.val - a.spaces.val

theorem rise_spec (a b : indent.Lead) :
    indent.rise a b ⦃ r => r.val = riseModel a b ⦄ := by
  unfold indent.rise riseModel
  split_ifs <;> simp_all [u32_saturating_sub_val]

/-- Adjacent lines. -/
def pairs {α : Type} : List α → List (α × α)
  | a :: b :: rest => (a, b) :: pairs (b :: rest)
  | _ => []

theorem pairs_concat {α : Type} (l : List α) (a x : α) :
    pairs (l ++ [a, x]) = pairs (l ++ [a]) ++ [(a, x)] := by
  induction l with
  | nil => simp [pairs]
  | cons y r ih =>
    cases r with
    | nil => simp [pairs]
    | cons z r' => simp only [List.cons_append, pairs] at ih ⊢; rw [ih]

def tabLed (l : List indent.Lead) : Nat := l.countP (fun x => x.tabs.val ≠ 0)
def spaceLed (l : List indent.Lead) : Nat := l.countP (fun x => x.tabs.val = 0 ∧ 2 ≤ x.spaces.val)
def wideLed (l : List indent.Lead) : Nat := l.countP (fun x => x.tabs.val = 0 ∧ 8 ≤ x.spaces.val)
/-- Space-led lines off the grid of `w`. -/
def offGrid (w : Nat) (l : List indent.Lead) : Nat :=
  l.countP (fun x => x.tabs.val = 0 ∧ 2 ≤ x.spaces.val ∧ x.spaces.val % w ≠ 0)
/-- Space-led lines on the grid of `w`. -/
def onGrid (w : Nat) (l : List indent.Lead) : Nat :=
  l.countP (fun x => x.tabs.val = 0 ∧ 2 ≤ x.spaces.val ∧ x.spaces.val % w = 0)
/-- Adjacent lines, neither starting with a tab, the second exactly `w`
spaces deeper. -/
def stepCount (w : Nat) (l : List indent.Lead) : Nat :=
  (pairs l).countP (fun p => riseModel p.1 p.2 = w)


theorem take_snoc {α : Type} (l : List α) (i : Nat) (h : i < l.length) :
    l.take (i + 1) = l.take i ++ [l[i]] := by
  rw [List.take_add_one, List.getElem?_eq_getElem h]; rfl

theorem stepCount_first (w : Nat) (l : List indent.Lead) : stepCount w (l.take (0 + 1)) = 0 := by
  cases l <;> simp [stepCount, pairs]

theorem stepCount_succ (w : Nat) (l : List indent.Lead) (i : Nat) (h0 : 0 < i) (h : i < l.length) :
    stepCount w (l.take (i + 1)) =
      stepCount w (l.take i) + if riseModel l[i - 1] l[i] = w then 1 else 0 := by
  have h1 : l.take i = l.take (i - 1) ++ [l[i - 1]] := by
    have := take_snoc l (i - 1) (by omega)
    rwa [show i - 1 + 1 = i by omega] at this
  rw [take_snoc l i h, h1, List.append_assoc, List.singleton_append]
  simp only [stepCount]
  rw [pairs_concat]
  simp only [List.countP_append, List.countP_singleton]
  split_ifs <;> simp_all

/-- The per-line counts of `l`, as `tally` holds them. -/
def LineCounts (l : List indent.Lead) (t : indent.Tally) : Prop :=
  t.tab_led.val = sat (tabLed l) ∧ t.space_led.val = sat (spaceLed l) ∧
    t.wide.val = sat (wideLed l) ∧ ∀ j < 4, (t.off.val[j]!).val = sat (offGrid (W j) l)

/-- The step counts of `l`, as `tally` holds them. -/
def StepCounts (l : List indent.Lead) (t : indent.Tally) : Prop :=
  ∀ j < 4, (t.steps.val[j]!).val = sat (stepCount (W j) l)

theorem tabLed_snoc (l : List indent.Lead) (x : indent.Lead) :
    tabLed (l ++ [x]) = tabLed l + if x.tabs.val ≠ 0 then 1 else 0 := by
  unfold tabLed; rw [List.countP_append, List.countP_singleton]; simp

theorem spaceLed_snoc (l : List indent.Lead) (x : indent.Lead) :
    spaceLed (l ++ [x]) = spaceLed l + if x.tabs.val = 0 ∧ 2 ≤ x.spaces.val then 1 else 0 := by
  unfold spaceLed; rw [List.countP_append, List.countP_singleton]; simp

theorem wideLed_snoc (l : List indent.Lead) (x : indent.Lead) :
    wideLed (l ++ [x]) = wideLed l + if x.tabs.val = 0 ∧ 8 ≤ x.spaces.val then 1 else 0 := by
  unfold wideLed; rw [List.countP_append, List.countP_singleton]; simp

theorem offGrid_snoc (w : Nat) (l : List indent.Lead) (x : indent.Lead) :
    offGrid w (l ++ [x]) = offGrid w l +
      if x.tabs.val = 0 ∧ 2 ≤ x.spaces.val ∧ x.spaces.val % w ≠ 0 then 1 else 0 := by
  unfold offGrid; rw [List.countP_append, List.countP_singleton]; simp

theorem count_line_ok (l : List indent.Lead) (t : indent.Tally) (line : indent.Lead)
    (h : LineCounts l t) :
    indent.count_line t line ⦃ r => r.steps = t.steps ∧ LineCounts (l ++ [line]) r ⦄ := by
  obtain ⟨ htab, hsp, hwd, hoff ⟩ := h
  unfold indent.count_line
  simp only [lift, bind_ok]
  split
  next htabs =>
    have ht : line.tabs.val ≠ 0 := by intro h; simp_all
    simp only [WP.spec_ok]
    refine ⟨ by trivial, ?_, ?_, ?_, fun j hj => ?_ ⟩
    · rw [sat_succ _ _ htab, tabLed_snoc, ite_eq_left ht]
    · rw [spaceLed_snoc, ite_eq_right (by omega), Nat.add_zero]; exact hsp
    · rw [wideLed_snoc, ite_eq_right (by omega), Nat.add_zero]; exact hwd
    · rw [offGrid_snoc, ite_eq_right (by omega), Nat.add_zero]; exact hoff j hj
  next htabs =>
    have ht : line.tabs.val = 0 := by simp_all
    split
    next h2 =>
      have h2' : 2 ≤ line.spaces.val := by scalar_tac
      apply WP.spec_bind (Pₘ := fun i1 => i1.val = sat (wideLed (l ++ [line])))
      · rw [wideLed_snoc]
        split
        next h8 =>
          simp only [WP.spec_ok]
          rw [sat_succ _ _ hwd, ite_eq_left ⟨ ht, by scalar_tac ⟩]
        next h8 =>
          simp only [WP.spec_ok]
          rw [ite_eq_right (by scalar_tac), Nat.add_zero]; exact hwd
      intro wd hwd'
      apply WP.spec_bind (count_off_ok t.off line.spaces)
      intro a ha
      simp only [WP.spec_ok]
      refine ⟨ by trivial, ?_, ?_, hwd', fun j hj => ?_ ⟩
      · rw [tabLed_snoc, ite_eq_right (by omega), Nat.add_zero]; exact htab
      · rw [sat_succ _ _ hsp, spaceLed_snoc, ite_eq_left ⟨ ht, h2' ⟩]
      · rw [ha j hj, hoff j hj, offGrid_snoc]
        simp only [sat]
        by_cases hm : line.spaces.val % W j ≠ 0
        · rw [ite_eq_left hm, ite_eq_left ⟨ ht, h2', hm ⟩]; omega
        · rw [ite_eq_right hm, ite_eq_right (by omega), Nat.add_zero]
    next h2 =>
      have h2' : ¬ 2 ≤ line.spaces.val := by scalar_tac
      simp only [WP.spec_ok]
      refine ⟨ by trivial, ?_, ?_, ?_, fun j hj => ?_ ⟩
      · rw [tabLed_snoc, ite_eq_right (by omega), Nat.add_zero]; exact htab
      · rw [spaceLed_snoc, ite_eq_right (by omega), Nat.add_zero]; exact hsp
      · rw [wideLed_snoc, ite_eq_right (by omega), Nat.add_zero]; exact hwd
      · rw [offGrid_snoc, ite_eq_right (by omega), Nat.add_zero]; exact hoff j hj

theorem tally_loop_ok (lines : Slice indent.Lead) (t : indent.Tally) (i : Usize)
    (hi : i.val ≤ lines.val.length) (hl : LineCounts (lines.val.take i.val) t)
    (hs : StepCounts (lines.val.take i.val) t) :
    indent.tally_loop lines t i ⦃ r => LineCounts lines.val r ∧ StepCounts lines.val r ⦄ := by
  unfold indent.tally_loop
  apply loop.spec_decr_nat
    (fun s : indent.Tally × Usize => lines.val.length - s.2.val)
    (fun s => s.2.val ≤ lines.val.length ∧ LineCounts (lines.val.take s.2.val) s.1 ∧
      StepCounts (lines.val.take s.2.val) s.1)
  · intro ⟨ cur, k ⟩ ⟨ hk, hl1, hs1 ⟩
    simp only at hk hl1 hs1
    unfold indent.tally_loop.body
    try dsimp only
    split
    next hlt =>
      have hkl : k.val < lines.val.length := by scalar_tac
      have htake := take_snoc lines.val k.val hkl
      step as ⟨ line, hline ⟩
      apply WP.spec_bind (count_line_ok _ cur line hl1)
      intro c ⟨ hcs, hcl ⟩
      rw [hline, ← htake] at hcl
      split
      next hpos =>
        step as ⟨ k0, hk0 ⟩
        step as ⟨ before, hbefore ⟩
        apply WP.spec_bind (rise_spec before line)
        intro r hr
        apply WP.spec_bind (count_step_ok c.steps r)
        intro a ha
        step as ⟨ k1, hk1 ⟩
        refine ⟨ by scalar_tac, ?_, fun j hj => ?_, by scalar_tac ⟩
        · rw [hk1]; exact hcl
        · simp only
          rw [hk1, ha j hj, hcs, hs1 j hj,
            stepCount_succ (W j) lines.val k.val (by scalar_tac) hkl, hr, hbefore, hline]
          have hk0' : k0.val = k.val - 1 := by scalar_tac
          simp only [hk0', sat]
          split_ifs <;> omega
      next hzero =>
        step as ⟨ k1, hk1 ⟩
        have hk0 : k.val = 0 := by scalar_tac
        refine ⟨ by scalar_tac, ?_, fun j hj => ?_, by scalar_tac ⟩
        · rw [hk1]; exact hcl
        · rw [hk1, hcs, hk0, stepCount_first]
          have := hs1 j hj
          rw [hk0] at this
          simpa [stepCount, pairs] using this
    next hge =>
      simp only [WP.spec_ok]
      have : k.val = lines.val.length := by scalar_tac
      rw [this, List.take_length] at hl1 hs1
      exact ⟨ hl1, hs1 ⟩
  · exact ⟨ hi, hl, hs ⟩


/-- `tally` counts exactly, saturating at `u32::MAX`: lines that start with
a tab, lines that start with two or more spaces, those with eight or more,
for each candidate width the space-led lines off its grid, and the adjacent
pairs without a tab whose second line is exactly that width deeper. -/
theorem tally_spec (lines : Slice indent.Lead) :
    indent.tally lines ⦃ t =>
      t.tab_led.val = sat (tabLed lines.val) ∧ t.space_led.val = sat (spaceLed lines.val) ∧
      t.wide.val = sat (wideLed lines.val) ∧
      ∀ j < 4, (t.off.val[j]!).val = sat (offGrid (indent.WIDTHS.val[j]!).val lines.val) ∧
        (t.steps.val[j]!).val = sat (stepCount (indent.WIDTHS.val[j]!).val lines.val) ⦄ := by
  unfold indent.tally
  apply WP.spec_mono (tally_loop_ok lines _ 0#usize (by simp) ?_ ?_)
  · rintro t ⟨ ⟨ h1, h2, h3, h4 ⟩, h5 ⟩
    exact ⟨ h1, h2, h3, fun j hj => ⟨ h4 j hj, h5 j hj ⟩ ⟩
  · refine ⟨ ?_, ?_, ?_, fun j hj => ?_ ⟩ <;>
      simp [sat, tabLed, spaceLed, wideLed, offGrid]
    rcases (by omega : j = 0 ∨ j = 1 ∨ j = 2 ∨ j = 3) with rfl | rfl | rfl | rfl <;> rfl
  · intro j hj
    simp [sat, stepCount, pairs]
    rcases (by omega : j = 0 ∨ j = 1 ∨ j = 2 ∨ j = 3) with rfl | rfl | rfl | rfl <;> rfl


/-- `tally_spec` with `W j` for `WIDTHS[j]`. -/
theorem tally_counts (lines : Slice indent.Lead) :
    indent.tally lines ⦃ t =>
      t.tab_led.val = sat (tabLed lines.val) ∧ t.space_led.val = sat (spaceLed lines.val) ∧
      t.wide.val = sat (wideLed lines.val) ∧
      ∀ j < 4, (t.off.val[j]!).val = sat (offGrid (W j) lines.val) ∧
        (t.steps.val[j]!).val = sat (stepCount (W j) lines.val) ⦄ :=
  tally_spec lines

end Strop.Kernel.Indent
