import Extracted.StropKernel

/-!
# The innermost range (pending-key cards RFC, 2026-11-29)

Theorems over the Aeneas translation of `strop_kernel::selections::innermost`.

- `innermost_spec`: for every input, `innermost` returns the first of the
  shortest ranges that `Qualifies` (holds the span, and is longer than it
  when asked), and `none` exactly when no range qualifies.
  `innermost_holds`, `innermost_least` and `innermost_none` state the three
  halves in plain terms. The nearest-pair surround (`m` as the pair) picks
  its pair with it.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel

/-! ## The innermost range -/

/-- `r` holds `start..end` and, when `strict`, is longer than it. -/
def Qualifies (start stop : Nat) (strict : Bool) (r : Usize × Usize) : Prop :=
  r.1.val ≤ start ∧ start ≤ stop ∧ stop ≤ r.2.val ∧ (strict = true → r.1.val < start ∨ stop < r.2.val)

/-- `i` is the choice among the first `n` ranges: no qualifying range is
shorter, and none before it is as short. -/
def Chosen (rs : List (Usize × Usize)) (start stop : Nat) (strict : Bool) (n i : Nat) : Prop :=
  ∀ j (hj : j < rs.length), j < n → Qualifies start stop strict rs[j] →
    ∀ (hi : i < rs.length), rs[i].2.val - rs[i].1.val ≤ rs[j].2.val - rs[j].1.val ∧
      (j < i → rs[i].2.val - rs[i].1.val < rs[j].2.val - rs[j].1.val)

/-- What the loop knows after reading the first `k` ranges: no best yet and
nothing qualified, or a best that qualifies, with its length, chosen so far. -/
def InnerInv (rs : List (Usize × Usize)) (start stop : Nat) (strict : Bool) (b bl k : Nat) : Prop :=
  (b = rs.length ∧ ∀ j (hj : j < rs.length), j < k → ¬ Qualifies start stop strict rs[j]) ∨
  (∃ hb : b < rs.length, b < k ∧ Qualifies start stop strict rs[b] ∧
    bl = rs[b].2.val - rs[b].1.val ∧ Chosen rs start stop strict k b)

/-- Range `k` qualifies and is first, or strictly shorter: it becomes the best. -/
theorem innerInv_take {rs : List (Usize × Usize)} {start stop : Nat} {strict : Bool} {b bl k : Nat}
    (hk : k < rs.length) (hinv : InnerInv rs start stop strict b bl k)
    (hq : Qualifies start stop strict rs[k])
    (hfirst : b = rs.length ∨ rs[k].2.val - rs[k].1.val < bl) {b' bl' k' : Nat}
    (hb' : b' = k) (hbl' : bl' = rs[k].2.val - rs[k].1.val) (hk' : k' = k + 1) :
    InnerInv rs start stop strict b' bl' k' := by
  subst b' bl' k'
  refine Or.inr ⟨ hk, by omega, hq, rfl, ?_ ⟩
  intro i hi hik hqi _
  rcases hinv with ⟨ hbn, hnone ⟩ | ⟨ hb, hbk, _, hbl, hch ⟩
  · by_cases hij : i = k
    · subst hij; simp
    · exact absurd hqi (hnone i hi (by omega))
  · by_cases hij : i = k
    · subst hij; simp
    · have hshort := hfirst.resolve_left (by omega)
      have := (hch i hi (by omega) hqi hb).1
      omega

/-- Range `k` does not qualify, or is no shorter than the best: the best stays. -/
theorem innerInv_keep {rs : List (Usize × Usize)} {start stop : Nat} {strict : Bool} {b bl k : Nat}
    (hk : k < rs.length) (hinv : InnerInv rs start stop strict b bl k)
    (hno : ¬ Qualifies start stop strict rs[k] ∨ (b ≠ rs.length ∧ bl ≤ rs[k].2.val - rs[k].1.val))
    {b' bl' k' : Nat} (hb' : b' = b) (hbl' : bl' = bl) (hk' : k' = k + 1) :
    InnerInv rs start stop strict b' bl' k' := by
  subst b' bl' k'
  rcases hinv with ⟨ hbn, hnone ⟩ | ⟨ hb, hbk, hqb, hbl, hch ⟩
  · left
    refine ⟨ hbn, fun i hi hik => ?_ ⟩
    by_cases hij : i = k
    · subst hij
      rcases hno with h | ⟨ h, _ ⟩
      · exact h
      · exact absurd hbn h
    · exact hnone i hi (by omega)
  · right
    refine ⟨ hb, by omega, hqb, hbl, ?_ ⟩
    intro i hi hik hqi hb'
    by_cases hij : i = k
    · subst hij
      rcases hno with h | ⟨ _, hle ⟩
      · exact absurd hqi h
      · omega
    · exact hch i hi (by omega) hqi hb'

/-- `qualifies` decides `Qualifies`. -/
theorem qualifies_spec (r : Usize × Usize) (start stop : Usize) (strict : Bool) :
    selections.qualifies r start stop strict ⦃ b =>
      b = true ↔ Qualifies start.val stop.val strict r ⦄ := by
  obtain ⟨ lo, hi ⟩ := r
  unfold selections.qualifies Qualifies
  cases strict <;> simp <;> split_ifs <;> simp <;> scalar_tac

theorem innermost_loop_spec (ranges : Slice (Usize × Usize)) (start stop : Usize) (strict : Bool)
    (best bestLen k : Usize) (hk : k.val ≤ ranges.val.length)
    (hinv : InnerInv ranges.val start.val stop.val strict best.val bestLen.val k.val) :
    selections.innermost_loop ranges start stop strict best bestLen k ⦃ r =>
      ∃ bl, InnerInv ranges.val start.val stop.val strict r.val bl ranges.val.length ⦄ := by
  unfold selections.innermost_loop
  apply loop.spec_decr_nat (fun (st : Usize × Usize × Usize) => ranges.val.length - st.2.2.val)
    (fun (st : Usize × Usize × Usize) => st.2.2.val ≤ ranges.val.length ∧
      InnerInv ranges.val start.val stop.val strict st.1.val st.2.1.val st.2.2.val)
  · intro ⟨ b, bl, j ⟩ ⟨ hj, hst ⟩
    simp only at hj hst
    unfold selections.innermost_loop.body
    try dsimp only
    split
    next hlt =>
      have hlt' : j.val < ranges.val.length := by scalar_tac
      step as ⟨ r, hcur ⟩
      have hcur' : ranges.val[j.val] = r := hcur.symm
      clear hcur
      step with qualifies_spec as ⟨ q, hq ⟩
      rw [← hcur'] at hq
      split
      next hqt =>
        have hqj := hq.mp hqt
        obtain ⟨ lo, hi ⟩ := r
        have hlh : lo.val ≤ hi.val := by
          obtain ⟨ h1, h2, h3, _ ⟩ := hqj; rw [hcur'] at h1 h3; simp only at h1 h3; omega
        have hlen : ranges.val[j.val].2.val - ranges.val[j.val].1.val = hi.val - lo.val := by
          rw [hcur']
        step as ⟨ len, hlenv ⟩
        split
        next hb =>
          step as ⟨ k1, hk1 ⟩
          have hb' : b.val = ranges.val.length := by scalar_tac
          refine ⟨ by scalar_tac, innerInv_take hlt' hst hqj (Or.inl hb') rfl ?_ ?_, by scalar_tac ⟩
          · rw [hlen]; scalar_tac
          · scalar_tac
        next hb =>
          split
          next hshort =>
            step as ⟨ k1, hk1 ⟩
            have hs : hi.val - lo.val < bl.val := by scalar_tac
            refine ⟨ by scalar_tac, innerInv_take hlt' hst hqj (Or.inr (by rw [hlen]; exact hs)) rfl ?_ ?_,
              by scalar_tac ⟩
            · rw [hlen]; scalar_tac
            · scalar_tac
          next hshort =>
            step as ⟨ k1, hk1 ⟩
            have hb' : b.val ≠ ranges.val.length := by scalar_tac
            have hs : bl.val ≤ hi.val - lo.val := by scalar_tac
            refine ⟨ by scalar_tac, innerInv_keep hlt' hst (Or.inr ⟨ hb', by rw [hlen]; exact hs ⟩) rfl rfl ?_,
              by scalar_tac ⟩
            scalar_tac
      next hqf =>
        have hqj : ¬ Qualifies start.val stop.val strict ranges.val[j.val] := fun h => hqf (hq.mpr h)
        step as ⟨ k1, hk1 ⟩
        refine ⟨ by scalar_tac, innerInv_keep hlt' hst (Or.inl hqj) rfl rfl ?_, by scalar_tac ⟩
        scalar_tac
    next hge =>
      have hend : j.val = ranges.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [← hend]
      exact ⟨ bl.val, hst ⟩
  · exact ⟨ hk, hinv ⟩

/-- `innermost` returns the chosen qualifying range, and `none` exactly when
no range qualifies, for every input. -/
theorem innermost_spec (ranges : Slice (Usize × Usize)) (start stop : Usize) (strict : Bool) :
    selections.innermost ranges start stop strict ⦃ r =>
      match r with
      | none => ∀ j (hj : j < ranges.val.length), ¬ Qualifies start.val stop.val strict ranges.val[j]
      | some i => ∃ hi : i.val < ranges.val.length,
          Qualifies start.val stop.val strict ranges.val[i.val] ∧
          Chosen ranges.val start.val stop.val strict ranges.val.length i.val ⦄ := by
  unfold selections.innermost
  step with innermost_loop_spec ranges start stop strict (Slice.len ranges) 0#usize 0#usize
    (by simp) (Or.inl ⟨ by simp, fun j _ hj => by simp at hj ⟩) as ⟨ b, bl, hb ⟩
  split
  next hlt =>
    simp only [WP.spec_ok]
    rcases hb with ⟨ hbn, _ ⟩ | ⟨ hb, _, hqb, _, hch ⟩
    · exfalso; scalar_tac
    · exact ⟨ hb, hqb, hch ⟩
  next hge =>
    simp only [WP.spec_ok]
    rcases hb with ⟨ _, hnone ⟩ | ⟨ hb, _ ⟩
    · exact fun j hj => hnone j hj hj
    · exfalso; scalar_tac

/-- The plain meaning of `Qualifies`: the range holds the span and, when
`strict`, is longer than it. -/
theorem qualifies_iff (start stop : Nat) (strict : Bool) (r : Usize × Usize) :
    Qualifies start stop strict r ↔ r.1.val ≤ start ∧ start ≤ stop ∧ stop ≤ r.2.val ∧
      (strict = true → stop - start < r.2.val - r.1.val) := by
  unfold Qualifies
  constructor
  · rintro ⟨ h1, h2, h3, h4 ⟩
    exact ⟨ h1, h2, h3, fun hs => by have := h4 hs; omega ⟩
  · rintro ⟨ h1, h2, h3, h4 ⟩
    exact ⟨ h1, h2, h3, fun hs => by have := h4 hs; omega ⟩

/-- A returned range holds the span and, when `strict`, is longer than it. -/
theorem innermost_holds (ranges : Slice (Usize × Usize)) (start stop : Usize) (strict : Bool) :
    selections.innermost ranges start stop strict ⦃ r => ∀ i, r = some i →
      ∃ hi : i.val < ranges.val.length,
        ranges.val[i.val].1.val ≤ start.val ∧ start.val ≤ stop.val ∧ stop.val ≤ ranges.val[i.val].2.val ∧
        (strict = true → stop.val - start.val < ranges.val[i.val].2.val - ranges.val[i.val].1.val) ⦄ := by
  apply WP.spec_mono (innermost_spec ranges start stop strict)
  intro r hr i hi
  subst hi
  obtain ⟨ hlt, hq, _ ⟩ := hr
  exact ⟨ hlt, (qualifies_iff _ _ _ _).mp hq ⟩

/-- No range that holds the span (and is longer, when `strict`) is shorter
than the returned one, and none before it is as short. -/
theorem innermost_least (ranges : Slice (Usize × Usize)) (start stop : Usize) (strict : Bool) :
    selections.innermost ranges start stop strict ⦃ r => ∀ i, r = some i →
      ∀ (hi : i.val < ranges.val.length) j (hj : j < ranges.val.length),
        ranges.val[j].1.val ≤ start.val → start.val ≤ stop.val → stop.val ≤ ranges.val[j].2.val →
        (strict = true → stop.val - start.val < ranges.val[j].2.val - ranges.val[j].1.val) →
        ranges.val[i.val].2.val - ranges.val[i.val].1.val ≤ ranges.val[j].2.val - ranges.val[j].1.val ∧
        (j < i.val → ranges.val[i.val].2.val - ranges.val[i.val].1.val <
          ranges.val[j].2.val - ranges.val[j].1.val) ⦄ := by
  apply WP.spec_mono (innermost_spec ranges start stop strict)
  intro r hr i hi
  subst hi
  obtain ⟨ hlt, _, hch ⟩ := hr
  intro hi j hj h1 h2 h3 h4
  exact hch j hj hj ((qualifies_iff _ _ _ _).mpr ⟨ h1, h2, h3, h4 ⟩) hi

/-- `none` exactly when no range holds the span (and is longer, when
`strict`). -/
theorem innermost_none (ranges : Slice (Usize × Usize)) (start stop : Usize) (strict : Bool) :
    selections.innermost ranges start stop strict ⦃ r => r = none ↔
      ∀ j (hj : j < ranges.val.length), ¬ (ranges.val[j].1.val ≤ start.val ∧ start.val ≤ stop.val ∧
        stop.val ≤ ranges.val[j].2.val ∧
        (strict = true → stop.val - start.val < ranges.val[j].2.val - ranges.val[j].1.val)) ⦄ := by
  apply WP.spec_mono (innermost_spec ranges start stop strict)
  intro r hr
  cases r with
  | none =>
    simp only [true_iff]
    intro j hj hq
    exact hr j hj ((qualifies_iff _ _ _ _).mpr hq)
  | some i =>
    simp only [reduceCtorEq, false_iff, not_forall, not_not]
    obtain ⟨ hlt, hq, _ ⟩ := hr
    exact ⟨ i.val, hlt, (qualifies_iff _ _ _ _).mp hq ⟩

end Strop.Kernel
