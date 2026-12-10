import Extracted.StropKernel

/-!
# The room guard

The functions that append to a `Vec` first ask `roomy`: the vector and the
inputs each hold fewer than `usize::MAX / 8` items. No real slice or `Vec`
does more, so the guard passes on every real input; a refused call appends
nothing. Under it no length sum and no push can overflow, which is what lets
those functions be proved total (`#509`): their theorems need no hypothesis
the caller must establish.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel

theorem usize_max_ge : 4294967295 ≤ Usize.max := by
  rcases Usize.bounds_eq with h | h <;> simp [h, U32.max_eq, U64.max_eq]

theorem max_val : core.num.Usize.MAX.val = Usize.max := by
  simp [core.num.Usize.MAX]

/-- `roomy` is the three comparisons with `usize::MAX >> 3`, for every input. -/
@[step]
theorem roomy_spec (o a b : Usize) :
    roomy o a b ⦃ r => r = decide (o.val < Usize.max / 8 ∧ a.val < Usize.max / 8 ∧
      b.val < Usize.max / 8) ⦄ := by
  unfold roomy
  step as ⟨ bound, hb ⟩
  case hy => rcases System.Platform.numBits_eq with h | h <;> simp [h]
  have hb' : bound.val = Usize.max / 8 := by simpa [Nat.shiftRight_eq_div_pow] using hb
  split_ifs <;> simp_all

/-- A guarded call: when the guard holds, the guarded body's specification is
the call's. -/
theorem roomy_pass {α : Type} (o a b : Usize) (x y : Result α) (P : α → Prop)
    (h : o.val < Usize.max / 8 ∧ a.val < Usize.max / 8 ∧ b.val < Usize.max / 8)
    (hx : x ⦃ r => P r ⦄) :
    (do let c ← roomy o a b; if c then x else y) ⦃ r => P r ⦄ := by
  apply WP.spec_bind (roomy_spec o a b)
  intro c hc
  subst hc
  simp only [h, and_self, decide_true, ↓reduceIte]
  exact hx

/-- A refused call returns what it was given. -/
theorem roomy_refuse {α : Type} (o a b : Usize) (x y : Result α) (P : α → Prop)
    (h : ¬ (o.val < Usize.max / 8 ∧ a.val < Usize.max / 8 ∧ b.val < Usize.max / 8))
    (hy : y ⦃ r => P r ⦄) :
    (do let c ← roomy o a b; if c then x else y) ⦃ r => P r ⦄ := by
  apply WP.spec_bind (roomy_spec o a b)
  intro c hc
  subst hc
  simp only [h, decide_false, Bool.false_eq_true, ↓reduceIte]
  exact hy

/-- A guarded call whichever way the guard goes: the guarded body meets the
specification when the guard holds, and the refused call (which returns what
it was given) meets it too. -/
theorem roomy_split {α : Type} (o a b : Usize) (x y : Result α) (P : α → Prop)
    (hx : (o.val < Usize.max / 8 ∧ a.val < Usize.max / 8 ∧ b.val < Usize.max / 8) →
      x ⦃ r => P r ⦄)
    (hy : y ⦃ r => P r ⦄) :
    (do let c ← roomy o a b; if c then x else y) ⦃ r => P r ⦄ := by
  apply WP.spec_bind (roomy_spec o a b)
  intro c hc
  subst hc
  by_cases h : o.val < Usize.max / 8 ∧ a.val < Usize.max / 8 ∧ b.val < Usize.max / 8
  · simp only [h, ↓reduceIte]; exact hx h
  · simp only [h, decide_false, Bool.false_eq_true, ↓reduceIte]; exact hy

end Strop.Kernel
