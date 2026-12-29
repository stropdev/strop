import Extracted.StropKernel
import Kernel.EditSpan

/-!
# Cursor remap after mirrored edits (`#513`, `POS-10`)

Theorems over the Aeneas translation of `strop_kernel::selections::remap_after_inserts`:

- `map_span_grow_exact`: total specification of `editmap.map_span` with `grow_at_end = true`.
- `span_through_journal_spec`: `span_through_journal` folds `mapSpanGrowStep`
  over every applied journal entry, with zero hypotheses (total).
- `remap_after_inserts_spec`: total exact specification of `remap_after_inserts`:
  if `old` matches the first `(cursor, edit_start, landing)` entry in `cursors`,
  the cursor lands at `min ((spanThroughJournalSpec edit_start journal).1 + landing) Usize.max`;
  otherwise the anchor lands at `(spanThroughJournalSpec old journal).2`.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel

/-- Pure specification of one `editmap.map_span _ _ s e ne true` step over `Nat`. -/
def mapSpanGrowStep (span : Nat × Nat) (edit : Usize × Usize × Usize) : Nat × Nat :=
  let (a, b) := span
  let (s, e, ne) := edit
  let a' :=
    if a ≤ s.val then a
    else if e.val ≤ a then min (ne.val + (a - e.val)) Usize.max
    else s.val
  let b' :=
    if b < s.val then b
    else if b ≤ e.val then ne.val
    else min (ne.val + (b - e.val)) Usize.max
  (a', b')

/-- Pure specification of `selections.span_through_journal`. -/
def spanThroughJournalSpec (a : Usize) (journal : List (Usize × Usize × Usize)) : Nat × Nat :=
  journal.foldl mapSpanGrowStep (a.val, a.val)

/-- Pure specification of `selections.remap_after_inserts` (`#513`, `POS-10`). -/
def remapAfterInsertsSpec (old : Usize)
    (journal cursors : List (Usize × Usize × Usize)) : Nat :=
  match cursors.find? (fun c => c.1 == old) with
  | some (_, start, landing) =>
      min ((spanThroughJournalSpec start journal).1 + landing.val) Usize.max
  | none =>
      (spanThroughJournalSpec old journal).2

theorem map_span_grow_exact (a b s e ne : Usize) :
    editmap.map_span a b s e ne true ⦃ r =>
      (r.1.val, r.2.val) = mapSpanGrowStep (a.val, b.val) (s, e, ne) ⦄ := by
  unfold editmap.map_span mapSpanGrowStep
  split_ifs <;> (try simp only [lift]) <;> step* <;>
    (try simp only [saturating_add_val]) <;>
    constructor <;> (try split_ifs) <;> scalar_tac

theorem span_through_journal_loop_spec (journal : Slice (Usize × Usize × Usize))
    (left right k : Usize) (hk : k.val ≤ journal.val.length) :
    selections.span_through_journal_loop journal left right k ⦃ r =>
      (r.1.val, r.2.val) = (journal.val.drop k.val).foldl mapSpanGrowStep (left.val, right.val) ⦄ := by
  unfold selections.span_through_journal_loop
  apply loop.spec_decr_nat
    (fun (st : Usize × Usize × Usize) => journal.val.length - st.2.2.val)
    (fun (st : Usize × Usize × Usize) =>
      st.2.2.val ≤ journal.val.length ∧
      (journal.val.drop st.2.2.val).foldl mapSpanGrowStep (st.1.val, st.2.1.val) =
        (journal.val.drop k.val).foldl mapSpanGrowStep (left.val, right.val))
  · intro ⟨ l, r, j ⟩ ⟨ hj, hfold ⟩
    simp only at hj hfold
    unfold selections.span_through_journal_loop.body
    try dsimp only
    split
    next hlt =>
      have hlt' : j.val < journal.val.length := by scalar_tac
      step as ⟨ s, e, ne, he ⟩
      have he' : journal.val[j.val] = (s, e, ne) := he.symm
      clear he
      step with map_span_grow_exact l r s e ne as ⟨ l1, r1, hmap ⟩
      step as ⟨ j1, hj1 ⟩
      refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
      have hdrop : journal.val.drop j.val = (s, e, ne) :: journal.val.drop (j.val + 1) := by
        rw [List.drop_eq_getElem_cons hlt', he']
      rw [hj1, ← hfold, hdrop, List.foldl_cons, ← hmap]
    next hge =>
      have hjeq : j.val = journal.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [← hfold, hjeq, List.drop_length, List.foldl_nil]
  · exact ⟨ hk, rfl ⟩

theorem span_through_journal_spec (a : Usize) (journal : Slice (Usize × Usize × Usize)) :
    selections.span_through_journal a journal ⦃ r =>
      (r.1.val, r.2.val) = spanThroughJournalSpec a journal.val ⦄ := by
  unfold selections.span_through_journal spanThroughJournalSpec
  apply WP.spec_mono (span_through_journal_loop_spec journal a a 0#usize (by simp))
  intro r hr
  simpa using hr

theorem remap_after_inserts_loop_spec (old : Usize)
    (journal cursors : Slice (Usize × Usize × Usize)) (k : Usize)
    (hk : k.val ≤ cursors.val.length) :
    selections.remap_after_inserts_loop old journal cursors k ⦃ r =>
      r.val = remapAfterInsertsSpec old journal.val (cursors.val.drop k.val) ⦄ := by
  unfold selections.remap_after_inserts_loop
  apply loop.spec_decr_nat
    (fun (j : Usize) => cursors.val.length - j.val)
    (fun (j : Usize) =>
      j.val ≤ cursors.val.length ∧
      remapAfterInsertsSpec old journal.val (cursors.val.drop j.val) =
        remapAfterInsertsSpec old journal.val (cursors.val.drop k.val))
  · intro j ⟨ hj, hspec ⟩
    unfold selections.remap_after_inserts_loop.body
    try dsimp only
    split
    next hlt =>
      have hlt' : j.val < cursors.val.length := by scalar_tac
      step as ⟨ c0, c1, c2, hc ⟩
      have hc' : cursors.val[j.val] = (c0, c1, c2) := hc.symm
      clear hc
      have hdrop : cursors.val.drop j.val = (c0, c1, c2) :: cursors.val.drop (j.val + 1) := by
        rw [List.drop_eq_getElem_cons hlt', hc']
      split
      next heq =>
        step with span_through_journal_spec c1 journal as ⟨ left, right, hspan ⟩
        simp only [lift, bind_ok, WP.spec_ok]
        rw [← hspec, hdrop]
        unfold remapAfterInsertsSpec
        have hbeq : (c0 == old) = true := beq_iff_eq.mpr heq
        simp only [List.find?_cons, hbeq]
        have hleft : left.val = (spanThroughJournalSpec c1 journal.val).1 := by
          exact congrArg Prod.fst hspan
        rw [saturating_add_val, hleft]
      next hne =>
        step as ⟨ j1, hj1 ⟩
        refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
        rw [hj1, ← hspec, hdrop]
        unfold remapAfterInsertsSpec
        have hbeq : (c0 == old) = false := beq_false_of_ne hne
        simp only [List.find?_cons, hbeq]
    next hge =>
      have hjeq : j.val = cursors.val.length := by scalar_tac
      step with span_through_journal_spec old journal as ⟨ left, right, hspan ⟩
      rw [← hspec, hjeq, List.drop_length]
      unfold remapAfterInsertsSpec
      simp only [List.find?_nil]
      exact congrArg Prod.snd hspan
  · exact ⟨ hk, rfl ⟩

/-- `remap_after_inserts` is total and computes `remapAfterInsertsSpec`
for every position, journal, and cursor-edit table (`#513`, `POS-10`). -/
theorem remap_after_inserts_spec (old : Usize)
    (journal cursors : Slice (Usize × Usize × Usize)) :
    selections.remap_after_inserts old journal cursors ⦃ r =>
      r.val = remapAfterInsertsSpec old journal.val cursors.val ⦄ := by
  unfold selections.remap_after_inserts
  apply WP.spec_mono (remap_after_inserts_loop_spec old journal cursors 0#usize (by simp))
  intro r hr
  simpa using hr

end Strop.Kernel
