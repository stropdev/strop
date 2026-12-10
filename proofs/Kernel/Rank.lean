import Extracted.StropKernel
import Kernel.Roomy

/-!
# Ranking order (measured-performance RFC, 0.79 amendment)

Theorems over the Aeneas translation of `strop_kernel::rank`. A picker lists
its ranked rows in `before` order; ranking a catalog in chunks merges the
chunks with `merge`.

- `before_spec`: `before a b` is `Before a b`: `(b.score, a.length, a.item)`
  lexicographically below `(a.score, b.length, b.item)` (higher score, then
  shorter, then catalog order). It is irreflexive, asymmetric and
  transitive, and on keys with distinct `item` any two are ordered: a strict
  total order.
- `merge_spec`: `merge a b out` appends `mergeModel a b`, the stable merge
  (on a tie the row of `a` first), whenever `out` has room for the pushes;
  that list is a permutation of `a ++ b`, in `before` order when `a` and `b`
  are.
- `merge_is_sort`: folding `mergeModel` over ordered chunks, however the
  rows were split, gives the one ordered permutation of all the rows: what
  ordering them at once gives. Ranking in chunks on several threads lists
  exactly what ranking on one thread lists. No hypothesis on `item` is
  needed: two keys neither of which is `before` the other are equal.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel.Rank

/-! ## The order -/

/-- `a` is listed before `b`: `(b.score, a.length, a.item) < (a.score, b.length, b.item)`
lexicographically. -/
def Before (a b : rank.Key) : Prop :=
  b.score.val < a.score.val ∨ (b.score.val = a.score.val ∧
    (a.length.val < b.length.val ∨ (a.length.val = b.length.val ∧ a.item.val < b.item.val)))

instance (a b : rank.Key) : Decidable (Before a b) := by unfold Before; infer_instance

/-- Two keys neither of which is listed before the other are the same key. -/
theorem key_eq_of_not_before {a b : rank.Key} (h1 : ¬ Before a b) (h2 : ¬ Before b a) : a = b := by
  unfold Before at h1 h2
  obtain ⟨ s, l, i ⟩ := a
  obtain ⟨ s', l', i' ⟩ := b
  simp only at h1 h2
  have hs : s = s' := UScalar.eq_of_val_eq (by omega)
  have hl : l = l' := UScalar.eq_of_val_eq (by omega)
  have hi : i = i' := UScalar.eq_of_val_eq (by omega)
  subst hs hl hi
  rfl

/-- `before` decides `Before`, which is a strict total order on keys with
distinct catalog positions. -/
theorem before_spec (a b : rank.Key) :
    rank.before a b ⦃ r =>
      (r = true ↔ Before a b) ∧ ¬ Before a a ∧ (Before a b → ¬ Before b a) ∧
      (∀ c, Before a b → Before b c → Before a c) ∧
      (a.item.val ≠ b.item.val → Before a b ∨ Before b a) ⦄ := by
  unfold rank.before
  have order : ¬ Before a a ∧ (Before a b → ¬ Before b a) ∧
      (∀ c, Before a b → Before b c → Before a c) ∧
      (a.item.val ≠ b.item.val → Before a b ∨ Before b a) := by
    unfold Before
    refine ⟨ by omega, by omega, fun c => by omega, by omega ⟩
  split_ifs with h1 h2 <;> simp only [WP.spec_ok, decide_eq_true_eq] <;>
    refine ⟨ ?_, order ⟩ <;> unfold Before <;>
    simp only [bne_iff_ne, ne_eq, Decidable.not_not] at h1 <;>
    (try simp only [bne_iff_ne, ne_eq, Decidable.not_not] at h2) <;> scalar_tac

/-- The order a sorted run is in: no row is listed before an earlier one. -/
def Ordered (l : List rank.Key) : Prop := l.Pairwise (fun x y => ¬ Before y x)

/-- The comparator `List.merge` takes for the same order. -/
def le (x y : rank.Key) : Bool := !decide (Before y x)

theorem le_trans (x y z : rank.Key) : le x y → le y z → le x z := by
  simp only [le, Bool.not_eq_eq_eq_not, Bool.not_true, decide_eq_false_iff_not, Before]
  omega

theorem le_total (x y : rank.Key) : (le x y || le y x) = true := by
  simp only [le, Bool.or_eq_true, Bool.not_eq_eq_eq_not, Bool.not_true, decide_eq_false_iff_not,
    Before]
  omega

theorem ordered_iff (l : List rank.Key) : Ordered l ↔ l.Pairwise (fun x y => le x y) := by
  simp [Ordered, le]

/-! ## The merge -/

/-- The stable merge of two runs: on a tie the row of the first run. -/
def mergeModel : List rank.Key → List rank.Key → List rank.Key
  | [], b => b
  | x :: a, [] => x :: a
  | x :: a, y :: b =>
    if Before y x then y :: mergeModel (x :: a) b else x :: mergeModel a (y :: b)
termination_by a b => a.length + b.length

theorem mergeModel_nil_right (l : List rank.Key) : mergeModel l [] = l := by
  cases l <;> simp [mergeModel]

/-- The model is `List.merge` with the same order. -/
theorem mergeModel_eq_merge : ∀ (a b : List rank.Key), mergeModel a b = List.merge a b le
  | [], b => by simp [mergeModel]
  | x :: a, [] => by simp [mergeModel]
  | x :: a, y :: b => by
    rw [List.cons_merge_cons]
    by_cases h : Before y x
    · have := mergeModel_eq_merge (x :: a) b
      simp [mergeModel, h, le, this]
    · have := mergeModel_eq_merge a (y :: b)
      simp [mergeModel, h, le, this]
termination_by a b => a.length + b.length

theorem mergeModel_perm (a b : List rank.Key) : (mergeModel a b).Perm (a ++ b) := by
  rw [mergeModel_eq_merge]; exact List.merge_perm_append le

theorem mergeModel_ordered (a b : List rank.Key) (ha : Ordered a) (hb : Ordered b) :
    Ordered (mergeModel a b) := by
  rw [mergeModel_eq_merge, ordered_iff]
  rw [ordered_iff] at ha hb
  exact List.pairwise_merge le_trans le_total a b ha hb

theorem rank_zero_val : (0#usize : Usize).val = 0 := by simp

/-- The loop over both runs: on exit one run is spent, and what it pushed
followed by the merge of the rest is what the merge of both appends. -/
theorem merge_loop0_spec (a b : Slice rank.Key) (out : alloc.vec.Vec rank.Key) (i j : Usize)
    (hi : i.val ≤ a.val.length) (hj : j.val ≤ b.val.length)
    (hroom : out.val.length + (a.val.length - i.val) + (b.val.length - j.val) < Usize.max) :
    rank.merge_loop0 a b out i j ⦃ r =>
      (r.2.1.val = a.val.length ∨ r.2.2.val = b.val.length) ∧
      r.2.1.val ≤ a.val.length ∧ r.2.2.val ≤ b.val.length ∧
      r.1.val.length + (a.val.length - r.2.1.val) + (b.val.length - r.2.2.val) < Usize.max ∧
      r.1.val ++ mergeModel (a.val.drop r.2.1.val) (b.val.drop r.2.2.val) =
        out.val ++ mergeModel (a.val.drop i.val) (b.val.drop j.val) ⦄ := by
  unfold rank.merge_loop0
  apply loop.spec_decr_nat
    (fun s : alloc.vec.Vec rank.Key × Usize × Usize =>
      (a.val.length - s.2.1.val) + (b.val.length - s.2.2.val))
    (fun s => s.2.1.val ≤ a.val.length ∧ s.2.2.val ≤ b.val.length ∧
      s.1.val.length + (a.val.length - s.2.1.val) + (b.val.length - s.2.2.val) < Usize.max ∧
      s.1.val ++ mergeModel (a.val.drop s.2.1.val) (b.val.drop s.2.2.val) =
        out.val ++ mergeModel (a.val.drop i.val) (b.val.drop j.val))
  · intro ⟨ cur, i1, j1 ⟩ ⟨ hi1, hj1, hr1, hinv ⟩
    simp only at hi1 hj1 hr1 hinv
    unfold rank.merge_loop0.body
    try dsimp only
    split
    next hlt =>
      split
      next hlt' =>
        have ha : i1.val < a.val.length := by scalar_tac
        have hb : j1.val < b.val.length := by scalar_tac
        rw [List.drop_eq_getElem_cons ha, List.drop_eq_getElem_cons hb] at hinv
        step as ⟨ y, hy ⟩
        step as ⟨ x, hx ⟩
        apply WP.spec_bind (before_spec y x)
        intro c ⟨ hc, _ ⟩
        subst hx hy
        split
        next htake =>
          step as ⟨ cur1, hcur1 ⟩
          step as ⟨ j2, hj2 ⟩
          have hB := hc.mp htake
          have hlen : cur1.val.length = cur.val.length + 1 := by simp [hcur1]
          refine ⟨ by omega, by omega, by omega, ?_, by omega ⟩
          rw [← hinv, mergeModel, hcur1, hj2]
          rw [List.drop_eq_getElem_cons ha, ite_eq_left hB]
          simp only [List.append_assoc, List.singleton_append]
        next hkeep =>
          step as ⟨ cur1, hcur1 ⟩
          step as ⟨ i2, hi2 ⟩
          have hB := fun h => hkeep (hc.mpr h)
          have hlen : cur1.val.length = cur.val.length + 1 := by simp [hcur1]
          refine ⟨ by omega, by omega, by omega, ?_, by omega ⟩
          rw [← hinv, mergeModel, hcur1, hi2]
          rw [List.drop_eq_getElem_cons hb, ite_eq_right hB]
          simp only [List.append_assoc, List.singleton_append]
      next hge =>
        simp only [WP.spec_ok]
        exact ⟨ Or.inr (by scalar_tac), hi1, hj1, hr1, hinv ⟩
    next hge =>
      simp only [WP.spec_ok]
      exact ⟨ Or.inl (by scalar_tac), hi1, hj1, hr1, hinv ⟩
  · exact ⟨ hi, hj, hroom, rfl ⟩

/-- The loop over the rest of the first run appends it. -/
theorem merge_loop1_spec (a : Slice rank.Key) (out : alloc.vec.Vec rank.Key) (i : Usize)
    (hi : i.val ≤ a.val.length) (hroom : out.val.length + (a.val.length - i.val) < Usize.max) :
    rank.merge_loop1 a out i ⦃ r => r.val = out.val ++ a.val.drop i.val ⦄ := by
  unfold rank.merge_loop1
  apply loop.spec_decr_nat
    (fun s : alloc.vec.Vec rank.Key × Usize => a.val.length - s.2.val)
    (fun s => s.2.val ≤ a.val.length ∧ s.1.val.length + (a.val.length - s.2.val) < Usize.max ∧
      s.1.val ++ a.val.drop s.2.val = out.val ++ a.val.drop i.val)
  · intro ⟨ cur, k ⟩ ⟨ hk, hr, hinv ⟩
    simp only at hk hr hinv
    unfold rank.merge_loop1.body
    try dsimp only
    split
    next hlt =>
      have ha : k.val < a.val.length := by scalar_tac
      step as ⟨ x, hx ⟩
      step as ⟨ cur1, hcur1 ⟩
      step as ⟨ k1, hk1 ⟩
      have hlen : cur1.val.length = cur.val.length + 1 := by simp [hcur1]
      refine ⟨ by omega, by omega, ?_, by omega ⟩
      rw [← hinv, hcur1, hk1, List.drop_eq_getElem_cons ha, hx]
      simp
    next hge =>
      have hend : k.val = a.val.length := by scalar_tac
      rw [hend, List.drop_length] at hinv
      simpa using hinv
  · exact ⟨ hi, hroom, rfl ⟩

/-- The loop over the rest of the second run appends it. -/
theorem merge_loop2_spec (b : Slice rank.Key) (out : alloc.vec.Vec rank.Key) (j : Usize)
    (hj : j.val ≤ b.val.length) (hroom : out.val.length + (b.val.length - j.val) < Usize.max) :
    rank.merge_loop2 b out j ⦃ r => r.val = out.val ++ b.val.drop j.val ⦄ := by
  unfold rank.merge_loop2
  apply loop.spec_decr_nat
    (fun s : alloc.vec.Vec rank.Key × Usize => b.val.length - s.2.val)
    (fun s => s.2.val ≤ b.val.length ∧ s.1.val.length + (b.val.length - s.2.val) < Usize.max ∧
      s.1.val ++ b.val.drop s.2.val = out.val ++ b.val.drop j.val)
  · intro ⟨ cur, k ⟩ ⟨ hk, hr, hinv ⟩
    simp only at hk hr hinv
    unfold rank.merge_loop2.body
    try dsimp only
    split
    next hlt =>
      have hb : k.val < b.val.length := by scalar_tac
      step as ⟨ x, hx ⟩
      step as ⟨ cur1, hcur1 ⟩
      step as ⟨ k1, hk1 ⟩
      have hlen : cur1.val.length = cur.val.length + 1 := by simp [hcur1]
      refine ⟨ by omega, by omega, ?_, by omega ⟩
      rw [← hinv, hcur1, hk1, List.drop_eq_getElem_cons hb, hx]
      simp
    next hge =>
      have hend : k.val = b.val.length := by scalar_tac
      rw [hend, List.drop_length] at hinv
      simpa using hinv
  · exact ⟨ hj, hroom, rfl ⟩

/-- `merge` appends the stable merge of its runs whenever `out` has room for
every push (Aeneas models `Vec::push` as failing at `usize::MAX`); that list
is a permutation of both runs, in `before` order when they are. -/
theorem merge_spec (a b : Slice rank.Key) (out : alloc.vec.Vec rank.Key)
    (hroom : out.val.length < Usize.max / 8 ∧ a.val.length < Usize.max / 8 ∧
      b.val.length < Usize.max / 8) :
    rank.merge a b out ⦃ r =>
      r.val = out.val ++ mergeModel a.val b.val ∧
      (mergeModel a.val b.val).Perm (a.val ++ b.val) ∧
      (Ordered a.val → Ordered b.val → Ordered (mergeModel a.val b.val)) ⦄ := by
  obtain ⟨ h1, h2, h3 ⟩ := hroom
  have hmax := usize_max_ge
  unfold rank.merge
  dsimp only
  refine roomy_pass _ _ _ _ _ _ ⟨ by simpa using h1, by simpa using h2, by simpa using h3 ⟩ ?_
  apply WP.spec_bind (merge_loop0_spec a b out 0#usize 0#usize (by simp) (by simp)
    (by simp only [rank_zero_val, Nat.sub_zero]; omega))
  rintro ⟨ out1, i, j ⟩ ⟨ hend, hi, hj, hr, hinv ⟩
  simp only [rank_zero_val, List.drop_zero] at hend hi hj hr hinv
  apply WP.spec_bind (merge_loop1_spec a out1 i hi (by omega))
  intro out2 h2
  apply WP.spec_mono (merge_loop2_spec b out2 _ (by scalar_tac)
    (by simp only [h2, List.length_append, List.length_drop]; omega))
  intro r h3
  refine ⟨ ?_, mergeModel_perm _ _, mergeModel_ordered _ _ ⟩
  rw [← hinv]
  rcases hend with h | h <;> simp only [h, List.drop_length] at h2 h3 ⊢ <;>
    simp [h2, h3, mergeModel, mergeModel_nil_right]

/-- `merge` fails on no input and keeps what `out` holds: a call whose sizes
the guard refuses (none a real slice has) appends nothing. -/
theorem merge_total (a b : Slice rank.Key) (out : alloc.vec.Vec rank.Key) :
    rank.merge a b out ⦃ r => out.val <+: r.val ⦄ := by
  by_cases hg : out.val.length < Usize.max / 8 ∧ a.val.length < Usize.max / 8 ∧
      b.val.length < Usize.max / 8
  · apply WP.spec_mono (merge_spec a b out hg)
    intro r ⟨ hr, _ ⟩
    rw [hr]
    exact List.prefix_append _ _
  · unfold rank.merge
    dsimp only
    refine roomy_refuse _ _ _ _ _ _ (by simpa using hg) ?_
    simp only [WP.spec_ok]
    exact List.prefix_refl _

/-! ## Ranking in chunks is ranking at once -/

/-- Folding the merge over ordered chunks, however the rows were split
among them, lists the one ordered permutation of all the rows. -/
theorem merge_is_sort (parts : List (List rank.Key)) (whole : List rank.Key)
    (hparts : ∀ p ∈ parts, Ordered p)
    (hwhole : whole.Perm parts.flatten) (hsorted : Ordered whole) :
    parts.foldl mergeModel [] = whole := by
  have step : ∀ (ps : List (List rank.Key)) (acc : List rank.Key), Ordered acc →
      (∀ p ∈ ps, Ordered p) →
      Ordered (ps.foldl mergeModel acc) ∧ (ps.foldl mergeModel acc).Perm (acc ++ ps.flatten) := by
    intro ps
    induction ps with
    | nil => intro acc hacc _; simpa using hacc
    | cons p ps ih =>
      intro acc hacc hps
      have hp := hps p (by simp)
      obtain ⟨ ho, hperm ⟩ := ih (mergeModel acc p) (mergeModel_ordered acc p hacc hp)
        (fun q hq => hps q (by simp [hq]))
      refine ⟨ ho, hperm.trans ?_ ⟩
      simpa [List.append_assoc] using (mergeModel_perm acc p).append_right ps.flatten
  obtain ⟨ ho, hperm ⟩ := step parts [] (by simp [Ordered]) hparts
  simp only [List.nil_append] at hperm
  rw [ordered_iff] at ho hsorted
  exact List.Perm.eq_of_pairwise
    (fun x y _ _ h1 h2 => key_eq_of_not_before (by simpa [le] using h2) (by simpa [le] using h1))
    ho hsorted (hperm.trans hwhole.symm)

end Strop.Kernel.Rank
