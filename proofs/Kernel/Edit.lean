import Extracted.StropKernel

/-!
# The byte semantics of an edit batch (#510)

Theorems over the Aeneas translation of `strop_kernel::edit`: what text a
batch of replacements gives and the journal it leaves.

This first layer states what the production callers rely on before anything
else: `extent`, `journal`, `result_len` and `assemble` never fail on any
input. `extent` and `result_len` saturate; `journal` and `assemble` write only
inside the slices they are given (a refused index stops the copy, never an
out-of-bounds write), and keep their lengths. The content theorems (EDIT-6 to
EDIT-8, HIST-3: the assembled text, the journal's entries, positions mapped
through it, undo restoring the base text) follow in the proofs PR.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel.Edit

theorem sat_add_val (x y : Usize) :
    (core.num.Usize.saturating_add x y).val = min (x.val + y.val) Usize.max := by
  simp only [core.num.Usize.saturating_add, UScalar.saturating_add, UScalar.val,
    BitVec.toNat_ofNat, UScalar.max_USize_eq]
  have hmax : Usize.max < 2 ^ UScalarTy.Usize.numBits := by
    simp [Usize.max, Usize.numBits]
  rw [Nat.mod_eq_of_lt (by omega), Nat.min_comm]

theorem sat_sub_val (x y : Usize) :
    (core.num.Usize.saturating_sub x y).val = x.val - y.val := by
  simp only [core.num.Usize.saturating_sub, UScalar.saturating_sub, UScalar.val,
    BitVec.toNat_ofNat, Nat.zero_max]
  have := x.hBounds
  rw [Nat.mod_eq_of_lt (by simp only [UScalar.val] at this; omega)]

/-- The saturating operations, as steps. -/
@[step]
theorem lift_sat_add (x y : Usize) :
    lift (core.num.Usize.saturating_add x y) ⦃ r => r.val = min (x.val + y.val) Usize.max ⦄ := by
  simp only [lift, WP.spec_ok]; exact sat_add_val x y

@[step]
theorem lift_sat_sub (x y : Usize) :
    lift (core.num.Usize.saturating_sub x y) ⦃ r => r.val = x.val - y.val ⦄ := by
  simp only [lift, WP.spec_ok]; exact sat_sub_val x y

/-- `extent` is `(start, end, start + inserted)`, saturating, for every input. -/
@[step]
theorem extent_spec (s e n : Usize) :
    edit.extent s e n ⦃ r => r.1 = s ∧ r.2.1 = e ∧
      r.2.2.val = min (s.val + n.val) Usize.max ⦄ := by
  unfold edit.extent
  step as ⟨ i, hi ⟩
  simp [hi]

/-- `journal`'s loop never fails and keeps `out`'s length. -/
theorem journal_loop_total (batch : Slice edit.Replacement)
    (out : Slice (Usize × Usize × Usize)) (j : Usize)
    (hj : j.val ≤ batch.val.length) :
    edit.journal_loop batch out j ⦃ r => r.val.length = out.val.length ⦄ := by
  unfold edit.journal_loop
  apply loop.spec_decr_nat
    (fun s : Slice (Usize × Usize × Usize) × Usize => batch.val.length - s.2.val)
    (fun s => s.2.val ≤ batch.val.length ∧ s.1.val.length = out.val.length)
  · intro ⟨ s, j' ⟩ ⟨ hj', hl ⟩
    simp only at hj' hl
    unfold edit.journal_loop.body
    try dsimp only
    split
    next hlt =>
      split
      next hlt2 =>
        have hb : j'.val < batch.val.length := by scalar_tac
        have hs : j'.val < s.val.length := by scalar_tac
        step as ⟨ i3, hi3 ⟩
        step as ⟨ i4, hi4 ⟩
        step as ⟨ rep, hrep ⟩
        step as ⟨ t, ht ⟩
        step as ⟨ s1, hs1 ⟩
        step as ⟨ j1, hj1 ⟩
        refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
        simp [hs1, hl]
      next hge => simp_all
    next hge => simp_all
  · exact ⟨ hj, rfl ⟩

/-- `journal` never fails and keeps `out`'s length. -/
theorem journal_total (batch : Slice edit.Replacement)
    (out : Slice (Usize × Usize × Usize)) :
    edit.journal batch out ⦃ r => r.val.length = out.val.length ⦄ := by
  unfold edit.journal
  exact journal_loop_total batch out 0#usize (by simp)

/-- `result_len`'s loop never fails. -/
theorem result_len_loop_total (batch : Slice edit.Replacement)
    (removed added k : Usize) (hk : k.val ≤ batch.val.length) :
    edit.result_len_loop batch removed added k ⦃ _ => True ⦄ := by
  unfold edit.result_len_loop
  apply loop.spec_decr_nat
    (fun s : Usize × Usize × Usize => batch.val.length - s.2.2.val)
    (fun s => s.2.2.val ≤ batch.val.length)
  · intro ⟨ rm, ad, k' ⟩ hk'
    simp only at hk'
    unfold edit.result_len_loop.body
    try dsimp only
    split
    next hlt =>
      have hb : k'.val < batch.val.length := by scalar_tac
      step as ⟨ rep, hrep ⟩
      step as ⟨ i1, hi1 ⟩
      step as ⟨ rm1, hrm1 ⟩
      step as ⟨ ad1, had1 ⟩
      step as ⟨ k1, hk1 ⟩
      refine ⟨ by scalar_tac, by scalar_tac ⟩
    next hge => simp_all
  · exact hk

/-- `result_len` never fails. -/
theorem result_len_total (base_len : Usize) (batch : Slice edit.Replacement) :
    edit.result_len base_len batch ⦃ _ => True ⦄ := by
  unfold edit.result_len
  step with result_len_loop_total as ⟨ ra, hra ⟩
  step as ⟨ i, hi ⟩

/-- `copy`'s loop never fails and keeps `out`'s length. -/
theorem copy_loop_total (from_ : Slice U8) (last : Usize) (out : Slice U8) (i w : Usize) :
    edit.copy_loop from_ last out i w ⦃ r => r.2.val.length = out.val.length ⦄ := by
  unfold edit.copy_loop
  apply loop.spec_decr_nat
    (fun s : Slice U8 × Usize × Usize => from_.val.length - s.2.1.val)
    (fun s => s.1.val.length = out.val.length)
  · intro ⟨ s, i', w' ⟩ hl
    simp only at hl
    unfold edit.copy_loop.body
    try dsimp only
    split
    next hlt =>
      split
      next hlt2 =>
        split
        next hlt3 =>
          have h2 : i'.val < from_.val.length := by scalar_tac
          have h3 : w'.val < s.val.length := by scalar_tac
          step as ⟨ b, hb ⟩
          step as ⟨ s1, hs1 ⟩
          step as ⟨ i4, hi4 ⟩
          step as ⟨ w1, hw1 ⟩
          refine ⟨ ?_, by scalar_tac ⟩
          simp [hs1, hl]
        next hge => simp_all
      next hge => simp_all
    next hge => simp_all
  · rfl

/-- `copy` never fails and keeps `out`'s length. -/
@[step]
theorem copy_total (from_ : Slice U8) (first last : Usize) (out : Slice U8) (at_ : Usize) :
    edit.copy from_ first last out at_ ⦃ r => r.2.val.length = out.val.length ⦄ := by
  unfold edit.copy
  exact copy_loop_total from_ last out first at_

/-- `assemble`'s loop never fails and keeps `out`'s length. -/
theorem assemble_loop_total (base : Slice U8) (batch : Slice edit.Replacement)
    (texts out : Slice U8) (at_ t w k : Usize) (hk : k.val ≤ batch.val.length) :
    edit.assemble_loop base batch texts out at_ t w k ⦃ r =>
      r.1.val.length = out.val.length ⦄ := by
  unfold edit.assemble_loop
  apply loop.spec_decr_nat
    (fun s : Slice U8 × Usize × Usize × Usize × Usize => batch.val.length - s.2.2.2.2.val)
    (fun s => s.2.2.2.2.val ≤ batch.val.length ∧ s.1.val.length = out.val.length)
  · intro ⟨ s, a, t', w', k' ⟩ ⟨ hk', hl ⟩
    simp only at hk' hl
    unfold edit.assemble_loop.body
    try dsimp only
    split
    next hlt =>
      have hb : k'.val < batch.val.length := by scalar_tac
      step as ⟨ rep, hrep ⟩
      step as ⟨ w1, o1, hp1 ⟩
      step as ⟨ next, hnext ⟩
      step as ⟨ w2, o2, hp2 ⟩
      step as ⟨ k1, hk1 ⟩
      refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
      simp [hp2, hp1, hl]
    next hge => simp_all
  · exact ⟨ hk, rfl ⟩

/-- `assemble` never fails and keeps `out`'s length. -/
theorem assemble_total (base : Slice U8) (batch : Slice edit.Replacement)
    (texts out : Slice U8) :
    edit.assemble base batch texts out ⦃ r => r.val.length = out.val.length ⦄ := by
  unfold edit.assemble
  step with assemble_loop_total as ⟨ r, hr, hr2, hr3 ⟩
  step as ⟨ w3, o3, hp ⟩
  omega

end Strop.Kernel.Edit
