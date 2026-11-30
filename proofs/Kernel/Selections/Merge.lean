import Extracted.StropKernel
import Kernel.EditMap

/-!
# Merging a selection set (many-selections RFC, 2026-11-29)

Theorems over the Aeneas translation of `strop_kernel::selections::merge`.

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
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel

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
