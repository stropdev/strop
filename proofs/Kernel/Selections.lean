import Extracted.StropKernel
import Kernel.EditMap
import Kernel.Layout

/-!
# Selection sets (many-selections and pending-key cards RFCs, 2026-11-29)

Theorems over the Aeneas translation of `strop_kernel::selections`.

- `merge_spec`: for every input, `merge` writes `mergeRev` reversed (each
  range joins the newest merged one when it starts inside it or at its
  start, and the newest then reaches as far as either) and returns the index
  `heldAt` of the range holding the primary. Over sorted ranges with room
  for all of them: `merge_sorted` (the merged ranges are apart and in order),
  `merge_covers` (nothing lost, nothing invented), `merge_apart` (an input
  that starts after every input before it starts and no earlier than each
  ends starts a merged range of its own: touching ranges stay apart),
  `merge_primary` (the index names the range holding the primary),
  `merge_fixed` (merging again changes nothing) and `merge_batch` (the merged
  ranges are a batch `validate_batch` accepts).
- `offsets_total`: for every input, `offsets` writes `satOffset`, the
  saturating one-pass start. On an accepted batch of one buffer nothing
  saturates (`satOffset_eq`): `offsets_spec` (each edit's start moves by what
  the edits before it added minus what they removed) and `offsets_agrees`
  (that is exactly where `map_through_edits` takes the start through the
  edits before it, journaled back to front: the per-cursor fold the
  mirrored insert ran).
- `innermost_spec`: for every input, `innermost` returns the first of the
  shortest ranges that `Qualifies` (holds the span, and is longer than it
  when asked), and `none` exactly when no range qualifies.
  `innermost_holds`, `innermost_least` and `innermost_none` state the three
  halves in plain terms.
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

/-! ## Cursors after a batch -/

/-- What the edits of `es` added, saturating like the shipped code. -/
def satAdded (es : List (Usize × Usize × Usize)) : Nat :=
  es.foldl (fun a e => min (a + e.2.2.val) Usize.max) 0

/-- What the edits of `es` removed, saturating like the shipped code. -/
def satRemoved (es : List (Usize × Usize × Usize)) : Nat :=
  es.foldl (fun a e => min (a + (e.2.1.val - e.1.val)) Usize.max) 0

/-- The start the loop writes for edit `i`. -/
def satOffset (es : List (Usize × Usize × Usize)) (i : Nat) (h : i < es.length) : Nat :=
  min (es[i].1.val + satAdded (es.take i)) Usize.max - satRemoved (es.take i)

theorem offsets_loop_spec (edits : Slice (Usize × Usize × Usize)) (out : Slice Usize)
    (added removed k : Usize) (hk : k.val ≤ edits.val.length) (hko : k.val ≤ out.val.length)
    (ha : added.val = satAdded (edits.val.take k.val))
    (hr : removed.val = satRemoved (edits.val.take k.val))
    (hout : ∀ i (hi : i < edits.val.length) (ho : i < out.val.length), i < k.val →
      out.val[i].val = satOffset edits.val i hi) :
    selections.offsets_loop edits out added removed k ⦃ o =>
      o.val.length = out.val.length ∧
      ∀ i (hi : i < edits.val.length) (ho : i < o.val.length), i < out.val.length →
        o.val[i].val = satOffset edits.val i hi ⦄ := by
  unfold selections.offsets_loop
  apply loop.spec_decr_nat
    (fun (st : Slice Usize × Usize × Usize × Usize) => edits.val.length - st.2.2.2.val)
    (fun (st : Slice Usize × Usize × Usize × Usize) =>
      st.1.val.length = out.val.length ∧ st.2.2.2.val ≤ edits.val.length ∧
      st.2.2.2.val ≤ out.val.length ∧
      st.2.1.val = satAdded (edits.val.take st.2.2.2.val) ∧
      st.2.2.1.val = satRemoved (edits.val.take st.2.2.2.val) ∧
      ∀ i (hi : i < edits.val.length) (ho : i < st.1.val.length), i < st.2.2.2.val →
        st.1.val[i].val = satOffset edits.val i hi)
  · intro ⟨ cur, a, r, j ⟩ ⟨ hl, hj, hjo, ha', hr', hcur ⟩
    simp only at hl hj hjo ha' hr' hcur
    unfold selections.offsets_loop.body
    try dsimp only
    split
    next hlt =>
      have hlt' : j.val < edits.val.length := by scalar_tac
      split
      next hlt2 =>
        have hlt2' : j.val < out.val.length := by scalar_tac
        step as ⟨ s, e, n, he ⟩
        have he' : edits.val[j.val] = (s, e, n) := he.symm
        clear he
        have htake : edits.val.take (j.val + 1) = edits.val.take j.val ++ [(s, e, n)] := by
          rw [List.take_succ_eq_append_getElem hlt', he']
        simp only [lift]
        step as ⟨ nv, hnv ⟩
        step as ⟨ j1, hj1 ⟩
        have hnvl : nv.val.length = out.val.length := by simp [hnv, hl]
        refine ⟨ hnvl, by scalar_tac, by scalar_tac, ?_, ?_, ?_, by scalar_tac ⟩
        · rw [hj1, htake, satAdded, List.foldl_append]
          simp only [List.foldl_cons, List.foldl_nil]
          rw [saturating_add_val, ← satAdded, ← ha']
        · rw [hj1, htake, satRemoved, List.foldl_append]
          simp only [List.foldl_cons, List.foldl_nil]
          rw [saturating_add_val, saturating_sub_val, ← satRemoved, ← hr']
        · intro i hi ho hij
          simp only [hnv, Slice.set_val_eq, List.getElem_set]
          split
          next heq =>
            subst heq
            rw [saturating_sub_val, saturating_add_val, ha', hr']
            unfold satOffset
            rw [he']
          next hne =>
            exact hcur i hi (by simp [hl]; scalar_tac) (by scalar_tac)
      next hge2 =>
        simp only [WP.spec_ok]
        refine ⟨ hl, fun i hi ho _ => hcur i hi ho (by scalar_tac) ⟩
    next hge =>
      simp only [WP.spec_ok]
      refine ⟨ hl, fun i hi ho _ => hcur i hi ho (by scalar_tac) ⟩
  · exact ⟨ rfl, hk, hko, ha, hr, hout ⟩

/-- `offsets` keeps `out`'s length and writes `satOffset` for every edit it
has room for, for every input. -/
theorem offsets_total (edits : Slice (Usize × Usize × Usize)) (out : Slice Usize) :
    selections.offsets edits out ⦃ o =>
      o.val.length = out.val.length ∧
      ∀ i (hi : i < edits.val.length) (ho : i < o.val.length), o.val[i].val = satOffset edits.val i hi ⦄ := by
  unfold selections.offsets
  apply WP.spec_mono (offsets_loop_spec edits out 0#usize 0#usize 0#usize (by simp) (by simp)
    (by simp [satAdded]) (by simp [satRemoved]) (fun i _ _ hi => by simp at hi))
  intro o ⟨ hl, ho ⟩
  exact ⟨ hl, fun i hi hio => ho i hi hio (by omega) ⟩

/-- A saturating running sum that never reaches the bound is the plain sum. -/
theorem foldl_min_sum {α : Type} (f : α → Nat) (M : Nat) :
    ∀ (l : List α) (a : Nat), a + (l.map f).sum ≤ M →
      l.foldl (fun acc e => min (acc + f e) M) a = a + (l.map f).sum
  | [], a, _ => by simp
  | e :: rest, a, h => by
    simp only [List.map_cons, List.sum_cons, List.foldl_cons] at h ⊢
    rw [Nat.min_eq_left (by omega), foldl_min_sum f M rest (a + f e) (by omega)]
    omega

/-- An edit of a batch with its replacement's end: `(start, end, start + new_len)`. -/
def newEnd (e : Usize × Usize × Usize) : Extent := (e.1.val, e.2.1.val, e.1.val + e.2.2.val)

theorem chain3_append_left : ∀ (a b : List Extent), Chain3 (a ++ b) → Chain3 a
  | [], _, _ => by simp [Chain3]
  | [e], _, h => by
    obtain ⟨ h1, h2, _, _ ⟩ := h
    exact ⟨ h1, h2, by simp, by simp [Chain3] ⟩
  | e :: f :: rest, b, h => by
    obtain ⟨ h1, h2, h3, h4 ⟩ := h
    exact ⟨ h1, h2, by simpa using h3, chain3_append_left (f :: rest) b h4 ⟩

/-- In a chain, every edit before `x` ends by `x`'s start. -/
theorem chain3_before : ∀ (a : List Extent) (x : Extent) (b : List Extent),
    Chain3 (a ++ x :: b) → ∀ y ∈ a, y.2.1 ≤ x.1
  | [], _, _, _ => by simp
  | e :: rest, x, b, h => by
    intro y hy
    have hlater := chain3_later h
    rcases List.mem_cons.mp hy with rfl | hy
    · exact hlater x (by simp)
    · exact chain3_before rest x b h.2.2.2 y hy

/-- What a chain removes fits between its lowest start and a point at or
after its last end. -/
theorem chain3_removed_le : ∀ (l : List Extent) (lo p : Nat), Chain3 l →
    (∀ x ∈ l, lo ≤ x.1) → (∀ x ∈ l, x.2.1 ≤ p) → (l.map (fun x => x.2.1 - x.1)).sum ≤ p - lo
  | [], _, _, _, _, _ => by simp
  | e :: rest, lo, p, h, hlo, hp => by
    have hlater := chain3_later h
    have ih := chain3_removed_le rest e.2.1 p h.2.2.2 hlater (fun x hx => hp x (by simp [hx]))
    have he := hp e (by simp)
    have hle := hlo e (by simp)
    have := h.1
    simp only [List.map_cons, List.sum_cons]
    omega

/-- An anchor at or after the end of every edit of a chain moves by the sum
of their deltas. -/
theorem directMap_after : ∀ (l : List Extent) (p : Nat), Chain3 l → (∀ x ∈ l, x.2.1 ≤ p) →
    directMap p l = (p : Int) + (l.map (fun x => (x.2.2 : Int) - x.2.1)).sum
  | [], p, _, _ => by simp [directMap]
  | (s, oe, ne) :: rest, p, h, hp => by
    have he := hp (s, oe, ne) (by simp)
    have hso := h.1
    simp only at he hso
    simp only [directMap, List.map_cons, List.sum_cons, show ¬ p < s by omega, show ¬ p < oe by omega,
      ↓reduceIte]
    rw [directMap_after rest p h.2.2.2 (fun x hx => hp x (by simp [hx]))]
    omega

theorem map_newEnd_take (l : List (Usize × Usize × Usize)) (i : Nat) :
    (l.map newEnd).take i = (l.take i).map newEnd := by
  rw [List.map_take]

/-- On an accepted batch nothing saturates: the start the loop writes is the
old start plus what the edits before added, minus what they removed. -/
theorem satOffset_eq (edits : Slice (Usize × Usize × Usize))
    (hchain : Chain3 (edits.val.map newEnd))
    (hfit : ∀ i (hi : i < edits.val.length),
      edits.val[i].1.val + (edits.val.map (fun e => e.1.val + e.2.2.val)).sum ≤ Usize.max)
    (i : Nat) (hi : i < edits.val.length) :
    (satOffset edits.val i hi : Int) =
      (edits.val[i].1.val + ((edits.val.take i).map (fun e => e.2.2.val)).sum : Nat) -
        (((edits.val.take i).map (fun e => e.2.1.val - e.1.val)).sum : Nat) := by
  unfold satOffset satAdded satRemoved
  -- the take is a prefix of the batch, so its sums are bounded by the whole one
  have hsplit : edits.val = edits.val.take i ++ edits.val[i] :: edits.val.drop (i + 1) := by
    simp
  have hsumle : ((edits.val.take i).map (fun e => e.2.2.val)).sum ≤
      (edits.val.map (fun e => e.1.val + e.2.2.val)).sum := by
    conv => rhs; rw [hsplit]
    simp only [List.map_append, List.map_cons, List.sum_append, List.sum_cons]
    have : ((edits.val.take i).map (fun e => e.2.2.val)).sum ≤
        ((edits.val.take i).map (fun e => e.1.val + e.2.2.val)).sum :=
      List.sum_le_sum (fun x _ => by omega)
    omega
  have hfi := hfit i hi
  rw [foldl_min_sum _ _ _ 0 (by omega), foldl_min_sum _ _ _ 0 ?rem]
  case rem =>
    have hc : Chain3 ((edits.val.take i).map newEnd) := by
      rw [← map_newEnd_take]
      apply chain3_append_left _ ((edits.val.map newEnd).drop i)
      rw [List.take_append_drop]; exact hchain
    have hrem := chain3_removed_le _ 0 edits.val[i].1.val hc (fun _ _ => by omega) ?bef
    case bef =>
      apply chain3_before _ (newEnd edits.val[i]) ((edits.val.drop (i + 1)).map newEnd)
      rw [← List.map_cons, ← List.map_append, ← hsplit]; exact hchain
    simp only [List.map_map] at hrem
    have : ((edits.val.take i).map (fun e => e.2.1.val - e.1.val)).sum ≤ edits.val[i].1.val := by
      simpa [Function.comp_def, newEnd] using hrem
    omega
  have hc : Chain3 ((edits.val.take i).map newEnd) := by
    rw [← map_newEnd_take]
    apply chain3_append_left _ ((edits.val.map newEnd).drop i)
    rw [List.take_append_drop]; exact hchain
  have hrem := chain3_removed_le _ 0 edits.val[i].1.val hc (fun _ _ => by omega) ?bef
  case bef =>
    apply chain3_before _ (newEnd edits.val[i]) ((edits.val.drop (i + 1)).map newEnd)
    rw [← List.map_cons, ← List.map_append, ← hsplit]; exact hchain
  have : ((edits.val.take i).map (fun e => e.2.1.val - e.1.val)).sum ≤ edits.val[i].1.val := by
    simpa [Function.comp_def, newEnd] using hrem
  rw [Nat.min_eq_left (by omega)]
  omega

/-- `offsets` places every edit of an accepted batch where the whole batch
puts its start: its old start plus what the edits before it added, minus what
they removed. `hchain` is the batch geometry `validate_batch` accepts (each
edit starts by its end and ends by the next one's start); `hfit` says no
offset reaches the platform bound, as offsets into one buffer never do. -/
theorem offsets_spec (edits : Slice (Usize × Usize × Usize)) (out : Slice Usize)
    (hchain : Chain3 (edits.val.map newEnd))
    (hfit : ∀ i (hi : i < edits.val.length),
      edits.val[i].1.val + (edits.val.map (fun e => e.1.val + e.2.2.val)).sum ≤ Usize.max) :
    selections.offsets edits out ⦃ o =>
      o.val.length = out.val.length ∧
      ∀ i (hi : i < edits.val.length) (ho : i < o.val.length),
        (o.val[i].val : Int) = (edits.val[i].1.val + ((edits.val.take i).map (fun e => e.2.2.val)).sum : Nat) -
          (((edits.val.take i).map (fun e => e.2.1.val - e.1.val)).sum : Nat) ⦄ := by
  apply WP.spec_mono (offsets_total edits out)
  intro o ⟨ hl, ho ⟩
  refine ⟨ hl, fun i hi hio => ?_ ⟩
  rw [ho i hi hio]
  exact satOffset_eq edits hchain hfit i hi

/-- The deltas of edits that start by their ends, summed: what they added
minus what they removed. -/
theorem sum_deltas : ∀ (l : List (Usize × Usize × Usize)), (∀ x ∈ l, x.1.val ≤ x.2.1.val) →
    ((l.map newEnd).map (fun x => (x.2.2 : Int) - x.2.1)).sum =
      (((l.map (fun e => e.2.2.val)).sum : Nat) : Int) - (((l.map (fun e => e.2.1.val - e.1.val)).sum : Nat) : Int)
  | [], _ => by simp
  | e :: rest, h => by
    have he := h e (by simp)
    have ih := sum_deltas rest (fun x hx => h x (by simp [hx]))
    simp only [List.map_cons, List.sum_cons, newEnd] at ih ⊢
    rw [ih]
    omega

/-- Every edit of a chain starts by its end. -/
theorem chain3_wf : ∀ (l : List Extent), Chain3 l → ∀ x ∈ l, x.1 ≤ x.2.1
  | [], _ => by simp
  | e :: rest, h => by
    intro x hx
    rcases List.mem_cons.mp hx with rfl | hx
    · exact h.1
    · exact chain3_wf rest h.2.2.2 x hx

/-- The one pass equals the fold it replaces: `offsets` puts each edit's
start exactly where `map_through_edits` takes it through the edits before it,
journaled back to front (`journal` reversed is those edits with their new
ends), which is the fold the mirrored insert ran per cursor. -/
theorem offsets_agrees (edits : Slice (Usize × Usize × Usize)) (out : Slice Usize)
    (hchain : Chain3 (edits.val.map newEnd))
    (hfit : ∀ i (hi : i < edits.val.length),
      edits.val[i].1.val + (edits.val.map (fun e => e.1.val + e.2.2.val)).sum ≤ Usize.max) :
    selections.offsets edits out ⦃ o =>
      ∀ i (hi : i < edits.val.length) (ho : i < o.val.length) (journal : Slice (Usize × Usize × Usize)),
        journal.val.reverse.map extent = (edits.val.take i).map newEnd →
        editmap.map_through_edits edits.val[i].1 journal ⦃ r => r.val = o.val[i].val ⦄ ⦄ := by
  apply WP.spec_mono (offsets_total edits out)
  intro o ⟨ _, ho' ⟩ i hi hio journal hj
  have ho := satOffset_eq edits hchain hfit i hi
  rw [← ho' i hi hio] at ho
  have hsplit : edits.val = edits.val.take i ++ edits.val[i] :: edits.val.drop (i + 1) := by
    simp
  have hc : Chain3 ((edits.val.take i).map newEnd) := by
    rw [← map_newEnd_take]
    apply chain3_append_left _ ((edits.val.map newEnd).drop i)
    rw [List.take_append_drop]; exact hchain
  have hbefore : ∀ x ∈ (edits.val.take i).map newEnd, x.2.1 ≤ edits.val[i].1.val := by
    apply chain3_before _ (newEnd edits.val[i]) ((edits.val.drop (i + 1)).map newEnd)
    rw [← List.map_cons, ← List.map_append, ← hsplit]; exact hchain
  have hwf : ∀ x ∈ edits.val.take i, x.1.val ≤ x.2.1.val := by
    intro x hx
    exact chain3_wf _ hc (newEnd x) (List.mem_map_of_mem hx)
  -- the journal's new ends sum to the batch's, so no offset saturates
  have hbound : edits.val[i].1.val + (journal.val.map (fun e => e.2.2.val)).sum ≤ Usize.max := by
    have hsum : (journal.val.map (fun e => e.2.2.val)).sum =
        ((edits.val.take i).map (fun e => e.1.val + e.2.2.val)).sum := by
      have := congrArg (fun l : List Extent => (l.map (fun x => x.2.2)).sum) hj
      simp only [List.map_reverse, List.sum_reverse, List.map_map] at this
      simpa [Function.comp_def, extent, newEnd] using this
    have hle : ((edits.val.take i).map (fun e => e.1.val + e.2.2.val)).sum ≤
        (edits.val.map (fun e => e.1.val + e.2.2.val)).sum := by
      conv => rhs; rw [hsplit]
      simp only [List.map_append, List.map_cons, List.sum_append, List.sum_cons]
      omega
    have := hfit i hi
    omega
  apply WP.spec_mono (map_through_edits_composition edits.val[i].1 journal (by rw [hj]; exact hc) hbound)
  intro r hr
  rw [hj, directMap_after _ _ hc hbefore, sum_deltas _ hwf] at hr
  omega

/-! ## Merging a selection set -/

/-- `r` joins the range before it when it starts inside it or at its start. -/
def Joins (last r : Usize × Usize) : Prop := r.1.val < last.2.val ∨ r.1.val = last.1.val

instance (last r : Usize × Usize) : Decidable (Joins last r) := by unfold Joins; infer_instance

/-- The range before `r` once `r` joins it: it reaches as far as either. -/
def grow (last r : Usize × Usize) : Usize × Usize :=
  if last.2.val < r.2.val then (last.1, r.2) else last

/-- One range into the merge so far, which is kept newest first. -/
def mergeStep : List (Usize × Usize) → Usize × Usize → List (Usize × Usize)
  | [], r => [r]
  | last :: rest, r => if Joins last r then grow last r :: rest else r :: last :: rest

/-- The merge of `l`, newest range first: `merge` writes its reverse. -/
def mergeRev (l : List (Usize × Usize)) : List (Usize × Usize) := l.foldl mergeStep []

/-- Which merged range holds input `p`: the newest one once the inputs up to
`p` are in. -/
def heldAt (l : List (Usize × Usize)) (p : Nat) : Nat := (mergeRev (l.take (p + 1))).length - 1

theorem mergeRev_succ (l : List (Usize × Usize)) (k : Nat) (hk : k < l.length) :
    mergeRev (l.take (k + 1)) = mergeStep (mergeRev (l.take k)) l[k] := by
  rw [List.take_succ_eq_append_getElem hk, mergeRev, List.foldl_append]
  rfl

theorem mergeStep_ne_nil (m : List (Usize × Usize)) (r : Usize × Usize) : mergeStep m r ≠ [] := by
  cases m with
  | nil => simp [mergeStep]
  | cons last rest => simp only [mergeStep]; split_ifs <;> simp

/-- The prefix the loop has written, read as the newest-first merge. -/
theorem take_eq_reverse_cons {l : List (Usize × Usize)} {c : Nat} {last : Usize × Usize}
    {rest : List (Usize × Usize)} (hc : c ≤ l.length) (h : l.take c = (last :: rest).reverse) :
    ∃ hc1 : c - 1 < l.length, 0 < c ∧ l[c - 1] = last ∧ l.take (c - 1) = rest.reverse := by
  have hlen : c = rest.length + 1 := by
    have := congrArg List.length h
    simp only [List.length_take, List.length_reverse, List.length_cons] at this
    omega
  refine ⟨ by omega, by omega, ?_, ?_ ⟩
  · have : (l.take c)[c - 1]'(by simp; omega) = l[c - 1] := by simp
    rw [← this]
    simp only [h, List.reverse_cons]
    rw [List.getElem_append_right (by simp; omega)]
    simp [show c - 1 - rest.length = 0 by omega]
  · have : l.take (c - 1) = (l.take c).take (c - 1) := by rw [List.take_take]; congr 1; omega
    rw [this, h, List.reverse_cons, List.take_append_of_le_length (by simp; omega)]
    rw [List.take_of_length_le (by simp; omega)]

theorem take_set_end {α : Type} {l : List α} {c : Nat} {v : α} (hc : c < l.length) :
    (l.set c v).take (c + 1) = l.take c ++ [v] := by
  rw [List.take_succ_eq_append_getElem (by simp; omega), List.getElem_set_self,
    List.take_set_of_le (by omega)]

theorem take_set_last {α : Type} {l : List α} {c : Nat} {v : α} (h0 : 0 < c) (hc : c ≤ l.length) :
    (l.set (c - 1) v).take c = l.take (c - 1) ++ [v] := by
  obtain ⟨ d, rfl ⟩ : ∃ d, c = d + 1 := ⟨ c - 1, by omega ⟩
  simpa using take_set_end (l := l) (v := v) (by omega : d < l.length)

theorem merge_loop_spec (sorted : Slice (Usize × Usize)) (primary : Usize)
    (out : Slice (Usize × Usize)) (count held k : Usize)
    (hk : k.val ≤ sorted.val.length) (hko : k.val ≤ out.val.length) (hck : count.val ≤ k.val)
    (hm : out.val.take count.val = (mergeRev (sorted.val.take k.val)).reverse)
    (hh : primary.val < k.val → held.val = heldAt sorted.val primary.val) :
    selections.merge_loop sorted primary out count held k ⦃ r =>
      r.1.val.length = out.val.length ∧
      r.2.1.val = (mergeRev (sorted.val.take (min sorted.val.length out.val.length))).length ∧
      r.1.val.take r.2.1.val = (mergeRev (sorted.val.take (min sorted.val.length out.val.length))).reverse ∧
      (primary.val < min sorted.val.length out.val.length →
        r.2.2.val = heldAt sorted.val primary.val) ⦄ := by
  unfold selections.merge_loop
  apply loop.spec_decr_nat
    (fun (st : Slice (Usize × Usize) × Usize × Usize × Usize) => sorted.val.length - st.2.2.2.val)
    (fun (st : Slice (Usize × Usize) × Usize × Usize × Usize) =>
      st.1.val.length = out.val.length ∧ st.2.2.2.val ≤ sorted.val.length ∧
      st.2.2.2.val ≤ out.val.length ∧ st.2.1.val ≤ st.2.2.2.val ∧
      st.1.val.take st.2.1.val = (mergeRev (sorted.val.take st.2.2.2.val)).reverse ∧
      (primary.val < st.2.2.2.val →
        st.2.2.1.val = heldAt sorted.val primary.val))
  · intro ⟨ cur, c, h, j ⟩ ⟨ hl, hj, hjo, hcj, hcur, hhj ⟩
    simp only at hl hj hjo hcj hcur hhj
    have hclen : c.val = (mergeRev (sorted.val.take j.val)).length := by
      have := congrArg List.length hcur
      simp only [List.length_take, List.length_reverse] at this
      omega
    unfold selections.merge_loop.body
    try dsimp only
    split
    next hlt =>
      have hlt' : j.val < sorted.val.length := by scalar_tac
      split
      next hlt2 =>
        have hlt2' : j.val < out.val.length := by scalar_tac
        step as ⟨ r, hr ⟩
        have hr' : sorted.val[j.val] = r := hr.symm
        clear hr
        have hsucc := mergeRev_succ sorted.val j.val hlt'
        rw [hr'] at hsucc
        split
        next hpos =>
          obtain ⟨ last, rest, hM ⟩ : ∃ last rest, mergeRev (sorted.val.take j.val) = last :: rest := by
            cases hMr : mergeRev (sorted.val.take j.val) with
            | nil => rw [hMr] at hclen; simp at hclen; scalar_tac
            | cons last rest => exact ⟨ last, rest, rfl ⟩
          rw [hM] at hcur hsucc
          obtain ⟨ hc1, _, hlast, hrest ⟩ := take_eq_reverse_cons (by scalar_tac) hcur
          step as ⟨ i2, hi2 ⟩
          step as ⟨ lst, hlst ⟩
          have hlst' : lst = last := by
            rw [hlst, ← hlast]; congr 1
          subst hlst'
          clear hlst
          obtain ⟨ l1, l2 ⟩ := lst
          obtain ⟨ r1, r2 ⟩ := r
          simp only [Joins, grow, mergeStep] at hsucc
          have hcr : c.val = rest.length + 1 := by rw [hclen, hM]; simp
          have hgrow : (if l2.val < r2.val then (l1, r2) else (l1, l2)) =
              grow (l1, l2) (r1, r2) := rfl
          by_cases hJ : r1.val < l2.val ∨ r1.val = l1.val
          · simp only [hJ, ↓reduceIte] at hsucc
            step*
            have hx : (if r1 < l2 then ok true else if r1 = l1 then ok true else (ok false : Result Bool))
                = ok true := by
              split_ifs <;> first | rfl | (exfalso; scalar_tac)
            rw [hx]
            simp only [bind_ok, ↓reduceIte]
            step as ⟨ i3, hi3 ⟩
            step as ⟨ a1, a2, ha ⟩
            have ha' : (a1, a2) = (l1, l2) := by rw [ha, ← hlast]; congr 1
            simp only [Prod.mk.injEq] at ha'
            obtain ⟨ rfl, rfl ⟩ := ha'
            clear ha
            have hlenj1 : (mergeRev (sorted.val.take (j.val + 1))).length = c.val := by
              rw [hsucc]; simp only [List.length_cons]; omega
            have hheld : ∀ h1 : Usize, (j = primary → h1.val = i3.val) → (j ≠ primary → h1 = h) →
                primary.val < j.val + 1 →
                h1.val = heldAt sorted.val primary.val := by
              intro h1 he hne hp
              by_cases hjp : j = primary
              · subst hjp; rw [he rfl]; unfold heldAt; rw [hlenj1]; omega
              · rw [hne hjp]
                exact hhj (by have : j.val ≠ primary.val := fun e => hjp (UScalar.eq_of_val_eq e); omega)
            split
            next hgt =>
              step as ⟨ s1, hs1 ⟩
              have htake : s1.val.take c.val = (mergeRev (sorted.val.take (j.val + 1))).reverse := by
                rw [hs1, Slice.set_val_eq, hi3, take_set_last (by omega) (by scalar_tac), hrest, hsucc]
                simp [show a2.val < r2.val by scalar_tac]
              have hlen1 : s1.val.length = out.val.length := by rw [hs1]; simp [hl]
              split
              next hjp =>
                simp only [bind_ok]
                step as ⟨ k1, hk1 ⟩
                exact ⟨ hlen1, by omega, by omega, by omega, by rw [hk1]; exact htake,
                  fun hp => hheld i3 (fun _ => rfl) (fun h => absurd hjp h) (by rw [hk1] at hp; exact hp),
                  by omega ⟩
              next hjp =>
                simp only [bind_ok]
                step as ⟨ k1, hk1 ⟩
                exact ⟨ hlen1, by omega, by omega, by omega, by rw [hk1]; exact htake,
                  fun hp => hheld h (fun e => absurd e hjp) (fun _ => rfl) (by rw [hk1] at hp; exact hp),
                  by omega ⟩
            next hle =>
              have htake : cur.val.take c.val = (mergeRev (sorted.val.take (j.val + 1))).reverse := by
                rw [hcur, hsucc]
                simp [show ¬ a2.val < r2.val by scalar_tac]
              split
              next hjp =>
                simp only [bind_ok]
                step as ⟨ k1, hk1 ⟩
                exact ⟨ hl, by omega, by omega, by omega, by rw [hk1]; exact htake,
                  fun hp => hheld i3 (fun _ => rfl) (fun h => absurd hjp h) (by rw [hk1] at hp; exact hp),
                  by omega ⟩
              next hjp =>
                simp only [bind_ok]
                step as ⟨ k1, hk1 ⟩
                exact ⟨ hl, by omega, by omega, by omega, by rw [hk1]; exact htake,
                  fun hp => hheld h (fun e => absurd e hjp) (fun _ => rfl) (by rw [hk1] at hp; exact hp),
                  by omega ⟩
          · simp only [hJ, ↓reduceIte] at hsucc
            step*
            have hx : (if r1 < l2 then ok true else if r1 = l1 then ok true else (ok false : Result Bool))
                = ok false := by
              split_ifs <;> first | rfl | (exfalso; scalar_tac)
            rw [hx]
            simp only [bind_ok, Bool.false_eq_true, ↓reduceIte]
            step as ⟨ s1, hs1 ⟩
            step as ⟨ c1, hc1 ⟩
            have htake : s1.val.take c1.val = (mergeRev (sorted.val.take (j.val + 1))).reverse := by
              rw [hs1, Slice.set_val_eq, hc1, take_set_end (by scalar_tac), hcur, hsucc]
              simp
            have hlen1 : s1.val.length = out.val.length := by rw [hs1]; simp [hl]
            have hlenj1 : (mergeRev (sorted.val.take (j.val + 1))).length = c.val + 1 := by
              rw [hsucc]; simp only [List.length_cons]; omega
            split
            next hjp =>
              step as ⟨ h1, hh1 ⟩
              step as ⟨ k1, hk1 ⟩
              refine ⟨ hlen1, by omega, by omega, by omega, by rw [hk1]; exact htake,
                fun hp => ?_, by omega ⟩
              subst hjp; unfold heldAt; rw [hh1, hc1, hlenj1]
            next hjp =>
              simp only [bind_ok]
              step as ⟨ k1, hk1 ⟩
              refine ⟨ hlen1, by omega, by omega, by omega, by rw [hk1]; exact htake,
                fun hp => hhj ?_, by omega ⟩
              have : j.val ≠ primary.val := fun e => hjp (UScalar.eq_of_val_eq e)
              rw [hk1] at hp; omega
        next hzero =>
          have hc0 : c.val = 0 := by scalar_tac
          have hM : mergeRev (sorted.val.take j.val) = [] := by
            rw [← List.length_eq_zero_iff, ← hclen, hc0]
          rw [hM] at hsucc
          simp only [mergeStep] at hsucc
          obtain ⟨ r1, r2 ⟩ := r
          step*
          have htake : s.val.take count1.val = (mergeRev (sorted.val.take (j.val + 1))).reverse := by
            rw [s_post, Slice.set_val_eq, count1_post, hc0, take_set_end (by scalar_tac), hsucc]
            simp
          have hlen1 : s.val.length = out.val.length := by rw [s_post]; simp [hl]
          split
          next hjp =>
            step as ⟨ h1, hh1 ⟩
            step as ⟨ k1, hk1 ⟩
            refine ⟨ hlen1, by omega, by omega, by omega, by rw [hk1]; exact htake,
              fun hp => ?_, by omega ⟩
            subst hjp; unfold heldAt; rw [hh1, count1_post, hsucc]; simp; omega
          next hjp =>
            simp only [bind_ok]
            step as ⟨ k1, hk1 ⟩
            refine ⟨ hlen1, by omega, by omega, by omega, by rw [hk1]; exact htake,
              fun hp => hhj ?_, by omega ⟩
            have : j.val ≠ primary.val := fun e => hjp (UScalar.eq_of_val_eq e)
            rw [hk1] at hp; omega
      next hge2 =>
        have hmin : min sorted.val.length out.val.length = j.val := by scalar_tac
        simp only [WP.spec_ok]
        rw [hmin]
        exact ⟨ hl, hclen, hcur, hhj ⟩
    next hge =>
      have hmin : min sorted.val.length out.val.length = j.val := by scalar_tac
      simp only [WP.spec_ok]
      rw [hmin]
      exact ⟨ hl, hclen, hcur, hhj ⟩
  · exact ⟨ rfl, hk, hko, hck, hm, hh ⟩

/-- `merge` writes the merge of the ranges it has room for, newest last, and
names the range holding the primary, for every input. -/
theorem merge_spec (sorted : Slice (Usize × Usize)) (primary : Usize) (out : Slice (Usize × Usize)) :
    selections.merge sorted primary out ⦃ r =>
      r.2.val.length = out.val.length ∧
      r.1.1.val = (mergeRev (sorted.val.take (min sorted.val.length out.val.length))).length ∧
      r.2.val.take r.1.1.val = (mergeRev (sorted.val.take (min sorted.val.length out.val.length))).reverse ∧
      (primary.val < min sorted.val.length out.val.length →
        r.1.2.val = heldAt sorted.val primary.val) ⦄ := by
  unfold selections.merge
  step with merge_loop_spec sorted primary out 0#usize 0#usize 0#usize (by simp) (by simp) (by simp)
    (by simp [mergeRev]) (fun h => by simp at h) as ⟨ o, c, h, ho1, ho2, ho3, ho4 ⟩
  exact ⟨ ho1, ho2, ho3, ho4 ⟩

/-! ### What the merge keeps true -/

/-- Everything the merge so far, newest first, knows about the ranges it has
read (`seen`): consecutive ranges are apart, each is a range, each starts
where some input starts and ends where some input ends, every input lies
inside one of them and every byte of one lies inside some input. -/
def MergeInv (m seen : List (Usize × Usize)) : Prop :=
  m.IsChain (fun b a => Disjoint a b) ∧ (∀ y ∈ m, y.1.val ≤ y.2.val) ∧
  (∀ y ∈ m, ∃ x ∈ seen, y.1 = x.1) ∧ (∀ y ∈ m, ∃ x ∈ seen, y.2 = x.2) ∧
  (∀ x ∈ seen, ∃ y ∈ m, y.1.val ≤ x.1.val ∧ x.2.val ≤ y.2.val) ∧
  (∀ y ∈ m, ∀ b : Nat, y.1.val ≤ b → b < y.2.val → ∃ x ∈ seen, x.1.val ≤ b ∧ b < x.2.val)

theorem mergeInv_step {m seen : List (Usize × Usize)} {r : Usize × Usize} (hinv : MergeInv m seen)
    (hr : r.1.val ≤ r.2.val) (hle : ∀ x ∈ seen, x.1.val ≤ r.1.val) :
    MergeInv (mergeStep m r) (seen ++ [r]) := by
  obtain ⟨ hc, hwf, hst, hen, hin, hout ⟩ := hinv
  cases m with
  | nil =>
    have hseen : seen = [] := by
      cases seen with
      | nil => rfl
      | cons x _ => obtain ⟨ y, hy, _ ⟩ := hin x (by simp); simp at hy
    subst hseen
    simp only [mergeStep, List.nil_append]
    refine ⟨ List.isChain_singleton _, by simpa using hr, by simp, by simp, by simp, ?_ ⟩
    intro y hy b h1 h2
    simp only [List.mem_singleton] at hy; subst hy
    exact ⟨ y, by simp, h1, h2 ⟩
  | cons last rest =>
    -- the newest range starts where some input before `r` starts
    have hlast : last.1.val ≤ r.1.val := by
      obtain ⟨ x, hx, hxe ⟩ := hst last (by simp)
      rw [hxe]; exact hle x hx
    simp only [mergeStep]
    split
    next hJ =>
      have hg1 : (grow last r).1 = last.1 := by unfold grow; split_ifs <;> rfl
      have hg2 : last.2.val ≤ (grow last r).2.val ∧ r.2.val ≤ (grow last r).2.val ∧
          ((grow last r).2 = last.2 ∨ (grow last r).2 = r.2) := by
        unfold grow; split_ifs <;> simp <;> omega
      have hlwf := hwf last (by simp)
      refine ⟨ ?_, ?_, ?_, ?_, ?_, ?_ ⟩
      · rw [List.isChain_cons] at hc ⊢
        refine ⟨ fun y hy => ?_, hc.2 ⟩
        have := hc.1 y hy
        unfold Disjoint at this ⊢
        rw [hg1]; exact this
      · intro y hy
        rcases List.mem_cons.mp hy with rfl | hy
        · rw [hg1]; omega
        · exact hwf y (by simp [hy])
      · intro y hy
        rcases List.mem_cons.mp hy with rfl | hy
        · obtain ⟨ x, hx, hxe ⟩ := hst last (by simp)
          exact ⟨ x, by simp [hx], by rw [hg1, hxe] ⟩
        · obtain ⟨ x, hx, hxe ⟩ := hst y (by simp [hy])
          exact ⟨ x, by simp [hx], hxe ⟩
      · intro y hy
        rcases List.mem_cons.mp hy with rfl | hy
        · rcases hg2.2.2 with he | he
          · obtain ⟨ x, hx, hxe ⟩ := hen last (by simp)
            exact ⟨ x, by simp [hx], by rw [he, hxe] ⟩
          · exact ⟨ r, by simp, he ⟩
        · obtain ⟨ x, hx, hxe ⟩ := hen y (by simp [hy])
          exact ⟨ x, by simp [hx], hxe ⟩
      · intro x hx
        rcases List.mem_append.mp hx with hx | hx
        · obtain ⟨ y, hy, h1, h2 ⟩ := hin x hx
          rcases List.mem_cons.mp hy with rfl | hy
          · exact ⟨ grow y r, by simp, by rw [hg1]; exact h1, by omega ⟩
          · exact ⟨ y, by simp [hy], h1, h2 ⟩
        · simp only [List.mem_singleton] at hx; subst hx
          exact ⟨ grow last x, by simp, by rw [hg1]; exact hlast, hg2.2.1 ⟩
      · intro y hy b h1 h2
        rcases List.mem_cons.mp hy with rfl | hy
        · rw [hg1] at h1
          by_cases hb : b < last.2.val
          · obtain ⟨ x, hx, hx1, hx2 ⟩ := hout last (by simp) b h1 hb
            exact ⟨ x, by simp [hx], hx1, hx2 ⟩
          · refine ⟨ r, by simp, ?_, ?_ ⟩
            · unfold Joins at hJ; omega
            · rcases hg2.2.2 with he | he
              · rw [he] at h2; omega
              · rw [he] at h2; exact h2
        · obtain ⟨ x, hx, hx1, hx2 ⟩ := hout y (by simp [hy]) b h1 h2
          exact ⟨ x, by simp [hx], hx1, hx2 ⟩
    next hJ =>
      unfold Joins at hJ
      refine ⟨ ?_, ?_, ?_, ?_, ?_, ?_ ⟩
      · exact List.IsChain.cons_cons ⟨ by omega, by omega ⟩ hc
      · intro y hy
        rcases List.mem_cons.mp hy with rfl | hy
        · exact hr
        · exact hwf y hy
      · intro y hy
        rcases List.mem_cons.mp hy with rfl | hy
        · exact ⟨ y, by simp, rfl ⟩
        · obtain ⟨ x, hx, hxe ⟩ := hst y hy
          exact ⟨ x, by simp [hx], hxe ⟩
      · intro y hy
        rcases List.mem_cons.mp hy with rfl | hy
        · exact ⟨ y, by simp, rfl ⟩
        · obtain ⟨ x, hx, hxe ⟩ := hen y hy
          exact ⟨ x, by simp [hx], hxe ⟩
      · intro x hx
        rcases List.mem_append.mp hx with hx | hx
        · obtain ⟨ y, hy, h1, h2 ⟩ := hin x hx
          exact ⟨ y, by simp [hy], h1, h2 ⟩
        · simp only [List.mem_singleton] at hx; subst hx
          exact ⟨ x, by simp, le_refl _, le_refl _ ⟩
      · intro y hy b h1 h2
        rcases List.mem_cons.mp hy with rfl | hy
        · exact ⟨ y, by simp, h1, h2 ⟩
        · obtain ⟨ x, hx, hx1, hx2 ⟩ := hout y hy b h1 h2
          exact ⟨ x, by simp [hx], hx1, hx2 ⟩

theorem mergeInv_foldl (rest : List (Usize × Usize)) : ∀ (m seen : List (Usize × Usize)),
    MergeInv m seen → (seen ++ rest).Pairwise (fun a b => a.1.val ≤ b.1.val) →
    (∀ x ∈ rest, x.1.val ≤ x.2.val) → MergeInv (rest.foldl mergeStep m) (seen ++ rest) := by
  -- an `induction`, not a recursive definition: the audit's dependency walk
  -- sees `mergeInv_step` in the proof term, so a mutant breaking it reaches
  -- every claim that rests on the invariant
  induction rest with
  | nil => intro m seen hinv _ _; simpa using hinv
  | cons r rest ih =>
    intro m seen hinv hsorted hwf
    simp only [List.foldl_cons]
    have hle : ∀ x ∈ seen, x.1.val ≤ r.1.val := by
      intro x hx
      rw [List.pairwise_append] at hsorted
      exact hsorted.2.2 x hx r (by simp)
    have := ih (mergeStep m r) (seen ++ [r])
      (mergeInv_step hinv (hwf r (by simp)) hle) (by simpa using hsorted)
      (fun x hx => hwf x (by simp [hx]))
    simpa using this

/-- The merge of sorted ranges keeps `MergeInv` against all of them. -/
theorem mergeRev_inv (l : List (Usize × Usize)) (hsorted : l.Pairwise (fun a b => a.1.val ≤ b.1.val))
    (hwf : ∀ x ∈ l, x.1.val ≤ x.2.val) : MergeInv (mergeRev l) l := by
  have := mergeInv_foldl l [] [] ⟨ List.isChain_nil, by simp, by simp, by simp, by simp, by simp ⟩
    (by simpa using hsorted) hwf
  simpa [mergeRev] using this

/-! ### Facts the claims need beyond the invariant -/

/-- No start is lost: every range of the merge so far has one with its start
after any further ranges. -/
theorem mergeStep_keeps_start (m : List (Usize × Usize)) (r : Usize × Usize) :
    ∀ y ∈ m, ∃ y' ∈ mergeStep m r, y'.1 = y.1 := by
  intro y hy
  cases m with
  | nil => simp at hy
  | cons last rest =>
    simp only [mergeStep]
    split
    · rcases List.mem_cons.mp hy with rfl | hy
      · exact ⟨ grow y r, by simp, by unfold grow; split_ifs <;> rfl ⟩
      · exact ⟨ y, by simp [hy], rfl ⟩
    · exact ⟨ y, by simp [hy], rfl ⟩

theorem foldl_keeps_start : ∀ (rest m : List (Usize × Usize)),
    ∀ y ∈ m, ∃ y' ∈ rest.foldl mergeStep m, y'.1 = y.1
  | [], _, y, hy => ⟨ y, hy, rfl ⟩
  | r :: rest, m, y, hy => by
    obtain ⟨ y1, hy1, he1 ⟩ := mergeStep_keeps_start m r y hy
    obtain ⟨ y2, hy2, he2 ⟩ := foldl_keeps_start rest (mergeStep m r) y1 hy1
    exact ⟨ y2, hy2, by rw [he2, he1] ⟩

/-- `m'` extends `m`: every range of `m` (oldest first) keeps its place and
its start, and reaches at least as far. -/
def Extends (m m' : List (Usize × Usize)) : Prop :=
  ∃ hl : m.length ≤ m'.length, ∀ i (hi : i < m.length),
    (m'.reverse[i]'(by simp; omega)).1 = (m.reverse[i]'(by simp; omega)).1 ∧
    (m.reverse[i]'(by simp; omega)).2.val ≤ (m'.reverse[i]'(by simp; omega)).2.val

theorem mergeStep_extends (m : List (Usize × Usize)) (r : Usize × Usize) : Extends m (mergeStep m r) := by
  cases m with
  | nil => exact ⟨ by simp, fun i hi => by simp at hi ⟩
  | cons last rest =>
    simp only [mergeStep]
    split
    · refine ⟨ by simp, fun i hi => ?_ ⟩
      simp only [List.reverse_cons, List.length_cons] at hi ⊢
      by_cases hil : i < rest.length
      · rw [List.getElem_append_left (by simpa using hil), List.getElem_append_left (by simpa using hil)]
        exact ⟨ rfl, le_refl _ ⟩
      · have hi' : i = rest.length := by omega
        subst hi'
        rw [List.getElem_append_right (by simp), List.getElem_append_right (by simp)]
        simp only [List.length_reverse, Nat.sub_self, List.getElem_cons_zero]
        unfold grow; split_ifs <;> simp; omega
    · refine ⟨ by simp, fun i hi => ?_ ⟩
      simp only [List.reverse_cons, List.length_cons] at hi ⊢
      rw [List.getElem_append_left (by simpa using hi)]
      exact ⟨ rfl, le_refl _ ⟩

theorem extends_trans {a b c : List (Usize × Usize)} (hab : Extends a b) (hbc : Extends b c) :
    Extends a c := by
  obtain ⟨ hl1, h1 ⟩ := hab
  obtain ⟨ hl2, h2 ⟩ := hbc
  refine ⟨ by omega, fun i hi => ?_ ⟩
  have e1 := h1 i hi
  have e2 := h2 i (by omega)
  exact ⟨ by rw [e2.1, e1.1], by omega ⟩

theorem foldl_extends : ∀ (rest m : List (Usize × Usize)), Extends m (rest.foldl mergeStep m)
  | [], _ => ⟨ le_refl _, fun _ _ => ⟨ rfl, le_refl _ ⟩ ⟩
  | r :: rest, m => extends_trans (mergeStep_extends m r) (foldl_extends rest (mergeStep m r))

/-- After a range goes in, the newest range of the merge holds it. -/
theorem mergeStep_head_holds {m seen : List (Usize × Usize)} {r : Usize × Usize}
    (hinv : MergeInv m seen) (hle : ∀ x ∈ seen, x.1.val ≤ r.1.val) :
    ∃ y rest, mergeStep m r = y :: rest ∧ y.1.val ≤ r.1.val ∧ r.2.val ≤ y.2.val := by
  cases m with
  | nil => exact ⟨ r, [], rfl, le_refl _, le_refl _ ⟩
  | cons last rest =>
    have hlast : last.1.val ≤ r.1.val := by
      obtain ⟨ x, hx, hxe ⟩ := hinv.2.2.1 last (by simp)
      rw [hxe]; exact hle x hx
    simp only [mergeStep]
    split
    · refine ⟨ grow last r, rest, rfl, ?_, ?_ ⟩ <;> unfold grow <;> split_ifs <;> (try simp) <;> omega
    · exact ⟨ r, last :: rest, rfl, le_refl _, le_refl _ ⟩

/-- Merging ranges that are already apart writes them unchanged. -/
theorem foldl_apart : ∀ (l acc : List (Usize × Usize)), (acc.reverse ++ l).IsChain Disjoint →
    l.foldl mergeStep acc = l.reverse ++ acc
  | [], acc, _ => by simp
  | x :: l, acc, h => by
    simp only [List.foldl_cons, List.reverse_cons, List.append_assoc, List.singleton_append]
    have hstep : mergeStep acc x = x :: acc := by
      cases acc with
      | nil => rfl
      | cons last rest =>
        simp only [List.reverse_cons, List.append_assoc, List.singleton_append] at h
        have hd : Disjoint last x := (List.isChain_append_cons_cons.mp h).2.1
        unfold Disjoint at hd
        simp only [mergeStep, Joins, show ¬ (x.1.val < last.2.val ∨ x.1.val = last.1.val) by omega,
          ↓reduceIte]
    rw [hstep]
    apply foldl_apart l (x :: acc)
    simpa using h

/-! ### The claims -/

/-- With room for every range, `merge` writes the merge of all of them. -/
theorem merge_whole (sorted : Slice (Usize × Usize)) (primary : Usize) (out : Slice (Usize × Usize))
    (hroom : sorted.val.length ≤ out.val.length) :
    selections.merge sorted primary out ⦃ r =>
      r.1.1.val ≤ r.2.val.length ∧ r.2.val.take r.1.1.val = (mergeRev sorted.val).reverse ∧
      (primary.val < sorted.val.length →
        r.1.2.val = heldAt sorted.val primary.val) ⦄ := by
  apply WP.spec_mono (merge_spec sorted primary out)
  intro r ⟨ hl, hc, ht, hh ⟩
  rw [Nat.min_eq_left hroom] at hc ht hh
  rw [List.take_length] at hc ht
  refine ⟨ ?_, ht, hh ⟩
  have := congrArg List.length ht
  simp only [List.length_take, List.length_reverse] at this
  omega

/-- The merged ranges are apart and in order: each starts after the one
before it starts and no earlier than it ends. -/
theorem merge_sorted (sorted : Slice (Usize × Usize)) (primary : Usize) (out : Slice (Usize × Usize))
    (hroom : sorted.val.length ≤ out.val.length)
    (hsorted : sorted.val.Pairwise (fun a b => a.1.val ≤ b.1.val))
    (hwf : ∀ x ∈ sorted.val, x.1.val ≤ x.2.val) :
    selections.merge sorted primary out ⦃ r =>
      (r.2.val.take r.1.1.val).IsChain Disjoint ∧
      ∀ y ∈ r.2.val.take r.1.1.val, y.1.val ≤ y.2.val ⦄ := by
  apply WP.spec_mono (merge_whole sorted primary out hroom)
  intro r ⟨ _, ht, _ ⟩
  have hinv := mergeRev_inv sorted.val hsorted hwf
  rw [ht]
  exact ⟨ List.isChain_reverse.mpr hinv.1, fun y hy => hinv.2.1 y (List.mem_reverse.mp hy) ⟩

/-- Nothing is lost and nothing invented: every input lies inside one merged
range, and every byte of a merged range lies inside some input. -/
theorem merge_covers (sorted : Slice (Usize × Usize)) (primary : Usize) (out : Slice (Usize × Usize))
    (hroom : sorted.val.length ≤ out.val.length)
    (hsorted : sorted.val.Pairwise (fun a b => a.1.val ≤ b.1.val))
    (hwf : ∀ x ∈ sorted.val, x.1.val ≤ x.2.val) :
    selections.merge sorted primary out ⦃ r =>
      (∀ x ∈ sorted.val, ∃ y ∈ r.2.val.take r.1.1.val, y.1.val ≤ x.1.val ∧ x.2.val ≤ y.2.val) ∧
      (∀ y ∈ r.2.val.take r.1.1.val, ∀ b : Nat, y.1.val ≤ b → b < y.2.val →
        ∃ x ∈ sorted.val, x.1.val ≤ b ∧ b < x.2.val) ⦄ := by
  apply WP.spec_mono (merge_whole sorted primary out hroom)
  intro r ⟨ _, ht, _ ⟩
  have hinv := mergeRev_inv sorted.val hsorted hwf
  rw [ht]
  refine ⟨ fun x hx => ?_, fun y hy => hinv.2.2.2.2.2 y (List.mem_reverse.mp hy) ⟩
  obtain ⟨ y, hy, h1, h2 ⟩ := hinv.2.2.2.2.1 x hx
  exact ⟨ y, List.mem_reverse.mpr hy, h1, h2 ⟩

/-- Ranges that only touch stay apart: an input that starts after every
input before it starts, and no earlier than each of them ends, starts a
merged range of its own. -/
theorem merge_apart (sorted : Slice (Usize × Usize)) (primary : Usize) (out : Slice (Usize × Usize))
    (hroom : sorted.val.length ≤ out.val.length)
    (hsorted : sorted.val.Pairwise (fun a b => a.1.val ≤ b.1.val))
    (hwf : ∀ x ∈ sorted.val, x.1.val ≤ x.2.val) :
    selections.merge sorted primary out ⦃ r =>
      ∀ a x b, sorted.val = a ++ x :: b → (∀ y ∈ a, y.1.val < x.1.val ∧ y.2.val ≤ x.1.val) →
        ∃ z ∈ r.2.val.take r.1.1.val, z.1 = x.1 ⦄ := by
  apply WP.spec_mono (merge_whole sorted primary out hroom)
  intro r ⟨ _, ht, _ ⟩ a x b hs hbefore
  rw [ht, hs]
  have hinv := mergeRev_inv a (by rw [hs] at hsorted; exact (List.pairwise_append.mp hsorted).1)
    (fun y hy => hwf y (by rw [hs]; simp [hy]))
  -- `x` does not join the merge of the inputs before it
  have hx : mergeStep (mergeRev a) x = x :: mergeRev a := by
    cases hm : mergeRev a with
    | nil => rfl
    | cons last rest =>
      rw [hm] at hinv
      obtain ⟨ s1, hs1, he1 ⟩ := hinv.2.2.1 last (by simp)
      obtain ⟨ s2, hs2, he2 ⟩ := hinv.2.2.2.1 last (by simp)
      have h1 := (hbefore s1 hs1).1
      have h2 := (hbefore s2 hs2).2
      rw [← he1] at h1
      rw [← he2] at h2
      simp only [mergeStep, Joins, show ¬ (x.1.val < last.2.val ∨ x.1.val = last.1.val) by omega,
        ↓reduceIte]
  have hfold : mergeRev (a ++ x :: b) = b.foldl mergeStep (x :: mergeRev a) := by
    rw [mergeRev, List.foldl_append, List.foldl_cons, ← mergeRev, hx]
  rw [hfold]
  obtain ⟨ z, hz, hze ⟩ := foldl_keeps_start b (x :: mergeRev a) x (by simp)
  exact ⟨ z, List.mem_reverse.mpr hz, hze ⟩

/-- The returned index names the merged range that holds the primary. -/
theorem merge_primary (sorted : Slice (Usize × Usize)) (primary : Usize) (out : Slice (Usize × Usize))
    (hroom : sorted.val.length ≤ out.val.length)
    (hsorted : sorted.val.Pairwise (fun a b => a.1.val ≤ b.1.val))
    (hwf : ∀ x ∈ sorted.val, x.1.val ≤ x.2.val) (hp : primary.val < sorted.val.length) :
    selections.merge sorted primary out ⦃ r =>
      ∃ hh : r.1.2.val < (r.2.val.take r.1.1.val).length,
        (r.2.val.take r.1.1.val)[r.1.2.val].1.val ≤ sorted.val[primary.val].1.val ∧
        sorted.val[primary.val].2.val ≤ (r.2.val.take r.1.1.val)[r.1.2.val].2.val ⦄ := by
  apply WP.spec_mono (merge_whole sorted primary out hroom)
  intro r ⟨ _, ht, hh ⟩
  have hheld := hh hp
  -- the merge up to the primary, whose newest range holds it
  have hsplit : sorted.val = sorted.val.take primary.val ++ sorted.val[primary.val] ::
      sorted.val.drop (primary.val + 1) := by simp
  have hpre : (sorted.val.take primary.val).Pairwise (fun a b => a.1.val ≤ b.1.val) := by
    rw [hsplit] at hsorted; exact (List.pairwise_append.mp hsorted).1
  have hinv := mergeRev_inv (sorted.val.take primary.val) hpre
    (fun y hy => hwf y (List.mem_of_mem_take hy))
  have hle : ∀ x ∈ sorted.val.take primary.val, x.1.val ≤ sorted.val[primary.val].1.val := by
    intro x hx
    rw [hsplit] at hsorted
    exact (List.pairwise_append.mp hsorted).2.2 x hx _ (by simp only [List.mem_cons, true_or])
  obtain ⟨ y, rest, hy, h1, h2 ⟩ := mergeStep_head_holds hinv hle
  have hsucc := mergeRev_succ sorted.val primary.val hp
  rw [hy] at hsucc
  unfold heldAt at hheld
  rw [hsucc] at hheld
  simp only [List.length_cons, Nat.add_sub_cancel] at hheld
  have hfold : mergeRev sorted.val = (sorted.val.drop (primary.val + 1)).foldl mergeStep (y :: rest) := by
    conv => lhs; rw [← List.take_append_drop (primary.val + 1) sorted.val]
    rw [mergeRev, List.foldl_append, ← mergeRev, hsucc]
  have hext' : Extends (y :: rest) (mergeRev sorted.val) := by
    rw [hfold]; exact foldl_extends _ _
  obtain ⟨ hl, hext ⟩ := hext'
  have hi : r.1.2.val < (y :: rest).length := by simp; omega
  obtain ⟨ e1, e2 ⟩ := hext r.1.2.val hi
  have hy' : (y :: rest).reverse[r.1.2.val]'(by simp; omega) = y := by
    simp only [List.reverse_cons]
    rw [List.getElem_append_right (by simp; omega)]
    simp
  rw [hy'] at e1 e2
  simp only [ht]
  refine ⟨ by simp; omega, ?_, ?_ ⟩
  · rw [e1]; exact h1
  · omega

/-- Merging the merged ranges again changes nothing. -/
theorem merge_fixed (sorted : Slice (Usize × Usize)) (primary : Usize) (out : Slice (Usize × Usize))
    (hroom : sorted.val.length ≤ out.val.length)
    (hsorted : sorted.val.Pairwise (fun a b => a.1.val ≤ b.1.val))
    (hwf : ∀ x ∈ sorted.val, x.1.val ≤ x.2.val) :
    selections.merge sorted primary out ⦃ r =>
      ∀ (again : Slice (Usize × Usize)) (primary₂ : Usize) (out₂ : Slice (Usize × Usize)),
        again.val = r.2.val.take r.1.1.val → again.val.length ≤ out₂.val.length →
        selections.merge again primary₂ out₂ ⦃ r₂ => r₂.2.val.take r₂.1.1.val = again.val ⦄ ⦄ := by
  apply WP.spec_mono (merge_whole sorted primary out hroom)
  intro r ⟨ _, ht, _ ⟩ again primary₂ out₂ hagain hroom₂
  have hinv := mergeRev_inv sorted.val hsorted hwf
  apply WP.spec_mono (merge_whole again primary₂ out₂ hroom₂)
  intro r₂ ⟨ _, ht₂, _ ⟩
  rw [ht₂, mergeRev, foldl_apart again.val [] (by
    rw [hagain, ht]; simpa using List.isChain_reverse.mpr hinv.1)]
  simp

/-- The merged ranges are a batch `validate_batch` accepts, against any
buffer every input fits in: a merged selection set can always be edited as
one batch. -/
theorem merge_batch (sorted : Slice (Usize × Usize)) (primary : Usize) (out : Slice (Usize × Usize))
    (hroom : sorted.val.length ≤ out.val.length)
    (hsorted : sorted.val.Pairwise (fun a b => a.1.val ≤ b.1.val))
    (hwf : ∀ x ∈ sorted.val, x.1.val ≤ x.2.val) :
    selections.merge sorted primary out ⦃ r =>
      ∀ len : Nat, (∀ x ∈ sorted.val, x.2.val ≤ len) → BatchOk len (r.2.val.take r.1.1.val) ⦄ := by
  apply WP.spec_mono (merge_whole sorted primary out hroom)
  intro r ⟨ _, ht, _ ⟩ len hlen
  have hinv := mergeRev_inv sorted.val hsorted hwf
  rw [ht]
  refine ⟨ fun y hy => ?_, List.isChain_iff_getElem.mp (List.isChain_reverse.mpr hinv.1) ⟩
  have hy' := List.mem_reverse.mp hy
  obtain ⟨ x, hx, hxe ⟩ := hinv.2.2.2.1 y hy'
  exact ⟨ hinv.2.1 y hy', by rw [hxe]; exact hlen x hx ⟩

end Strop.Kernel
