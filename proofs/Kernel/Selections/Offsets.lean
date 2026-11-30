import Extracted.StropKernel
import Kernel.EditMap
import Kernel.Layout

/-!
# Cursors after a batch (many-selections RFC, 2026-11-29)

Theorems over the Aeneas translation of `strop_kernel::selections::offsets`.

- `offsets_total`: for every input, `offsets` writes `satOffset`, the
  saturating one-pass start. On an accepted batch of one buffer nothing
  saturates (`satOffset_eq`): `offsets_spec` (each edit's start moves by what
  the edits before it added minus what they removed) and `offsets_agrees`
  (that is exactly where `map_through_edits` takes the start through the
  edits before it, journaled back to front: the per-cursor fold the
  mirrored insert ran), and `offsets_landing` (a point any distance past an
  edit's start moves with it: where a command run at each cursor, last
  first, leaves each cursor).
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel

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

/-- A cursor any distance past an edit's start moves with it: a point `p` at
or after edit `i`'s start, taken by `map_through_edits` through the edits
before it journaled back to front, lands as far past the start `offsets`
writes for edit `i`. A command run at each cursor, last first, places every
cursor this way: its landing in its own run, moved by the runs before it.
`hp` says the point plus what the batch writes stays below the platform
bound, as offsets into one buffer do. -/
theorem offsets_landing (edits : Slice (Usize × Usize × Usize)) (out : Slice Usize)
    (hchain : Chain3 (edits.val.map newEnd))
    (hfit : ∀ i (hi : i < edits.val.length),
      edits.val[i].1.val + (edits.val.map (fun e => e.1.val + e.2.2.val)).sum ≤ Usize.max) :
    selections.offsets edits out ⦃ o =>
      ∀ i (hi : i < edits.val.length) (ho : i < o.val.length) (p : Usize)
        (journal : Slice (Usize × Usize × Usize)),
        edits.val[i].1.val ≤ p.val →
        p.val + (edits.val.map (fun e => e.1.val + e.2.2.val)).sum ≤ Usize.max →
        journal.val.reverse.map extent = (edits.val.take i).map newEnd →
        editmap.map_through_edits p journal ⦃ r =>
          r.val = o.val[i].val + (p.val - edits.val[i].1.val) ⦄ ⦄ := by
  apply WP.spec_mono (offsets_total edits out)
  intro o ⟨ _, ho' ⟩ i hi hio p journal hstart hp hj
  have ho := satOffset_eq edits hchain hfit i hi
  rw [← ho' i hi hio] at ho
  have hsplit : edits.val = edits.val.take i ++ edits.val[i] :: edits.val.drop (i + 1) := by
    simp
  have hc : Chain3 ((edits.val.take i).map newEnd) := by
    rw [← map_newEnd_take]
    apply chain3_append_left _ ((edits.val.map newEnd).drop i)
    rw [List.take_append_drop]; exact hchain
  have hbefore : ∀ x ∈ (edits.val.take i).map newEnd, x.2.1 ≤ p.val := by
    intro x hx
    have := chain3_before _ (newEnd edits.val[i]) ((edits.val.drop (i + 1)).map newEnd)
      (by rw [← List.map_cons, ← List.map_append, ← hsplit]; exact hchain) x hx
    simp only [newEnd] at this
    omega
  have hwf : ∀ x ∈ edits.val.take i, x.1.val ≤ x.2.1.val := by
    intro x hx
    exact chain3_wf _ hc (newEnd x) (List.mem_map_of_mem hx)
  -- the journal's new ends sum to the batch's, so the point never saturates
  have hbound : p.val + (journal.val.map (fun e => e.2.2.val)).sum ≤ Usize.max := by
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
    omega
  apply WP.spec_mono (map_through_edits_composition p journal (by rw [hj]; exact hc) hbound)
  intro r hr
  rw [hj, directMap_after _ _ hc hbefore, sum_deltas _ hwf] at hr
  omega

end Strop.Kernel
