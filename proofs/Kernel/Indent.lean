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

/-! ## The width -/

/-- Candidate `j` is witnessed by a step and four fifths of the space-led
lines sit on its grid. -/
def Fits (t : indent.Tally) (j : Nat) : Prop :=
  1 ≤ (t.steps.val[j]!).val ∧ 5 * (t.off.val[j]!).val ≤ t.space_led.val

/-- The width found is 0 or a candidate that fits. -/
theorem width_witnessed (t : indent.Tally) :
    indent.width t ⦃ w => w.val = 0 ∨ ∃ j < 4, w.val = W j ∧ Fits t j ⦄ := by
  unfold indent.width indent.width_loop
  apply loop.spec_decr_nat
    (fun s : U32 × Usize => 4 - s.2.val)
    (fun s => s.2.val ≤ 4 ∧ (s.1.val = 0 ∨ ∃ j < 4, s.1.val = W j ∧ Fits t j))
  · intro ⟨ found, k ⟩ ⟨ hk, hf ⟩
    simp only at hk hf
    unfold indent.width_loop.body
    try dsimp only
    split
    next hz =>
      split
      next hlt =>
        step as ⟨ st, hst ⟩
        split
        next h1 =>
          step as ⟨ of, hof ⟩
          simp only [lift, bind_ok]
          step as ⟨ five, hfive ⟩
          split
          next hle =>
            step as ⟨ w, hw ⟩
            step as ⟨ k1, hk1 ⟩
            have hwv := W_get w k (by scalar_tac) hw
            refine ⟨ by scalar_tac, Or.inr ⟨ k.val, by scalar_tac, hwv, ?_, ?_ ⟩, by scalar_tac ⟩
            · rw [getElem!_pos t.steps.val k.val (by simp; scalar_tac), ← hst]; scalar_tac
            · rw [getElem!_pos t.off.val k.val (by simp; scalar_tac), ← hof]; scalar_tac
          next hgt =>
            step as ⟨ k1, hk1 ⟩
            exact ⟨ by scalar_tac, hf, by scalar_tac ⟩
        next h0 =>
          step as ⟨ k1, hk1 ⟩
          exact ⟨ by scalar_tac, hf, by scalar_tac ⟩
      next hge => simpa using hf
    next hnz => simpa using hf
  · exact ⟨ by simp, Or.inl (by simp) ⟩

theorem W_strict (i j : Nat) (hi : i < j) (hj : j < 4) : W j < W i := by
  obtain ⟨ h0, h1, h2, h3 ⟩ := W_values
  rcases (by omega : j = 1 ∨ j = 2 ∨ j = 3) with rfl | rfl | rfl <;>
    rcases (by omega : i = 0 ∨ i = 1 ∨ i = 2) with rfl | rfl | rfl <;> omega

/-- The width found is at least as wide as every candidate that fits. -/
theorem width_widest (t : indent.Tally) :
    indent.width t ⦃ w => ∀ j < 4, Fits t j → ∃ i ≤ j, w.val = W i ⦄ := by
  unfold indent.width indent.width_loop
  apply loop.spec_decr_nat
    (fun s : U32 × Usize => 4 - s.2.val)
    (fun s => s.2.val ≤ 4 ∧ ((s.1.val = 0 ∧ ∀ j < s.2.val, ¬ Fits t j) ∨
      ∃ i < 4, s.1.val = W i ∧ ∀ j < i, ¬ Fits t j))
  · intro ⟨ found, k ⟩ ⟨ hk, hf ⟩
    simp only at hk hf
    unfold indent.width_loop.body
    try dsimp only
    split
    next hz =>
      have hz' : found.val = 0 := by scalar_tac
      have hnone : ∀ j < k.val, ¬ Fits t j := by
        rcases hf with ⟨ _, h ⟩ | ⟨ i, hi, hw, _ ⟩
        · exact h
        · have := W_pos i hi; omega
      split
      next hlt =>
        step as ⟨ st, hst ⟩
        have hsteps : (t.steps.val[k.val]!).val = st.val := by
          rw [getElem!_pos t.steps.val k.val (by simp; scalar_tac), ← hst]
        split
        next h1 =>
          step as ⟨ of, hof ⟩
          have hoff : (t.off.val[k.val]!).val = of.val := by
            rw [getElem!_pos t.off.val k.val (by simp; scalar_tac), ← hof]
          simp only [lift, bind_ok]
          step as ⟨ five, hfive ⟩
          split
          next hle =>
            step as ⟨ w, hw ⟩
            step as ⟨ k1, hk1 ⟩
            have hwv := W_get w k (by scalar_tac) hw
            exact ⟨ by scalar_tac, Or.inr ⟨ k.val, by scalar_tac, hwv, hnone ⟩, by scalar_tac ⟩
          next hgt =>
            step as ⟨ k1, hk1 ⟩
            refine ⟨ by scalar_tac, Or.inl ⟨ hz', fun j hj => ?_ ⟩, by scalar_tac ⟩
            by_cases hjk : j < k.val
            · exact hnone j hjk
            · have : j = k.val := by scalar_tac
              subst this
              intro ⟨ _, h5 ⟩
              rw [hoff] at h5
              scalar_tac
        next h0 =>
          step as ⟨ k1, hk1 ⟩
          refine ⟨ by scalar_tac, Or.inl ⟨ hz', fun j hj => ?_ ⟩, by scalar_tac ⟩
          by_cases hjk : j < k.val
          · exact hnone j hjk
          · have : j = k.val := by scalar_tac
            subst this
            intro ⟨ h1', _ ⟩
            rw [hsteps] at h1'
            scalar_tac
      next hge =>
        simp only [WP.spec_ok]
        intro j hj hfit
        exact absurd hfit (hnone j (by scalar_tac))
    next hnz =>
      simp only [WP.spec_ok]
      intro j hj hfit
      rcases hf with ⟨ h0, _ ⟩ | ⟨ i, hi, hw, hbefore ⟩
      · simp_all
      · refine ⟨ i, ?_, hw ⟩
        by_contra hlt
        exact hbefore j (by omega) hfit
  · exact ⟨ by simp, Or.inl ⟨ by simp, fun j hj => by simp at hj ⟩ ⟩


/-! ## The verdict over the counts -/

/-- Walk straight-line code: take each branch, step each checked operation. -/
macro "walk" : tactic =>
  `(tactic| repeat' (first | simp only [bind_ok, WP.spec_ok, lift] | dsimp only | split | step))

/-- A space width in the verdict is a nonzero width `width` found. -/
theorem verdict_from_width (t : indent.Tally) (P : U32 → Prop) (hw : indent.width t ⦃ P ⦄) :
    indent.verdict t ⦃ v => ∀ w, (v = .Spaces w ∨ v = .SpacesAndTabs w) → P w ∧ w.val ≠ 0 ⦄ := by
  unfold indent.verdict
  split
  · split <;> simp
  · apply WP.spec_bind hw
    intro w hP
    walk <;> simp_all

/-- `verdict` never fails. -/
theorem verdict_total (t : indent.Tally) : indent.verdict t ⦃ _ => True ⦄ :=
  WP.spec_mono (verdict_from_width t _ (width_witnessed t)) (fun _ _ => trivial)

/-- No tab-led and no space-led line: `Unknown`. -/
theorem verdict_no_evidence (t : indent.Tally) (htab : t.tab_led.val = 0)
    (hsp : t.space_led.val = 0) :
    indent.verdict t ⦃ v => v = .Unknown ⦄ := by
  unfold indent.verdict
  simp [show t.space_led = 0#u32 by scalar_tac, show t.tab_led = 0#u32 by scalar_tac]

/-- Tab-led lines and no space-led line: `Tabs`. -/
theorem verdict_tabs_only (t : indent.Tally) (htab : 0 < t.tab_led.val)
    (hsp : t.space_led.val = 0) :
    indent.verdict t ⦃ v => v = .Tabs ⦄ := by
  unfold indent.verdict
  simp [show t.space_led = 0#u32 by scalar_tac, show t.tab_led ≠ 0#u32 by scalar_tac]

/-- With both kinds present, tabs win only with twice the space-led lines,
spaces only with twice the tab-led lines. -/
theorem verdict_mixed_majority (t : indent.Tally) (htab : 0 < t.tab_led.val)
    (hsp : 0 < t.space_led.val) :
    indent.verdict t ⦃ v => (v = .Tabs → 2 * t.space_led.val ≤ t.tab_led.val) ∧
      (∀ w, v = .Spaces w → 2 * t.tab_led.val ≤ t.space_led.val) ⦄ := by
  unfold indent.verdict
  simp only [show ¬ t.space_led = 0#u32 by scalar_tac, ↓reduceIte]
  apply WP.spec_bind (width_witnessed t)
  intro w _
  simp only [show ¬ t.tab_led = 0#u32 by scalar_tac, ↓reduceIte]
  walk <;> simp_all


/-! ## The verdict over the lines -/

theorem mem_pairs {α : Type} (l : List α) (a b : α) :
    (a, b) ∈ pairs l ↔ ∃ i, ∃ h : i + 1 < l.length, l[i] = a ∧ l[i + 1] = b := by
  induction l with
  | nil => simp [pairs]
  | cons x r ih =>
    cases r with
    | nil => simp [pairs]
    | cons y r' =>
      simp only [pairs, List.mem_cons, Prod.mk.injEq] at ih ⊢
      rw [ih]
      constructor
      · rintro (⟨ rfl, rfl ⟩ | ⟨ i, h, h1, h2 ⟩)
        · exact ⟨ 0, by simp, rfl, rfl ⟩
        · exact ⟨ i + 1, by simp at h ⊢; omega, by simpa using h1, by simpa using h2 ⟩
      · rintro ⟨ i, h, h1, h2 ⟩
        cases i with
        | zero => left; simp at h1 h2; exact ⟨ h1.symm, h2.symm ⟩
        | succ i => right; exact ⟨ i, by simp at h ⊢; omega, by simpa using h1, by simpa using h2 ⟩

/-- Some line is exactly `w` spaces deeper than the line before it, neither
starting with a tab. -/
def Stepped (l : List indent.Lead) (w : Nat) : Prop :=
  ∃ i, ∃ h : i + 1 < l.length, l[i].tabs.val = 0 ∧ l[i + 1].tabs.val = 0 ∧
    l[i + 1].spaces.val = l[i].spaces.val + w

theorem rise_eq (a b : indent.Lead) (w : Nat) (hw : 0 < w) :
    riseModel a b = w ↔ a.tabs.val = 0 ∧ b.tabs.val = 0 ∧ b.spaces.val = a.spaces.val + w := by
  unfold riseModel
  split_ifs <;> omega

theorem stepped_iff (l : List indent.Lead) (w : Nat) (hw : 0 < w) :
    0 < stepCount w l ↔ Stepped l w := by
  unfold stepCount Stepped
  rw [List.countP_pos_iff]
  constructor
  · rintro ⟨ ⟨ a, b ⟩, hmem, hr ⟩
    obtain ⟨ i, h, rfl, rfl ⟩ := (mem_pairs l a b).mp hmem
    exact ⟨ i, h, (rise_eq _ _ w hw).mp (by simpa using hr) ⟩
  · rintro ⟨ i, h, hr ⟩
    exact ⟨ (l[i], l[i + 1]), (mem_pairs l _ _).mpr ⟨ i, h, rfl, rfl ⟩,
      by simpa using (rise_eq _ _ w hw).mpr hr ⟩

theorem grid_split (w : Nat) (l : List indent.Lead) : spaceLed l = onGrid w l + offGrid w l := by
  induction l with
  | nil => simp [spaceLed, onGrid, offGrid]
  | cons x r ih =>
    simp only [spaceLed, onGrid, offGrid] at ih ⊢
    rw [List.countP_cons, List.countP_cons, List.countP_cons, ih]
    by_cases h1 : x.tabs.val = 0 <;> by_cases h2 : 2 ≤ x.spaces.val <;>
      by_cases h3 : x.spaces.val % w = 0 <;> simp [h1, h2, h3] <;> omega

theorem W_mem (j : Nat) (hj : j < 4) : W j = 8 ∨ W j = 4 ∨ W j = 3 ∨ W j = 2 := by
  obtain ⟨ h0, h1, h2, h3 ⟩ := W_values
  rcases (by omega : j = 0 ∨ j = 1 ∨ j = 2 ∨ j = 3) with rfl | rfl | rfl | rfl <;> omega

/-- A space width the verdict gives is one of `WIDTHS`, some line steps
exactly that far past the line before it, and at least four fifths of the
space-led lines sit at a multiple of it. -/
theorem verdict_width_witnessed (lines : Slice indent.Lead) :
    (do let t ← indent.tally lines; indent.verdict t) ⦃ v => ∀ w,
      (v = .Spaces w ∨ v = .SpacesAndTabs w) →
        (w.val = 8 ∨ w.val = 4 ∨ w.val = 3 ∨ w.val = 2) ∧ Stepped lines.val w.val ∧
        4 * spaceLed lines.val ≤ 5 * onGrid w.val lines.val ⦄ := by
  apply WP.spec_bind (tally_counts lines)
  intro t ⟨ _, hsp, _, hj ⟩
  apply WP.spec_mono (verdict_from_width t _ (width_witnessed t))
  intro v hv w hw
  obtain ⟨ h0 | ⟨ j, hj4, hwj, hst, hoff ⟩, hne ⟩ := hv w hw
  · exact absurd h0 hne
  have hpos := W_pos j hj4
  obtain ⟨ hoffj, hstj ⟩ := hj j hj4
  refine ⟨ hwj ▸ W_mem j hj4, ?_, ?_ ⟩
  · rw [hwj, ← stepped_iff _ _ hpos]
    rw [hstj] at hst
    simp only [sat] at hst
    omega
  · have hsplit := grid_split (W j) lines.val
    rw [hoffj, hsp] at hoff
    simp only [sat] at hoff
    rw [hwj]
    have : U32.max = 4294967295 := U32.max_eq
    omega


/-- No candidate wider than the verdict's space width has both a step and
four fifths of the space-led lines on its grid (for a sample whose counts
fit a `u32`; the sampler reads at most 1,000 lines). -/
theorem verdict_widest (lines : Slice indent.Lead) (hlen : lines.val.length ≤ U32.max) :
    (do let t ← indent.tally lines; indent.verdict t) ⦃ v => ∀ w,
      (v = .Spaces w ∨ v = .SpacesAndTabs w) → ∀ j < 4, w.val < W j →
        ¬ (Stepped lines.val (W j) ∧ 4 * spaceLed lines.val ≤ 5 * onGrid (W j) lines.val) ⦄ := by
  apply WP.spec_bind (tally_counts lines)
  intro t ⟨ _, hsp, _, hj ⟩
  apply WP.spec_mono (verdict_from_width t _ (width_widest t))
  intro v hv w hw j hj4 hlt ⟨ hstep, hcov ⟩
  obtain ⟨ hoffj, hstj ⟩ := hj j hj4
  have hpos := W_pos j hj4
  have hsteps := (stepped_iff _ _ hpos).mpr hstep
  have hsplit := grid_split (W j) lines.val
  have hsl : spaceLed lines.val ≤ lines.val.length := List.countP_le_length
  have hfit : Fits t j := by
    refine ⟨ ?_, ?_ ⟩
    · rw [hstj]; simp only [sat]; have : U32.max = 4294967295 := U32.max_eq; omega
    · rw [hoffj, hsp]; simp only [sat]; omega
  obtain ⟨ i, hij, hwi ⟩ := (hv w hw).1 j hj4 hfit
  rcases Nat.lt_or_eq_of_le hij with h | h
  · have := W_strict i j h hj4; omega
  · subst h; omega


/-- In a sample with no tab whose every increase is `k`, every adjacent pair
rises by 0 or by `k`. -/
theorem uniform_rise (l : List indent.Lead) (k : Nat)
    (hnotab : ∀ x ∈ l, x.tabs.val = 0)
    (hrise : ∀ i (h : i + 1 < l.length), l[i].spaces.val < l[i + 1].spaces.val →
      l[i + 1].spaces.val = l[i].spaces.val + k) :
    ∀ p ∈ pairs l, riseModel p.1 p.2 = 0 ∨ riseModel p.1 p.2 = k := by
  rintro ⟨ a, b ⟩ hp
  obtain ⟨ i, h, rfl, rfl ⟩ := (mem_pairs l a b).mp hp
  have := hrise i h
  have ha := hnotab l[i] (List.getElem_mem _)
  have hb := hnotab l[i + 1] (List.getElem_mem _)
  unfold riseModel
  simp only [ha, hb, ne_eq, not_true_eq_false, or_self, ↓reduceIte]
  by_cases hlt : l[i].spaces.val < l[i + 1].spaces.val
  · right; have := this hlt; omega
  · left; omega

/-- A sample printed at one width `k` of `WIDTHS`, with no tab, at least one
line deeper than the line before it and every such increase exactly `k`,
detects as `Spaces k`. -/
theorem verdict_uniform (lines : Slice indent.Lead) (k : Nat) (hk : k = 8 ∨ k = 4 ∨ k = 3 ∨ k = 2)
    (hnotab : ∀ x ∈ lines.val, x.tabs.val = 0)
    (hgrid : ∀ x ∈ lines.val, x.spaces.val % k = 0)
    (hrise : ∀ i (h : i + 1 < lines.val.length),
      lines.val[i].spaces.val < lines.val[i + 1].spaces.val →
        lines.val[i + 1].spaces.val = lines.val[i].spaces.val + k)
    (hone : ∃ i, ∃ h : i + 1 < lines.val.length,
      lines.val[i].spaces.val < lines.val[i + 1].spaces.val) :
    (do let t ← indent.tally lines; indent.verdict t) ⦃ v => ∃ w, v = .Spaces w ∧ w.val = k ⦄ := by
  obtain ⟨ h0, h1, h2, h3 ⟩ := W_values
  obtain ⟨ jk, hjk4, hjk ⟩ : ∃ jk < 4, W jk = k := by
    rcases hk with rfl | rfl | rfl | rfl
    · exact ⟨ 0, by omega, h0 ⟩
    · exact ⟨ 1, by omega, h1 ⟩
    · exact ⟨ 2, by omega, h2 ⟩
    · exact ⟨ 3, by omega, h3 ⟩
  have hkpos : 2 ≤ k := by omega
  obtain ⟨ i, hi, hlt ⟩ := hone
  have hstepped : Stepped lines.val k :=
    ⟨ i, hi, hnotab _ (List.getElem_mem _), hnotab _ (List.getElem_mem _), hrise i hi hlt ⟩
  have htab0 : tabLed lines.val = 0 := by
    unfold tabLed; rw [List.countP_eq_zero]; intro x hx; simp [hnotab x hx]
  have hoff0 : offGrid k lines.val = 0 := by
    unfold offGrid; rw [List.countP_eq_zero]; intro x hx; simp [hgrid x hx]
  have hsp1 : 0 < spaceLed lines.val := by
    unfold spaceLed; rw [List.countP_pos_iff]
    refine ⟨ lines.val[i + 1], List.getElem_mem _, ?_ ⟩
    have := hrise i hi hlt
    simp [hnotab _ (List.getElem_mem hi)]; omega
  have hother : ∀ j < 4, W j ≠ k → stepCount (W j) lines.val = 0 := by
    intro j hj hne
    have hr := uniform_rise lines.val k hnotab hrise
    unfold stepCount; rw [List.countP_eq_zero]
    intro p hp
    have := W_pos j hj
    rcases hr p hp with h | h <;> simp [h] <;> omega
  apply WP.spec_bind (tally_counts lines)
  intro t ⟨ htab, hsp, _, hj ⟩
  have hsat : ∀ n, 0 < n → 0 < sat n := by
    intro n hn; simp only [sat]; have : U32.max = 4294967295 := U32.max_eq; omega
  unfold indent.verdict
  have hspv : 0 < t.space_led.val := by rw [hsp]; exact hsat _ hsp1
  simp only [show ¬ t.space_led = 0#u32 by scalar_tac, ↓reduceIte]
  apply WP.spec_bind (WP.spec_and (width_witnessed t) (width_widest t))
  intro w ⟨ hwit, hwid ⟩
  have htabv : t.tab_led = 0#u32 := by
    have : t.tab_led.val = 0 := by rw [htab, htab0]; rfl
    scalar_tac
  have hfit : Fits t jk := by
    obtain ⟨ hoffj, hstj ⟩ := hj jk hjk4
    refine ⟨ ?_, ?_ ⟩
    · rw [hstj, hjk]; exact hsat _ ((stepped_iff _ _ (by omega)).mpr hstepped)
    · rw [hoffj, hjk, hoff0]; simp [sat]
  obtain ⟨ i', _, hwi' ⟩ := hwid jk hjk4 hfit
  have hw0 : w.val ≠ 0 := by have := W_pos i' (by omega); omega
  have hwk : w.val = k := by
    rcases hwit with h | ⟨ j, hj4, hwj, hst, _ ⟩
    · exact absurd h hw0
    · by_contra hne
      have hz := hother j hj4 (by omega)
      rw [(hj j hj4).2, hz] at hst
      simp [sat] at hst
  simp only [htabv, ↓reduceIte, show ¬ w = 0#u32 by scalar_tac]
  simp only [WP.spec_ok]
  exact ⟨ w, rfl, hwk ⟩


/-! ## Resolution -/

/-- Property `get` of the sources: `v` is what the first source naming it
says, at index `f`, or the fallback `fb` at `f = l.length` when none does. -/
def First {β : Type} (get : indent.Say → Option β) (l : List indent.Say) (fb v : β) (f : Nat) : Prop :=
  (∀ j < f, (l[j]?).bind get = none) ∧
    ((f < l.length ∧ (l[f]?).bind get = some v) ∨ (f = l.length ∧ v = fb))

/-- The same over the sources before `i`. -/
def Taken {β : Type} (get : indent.Say → Option β) (l : List indent.Say) (fb v : β) (f i : Nat) : Prop :=
  (f = l.length ∧ v = fb ∧ ∀ j < i, (l[j]?).bind get = none) ∨
    (f < i ∧ (l[f]?).bind get = some v ∧ ∀ j < f, (l[j]?).bind get = none)

theorem taken_first {β : Type} (get : indent.Say → Option β) (l : List indent.Say) (fb v : β) (f : Nat)
    (h : Taken get l fb v f l.length) : First get l fb v f := by
  rcases h with ⟨ hf, hv, hnone ⟩ | ⟨ hf, hv, hnone ⟩
  · exact ⟨ fun j hj => hnone j (by omega), Or.inr ⟨ hf, hv ⟩ ⟩
  · exact ⟨ hnone, Or.inl ⟨ hf, hv ⟩ ⟩

/-- One source more: `first` keeps an earlier source's word, else takes this
one's. -/
theorem first_taken {β : Type} (get : indent.Say → Option β) (l : List indent.Say) (fb v : β)
    (f i n : Usize) (hn : n.val = l.length) (hi : i.val < l.length)
    (h : Taken get l fb v f.val i.val) :
    indent.first (get l[i.val]) v f i n ⦃ r => Taken get l fb r.1 r.2.val (i.val + 1) ⦄ := by
  unfold indent.first
  have hget : (l[i.val]?).bind get = get l[i.val] := by simp [List.getElem?_eq_getElem hi]
  split
  next hfn =>
    have hf : f.val = l.length := by rw [← hn]; scalar_tac
    have ⟨ _, hv, hnone ⟩ : f.val = l.length ∧ v = fb ∧ ∀ j < i.val, (l[j]?).bind get = none := by
      rcases h with h | ⟨ hf', _ ⟩
      · exact h
      · omega
    split
    next hnone' =>
      simp only [WP.spec_ok]
      refine Or.inl ⟨ hf, hv, fun j hj => ?_ ⟩
      rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hj) with h | h
      · exact hnone j h
      · subst h; rwa [hget]
    next x hsome =>
      simp only [WP.spec_ok]
      exact Or.inr ⟨ by omega, by rwa [hget], hnone ⟩
  next hfn =>
    simp only [WP.spec_ok]
    rcases h with ⟨ hf, _, _ ⟩ | ⟨ hf, hv, hnone ⟩
    · exact absurd (by scalar_tac) hfn
    · exact Or.inr ⟨ by omega, hv, hnone ⟩

/-- The loop over the sources takes each property from the first source
naming it. -/
theorem resolve_loop_first (sources : Slice indent.Say) (fs : indent.Style) (fw : U32) :
    indent.resolve_loop sources (Slice.len sources) fs fw fw (Slice.len sources) (Slice.len sources)
      (Slice.len sources) 0#usize ⦃ r =>
      Taken (·.style) sources.val fs r.1 r.2.2.2.1.val sources.val.length ∧
      Taken (·.width) sources.val fw r.2.1 r.2.2.2.2.1.val sources.val.length ∧
      Taken (·.tab) sources.val fw r.2.2.1 r.2.2.2.2.2.val sources.val.length ⦄ := by
  unfold indent.resolve_loop
  apply loop.spec_decr_nat
    (fun s : indent.Style × U32 × U32 × Usize × Usize × Usize × Usize =>
      sources.val.length - s.2.2.2.2.2.2.val)
    (fun s => s.2.2.2.2.2.2.val ≤ sources.val.length ∧
      Taken (·.style) sources.val fs s.1 s.2.2.2.1.val s.2.2.2.2.2.2.val ∧
      Taken (·.width) sources.val fw s.2.1 s.2.2.2.2.1.val s.2.2.2.2.2.2.val ∧
      Taken (·.tab) sources.val fw s.2.2.1 s.2.2.2.2.2.1.val s.2.2.2.2.2.2.val)
  · intro ⟨ st, wd, tb, sf, wf, tf, i ⟩ ⟨ hi, hs, hw, ht ⟩
    simp only at hi hs hw ht
    unfold indent.resolve_loop.body
    try dsimp only
    split
    next hlt =>
      have hil : i.val < sources.val.length := by scalar_tac
      have hn : (Slice.len sources).val = sources.val.length := by simp
      step as ⟨ say, hsay ⟩
      subst hsay
      apply WP.spec_bind (first_taken (·.style) sources.val fs st sf i _ hn hil hs)
      rintro ⟨ st1, sf1 ⟩ hs1
      apply WP.spec_bind (first_taken (·.width) sources.val fw wd wf i _ hn hil hw)
      rintro ⟨ wd1, wf1 ⟩ hw1
      apply WP.spec_bind (first_taken (·.tab) sources.val fw tb tf i _ hn hil ht)
      rintro ⟨ tb1, tf1 ⟩ ht1
      step as ⟨ i1, hi1 ⟩
      simp only at hs1 hw1 ht1
      rw [← hi1] at hs1 hw1 ht1
      exact ⟨ by scalar_tac, hs1, hw1, ht1, by scalar_tac ⟩
    next hge =>
      simp only [WP.spec_ok]
      have : i.val = sources.val.length := by scalar_tac
      rw [this] at hs hw ht
      exact ⟨ hs, hw, ht ⟩
  · refine ⟨ by simp, ?_, ?_, ?_ ⟩ <;> exact Or.inl ⟨ by simp, rfl, fun j hj => by simp at hj ⟩

/-- A width held to 1–16 columns. -/
def clampN (v : Nat) : Nat := if v < 1 then 1 else if 16 < v then 16 else v

theorem clamp_spec (w : U32) : indent.clamp w ⦃ r => r.val = clampN w.val ⦄ := by
  unfold indent.clamp clampN
  split_ifs <;> simp_all

/-- `finish` keeps the style and its source and the clamped tab width and
its source, and under a space style the clamped indent width and its
source. -/
theorem finish_keeps (st : indent.Style) (sf : Usize) (wd : U32) (wf : Usize) (tb : U32) (tf : Usize) :
    indent.finish st sf wd wf tb tf ⦃ r =>
      r.style = st ∧ r.from.val[0]! = sf ∧ r.from.val[2]! = tf ∧ r.tab.val = clampN tb.val ∧
      (st = .Spaces → r.from.val[1]! = wf ∧ r.width.val = clampN wd.val) ⦄ := by
  unfold indent.finish
  cases st <;> simp only [bind_ok] <;>
    apply WP.spec_bind (clamp_spec _) <;> intro cw hcw <;>
    apply WP.spec_bind (clamp_spec _) <;> intro ct hct <;>
    simp [WP.spec_ok, Array.make, hcw, hct]

/-- Under a tab style the indent width is the tab width, from the same
source. -/
theorem finish_tabs_one_width (st : indent.Style) (sf : Usize) (wd : U32) (wf : Usize) (tb : U32)
    (tf : Usize) :
    indent.finish st sf wd wf tb tf ⦃ r =>
      r.style = .Tabs → r.width = r.tab ∧ r.from.val[1]! = r.from.val[2]! ⦄ := by
  unfold indent.finish
  cases st
  · simp only [bind_ok]
    apply WP.spec_bind (clamp_spec _); intro cw _
    apply WP.spec_bind (clamp_spec _); intro ct _
    simp
  · simp only [bind_ok]
    apply WP.spec_bind (clamp_spec _); intro cw hcw
    apply WP.spec_bind (clamp_spec _); intro ct hct
    simp only [WP.spec_ok, Array.make]
    intro _
    exact ⟨ UScalar.eq_of_val_eq (by rw [hcw, hct]), by simp ⟩

/-- Both widths `finish` returns are 1 to 16 columns. -/
theorem finish_bounds (st : indent.Style) (sf : Usize) (wd : U32) (wf : Usize) (tb : U32) (tf : Usize) :
    indent.finish st sf wd wf tb tf ⦃ r =>
      1 ≤ r.width.val ∧ r.width.val ≤ 16 ∧ 1 ≤ r.tab.val ∧ r.tab.val ≤ 16 ⦄ := by
  have hc : ∀ w, indent.clamp w ⦃ r => 1 ≤ r.val ∧ r.val ≤ 16 ⦄ := by
    intro w
    unfold indent.clamp
    split_ifs <;> simp only [WP.spec_ok] <;> scalar_tac
  unfold indent.finish
  cases st <;> simp only [bind_ok] <;>
    apply WP.spec_bind (hc _) <;> intro cw hcw <;>
    apply WP.spec_bind (hc _) <;> intro ct hct <;>
    simp only [WP.spec_ok] <;> omega

/-- Each property is the first source's that names it, else the fallback,
and `from` is that source's index (`sources.len()` for the fallback); the
widths are then held to 1–16. A tab style's indent width is its tab width
(`resolve_tabs_one_width`), so the indent width is the first named only
under a space style. -/
theorem resolve_first_say (sources : Slice indent.Say) (fs : indent.Style) (fw : U32) :
    indent.resolve sources fs fw ⦃ r =>
      First (·.style) sources.val fs r.style (r.from.val[0]!).val ∧
      (∃ tb, First (·.tab) sources.val fw tb (r.from.val[2]!).val ∧ r.tab.val = clampN tb.val) ∧
      (r.style = .Spaces →
        ∃ wd, First (·.width) sources.val fw wd (r.from.val[1]!).val ∧ r.width.val = clampN wd.val) ⦄ := by
  unfold indent.resolve
  apply WP.spec_bind (resolve_loop_first sources fs fw)
  rintro ⟨ st, wd, tb, sf, wf, tf ⟩ ⟨ hs, hw, ht ⟩
  apply WP.spec_mono (finish_keeps st sf wd wf tb tf)
  rintro r ⟨ hst, h0, h2, htb, hsp ⟩
  refine ⟨ by rw [hst, h0]; exact taken_first _ _ _ _ _ hs,
    ⟨ tb, by rw [h2]; exact taken_first _ _ _ _ _ ht, htb ⟩, fun hs' => ?_ ⟩
  obtain ⟨ h1, hwd ⟩ := hsp (hst ▸ hs')
  exact ⟨ wd, by rw [h1]; exact taken_first _ _ _ _ _ hw, hwd ⟩

/-- A resolved tab style has one width: the indent width is the tab width,
and both come from the same source. -/
theorem resolve_tabs_one_width (sources : Slice indent.Say) (fs : indent.Style) (fw : U32) :
    indent.resolve sources fs fw ⦃ r =>
      r.style = .Tabs → r.width = r.tab ∧ r.from.val[1]! = r.from.val[2]! ⦄ := by
  unfold indent.resolve
  apply WP.spec_bind (resolve_loop_first sources fs fw)
  rintro ⟨ st, wd, tb, sf, wf, tf ⟩ _
  exact finish_tabs_one_width st sf wd wf tb tf

/-- Both widths are 1 to 16 columns, whatever the sources say. -/
theorem resolve_bounds (sources : Slice indent.Say) (fs : indent.Style) (fw : U32) :
    indent.resolve sources fs fw ⦃ r =>
      1 ≤ r.width.val ∧ r.width.val ≤ 16 ∧ 1 ≤ r.tab.val ∧ r.tab.val ≤ 16 ⦄ := by
  unfold indent.resolve
  apply WP.spec_bind (resolve_loop_first sources fs fw)
  rintro ⟨ st, wd, tb, sf, wf, tf ⟩ _
  exact finish_bounds st sf wd wf tb tf


/-! ## Columns: what whitespace reaches, and the whitespace for a column -/

/-- One blank byte's step from column `c`: a tab to the next multiple of
`tab`, a space one column, held at `u32::MAX`. -/
def advance (tab c : Nat) (b : U8) : Nat :=
  if b.val = 9 then min (c + (tab - c % tab)) U32.max else min (c + 1) U32.max

/-- The column the leading blanks of `l` reach from column `c`. -/
def reachFrom (tab : Nat) : Nat → List U8 → Nat
  | c, [] => c
  | c, b :: rest => if b.val = 32 ∨ b.val = 9 then reachFrom tab (advance tab c b) rest else c

theorem stop_spec (tab : U32) : indent.stop tab ⦃ r => r.val = max tab.val 1 ⦄ := by
  unfold indent.stop
  split
  · simp_all
  · have : tab.val ≠ 0 := by intro h; simp_all
    simp only [WP.spec_ok]
    omega

/-- `reach` is the column the leading blanks reach, a tab advancing to the
next multiple of the tab width (a zero width counting as one). -/
theorem reach_spec (line : Slice U8) (tab : U32) :
    indent.reach line tab ⦃ r => r.val = reachFrom (max tab.val 1) 0 line.val ⦄ := by
  unfold indent.reach
  apply WP.spec_bind (stop_spec tab)
  intro t ht
  rw [← ht]
  unfold indent.reach_loop
  apply loop.spec_decr_nat
    (fun s : U32 × Usize => line.val.length - s.2.val)
    (fun s => s.2.val ≤ line.val.length ∧
      reachFrom t.val s.1.val (line.val.drop s.2.val) = reachFrom t.val 0 line.val)
  · intro ⟨ column, i ⟩ ⟨ hi, hinv ⟩
    simp only at hi hinv
    have htpos : 0 < t.val := by rw [ht]; omega
    unfold indent.reach_loop.body
    try dsimp only
    split
    next hlt =>
      have hil : i.val < line.val.length := by scalar_tac
      rw [List.drop_eq_getElem_cons hil] at hinv
      step as ⟨ b, hb ⟩
      rw [← hb] at hinv
      split
      next h32 =>
        have hb32 : b.val = 32 := by rw [h32]; rfl
        split
        next h9 => rw [h9] at h32; cases h32
        next _ =>
          simp only [bind_ok]
          step as ⟨ i1, hi1 ⟩
          refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
          rw [← hinv, hi1, reachFrom]
          simp [hb32, advance, u32_saturating_add_val]
      next hn32 =>
        have hb32 : b.val ≠ 32 := by intro h; exact hn32 (UScalar.eq_of_val_eq h)
        split
        next h9 =>
          have hb9 : b.val = 9 := by rw [h9]; rfl
          step as ⟨ r, hr ⟩
          step as ⟨ d, hd ⟩
          step as ⟨ i1, hi1 ⟩
          refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
          rw [← hinv, hi1, reachFrom]
          simp [hb9, advance, u32_saturating_add_val, hd, hr]
        next hn9 =>
          have hb9 : b.val ≠ 9 := by intro h; exact hn9 (UScalar.eq_of_val_eq h)
          simp only [WP.spec_ok]
          rw [← hinv, reachFrom]
          simp [hb32, hb9]
    next hge =>
      simp only [WP.spec_ok]
      have : i.val = line.val.length := by scalar_tac
      rw [this, List.drop_length] at hinv
      simpa [reachFrom] using hinv
  · exact ⟨ by simp, rfl ⟩

theorem reach_spaces (tab c n : Nat) (rest : List U8) (h : c + n ≤ U32.max) :
    reachFrom tab c (List.replicate n 32#u8 ++ rest) = reachFrom tab (c + n) rest := by
  induction n generalizing c with
  | zero => simp
  | succ n ih =>
    rw [List.replicate_succ, List.cons_append, reachFrom]
    simp only [show (32#u8 : U8).val = 32 from rfl, true_or, ↓reduceIte]
    have hstep : advance tab c 32#u8 = c + 1 := by
      simp only [advance, show ¬ (32#u8 : U8).val = 9 from by decide, ↓reduceIte]
      omega
    rw [hstep, ih (c + 1) (by omega)]
    rw [Nat.add_assoc, Nat.add_comm 1 n]

theorem reach_tabs (tab k n : Nat) (rest : List U8)
    (h : (k + n) * tab ≤ U32.max) :
    reachFrom tab (k * tab) (List.replicate n 9#u8 ++ rest) = reachFrom tab ((k + n) * tab) rest := by
  induction n generalizing k with
  | zero => simp
  | succ n ih =>
    rw [List.replicate_succ, List.cons_append, reachFrom]
    simp only [show (9#u8 : U8).val = 9 from rfl, or_true, ↓reduceIte]
    have hstep : advance tab (k * tab) 9#u8 = (k + 1) * tab := by
      have h2 : (k + 1) * tab ≤ U32.max := le_trans (Nat.mul_le_mul_right tab (by omega)) h
      rw [Nat.add_mul, Nat.one_mul] at h2 ⊢
      simp only [advance, show (9#u8 : U8).val = 9 from rfl, ↓reduceIte, Nat.mul_mod_left,
        Nat.sub_zero]
      omega
    rw [hstep, ih (k + 1) (by rw [show k + 1 + n = k + (n + 1) by omega]; exact h)]
    rw [show k + 1 + n = k + (n + 1) by omega]

/-- The whitespace `layout` writes for a column reaches exactly that
column, and a space style writes no tab. -/
theorem layout_reach (columns tab : U32) (style : indent.Style) :
    indent.layout columns tab style ⦃ l =>
      (style = .Spaces → l.tabs.val = 0) ∧
      reachFrom (max tab.val 1) 0
        (List.replicate l.tabs.val 9#u8 ++ List.replicate l.spaces.val 32#u8) = columns.val ⦄ := by
  unfold indent.layout
  apply WP.spec_bind (stop_spec tab)
  intro t ht
  rw [← ht]
  have htpos : 0 < t.val := by rw [ht]; omega
  have hmax : columns.val ≤ U32.max := by scalar_tac
  cases style
  · dsimp only
    simp only [WP.spec_ok]
    refine ⟨ fun _ => rfl, ?_ ⟩
    rw [show (0#u32 : U32).val = 0 from rfl, List.replicate_zero, List.nil_append]
    have := reach_spaces t.val 0 columns.val [] (by omega)
    simpa [reachFrom] using this
  · dsimp only
    step as ⟨ q, hq ⟩
    step as ⟨ m, hm ⟩
    refine ⟨ fun h => indent.Style.noConfusion h, ?_ ⟩
    have hdiv : columns.val / t.val * t.val + columns.val % t.val = columns.val :=
      Nat.div_add_mod' columns.val t.val
    have h1 := reach_tabs t.val 0 q.val (List.replicate m.val 32#u8)
      (by rw [hq]; simp only [Nat.zero_add]; have := Nat.div_mul_le_self columns.val t.val; omega)
    simp only [Nat.zero_mul, Nat.zero_add] at h1
    have h2 := reach_spaces t.val (q.val * t.val) m.val [] (by rw [hq, hm]; omega)
    rw [List.append_nil] at h2
    rw [h1, h2]
    simp only [reachFrom]
    rw [hq, hm]
    omega

end Strop.Kernel.Indent
