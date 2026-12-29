import Extracted.StropKernel
import Kernel.EditMap
import Kernel.Roomy

/-!
# Ring-0 edit spine (`#510`, `EDIT-6`, `EDIT-7`, `EDIT-8`, `HIST-3`)

Theorems over the Aeneas translation of `strop_kernel::edit`:

- `step_geometry_spec`: total exact specification of `edit.step_geometry`.
- `journal_batch_spec` (`EDIT-8`): total exact specification of `edit.journal_batch` —
  one entry per replacement in application (reverse) order, with `new_end = sat_add start len`.
- `splice_spec`: total exact specification of `edit.splice`.
- `splice_undo_inverse` (`HIST-3`): splicing the removed slice back over the inserted span
  restores the pre-edit bytes byte for byte.
- `splice_preserves_byte` (`EDIT-7` single step): any byte outside `s..e` sits unchanged at
  `mapSpec p s e (s + repl.length)`.
- `apply_batch_spec`: total exact specification of `edit.apply_batch`.
- `apply_batch_eq_simultaneous` (`EDIT-6`): on a `BatchOk` batch, back-to-front application
  equals simultaneous replacement `t[..s0] ++ x0 ++ t[e0..s1] ++ x1 ++ ... ++ t[e(n-1)..]`.
- `apply_batch_preserves_bytes` (`EDIT-7`): on a `BatchOk` batch, every byte outside all
  replaced ranges sits unchanged at `mapThroughEditsSpec p journal`.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel

/-! ## Pure specifications -/

/-- Exact single-splice over `List U8` matching `edit.splice`'s clamped bounds. -/
def spliceSpec (text : List U8) (s e : Nat) (repl : List U8) : List U8 :=
  let s' := min s text.length
  let e' := max s' (min e text.length)
  text.take s' ++ repl ++ text.drop e'

/-- Slice `payload[off..off+len]` with clamped/saturating bounds matching `splice_payload_slice`. -/
def payloadSlice (payload : List U8) (span : Usize × Usize) : List U8 :=
  let p0 := min span.1.val payload.length
  let p1 := min (min (p0 + span.2.val) Usize.max) payload.length
  (payload.drop p0).take (p1 - p0)

/-- Back-to-front application of `ranges[..k]` / `spans[..k]` onto `text`. -/
def applyBackToFront (text : List U8) (ranges : List (Usize × Usize))
    (payload : List U8) (spans : List (Usize × Usize)) : Nat → List U8
  | 0 => text
  | k + 1 =>
      match ranges[k]?, spans[k]? with
      | some (s, e), some sp =>
          let afterLast := spliceSpec text s.val e.val (payloadSlice payload sp)
          applyBackToFront afterLast ranges payload spans k
      | _, _ => text

/-- Simultaneous replacement specification (`EDIT-6`):
`text[cursor..s0] ++ x0 ++ text[e0..s1] ++ ... ++ text[e(n-1)..]`. -/
def applySimultaneous (text : List U8) (cursor : Nat) :
    List (Usize × Usize) → List (Usize × Usize) → List U8 → List U8
  | [], _, _ => text.drop cursor
  | _, [], _ => text.drop cursor
  | (s, e) :: rs, sp :: sps, payload =>
      (text.drop cursor).take (s.val - cursor) ++
      payloadSlice payload sp ++
      applySimultaneous text e.val rs sps payload

/-- Application-order (back-to-front) journal entries (`EDIT-8`). -/
def journalBatchSpec (ranges : List (Usize × Usize)) (replLens : List Usize) :
    Nat → List (Usize × Usize × Usize)
  | 0 => []
  | k + 1 =>
      match ranges[k]?, replLens[k]? with
      | some (s, oe), some rlen =>
          (s, oe, core.num.Usize.saturating_add s rlen) :: journalBatchSpec ranges replLens k
      | _, _ => []

/-- Saturating sum of `spans[..n].map (·.2.val)`. -/
def sumSpanLensSpec (spans : List (Usize × Usize)) (n : Nat) : Nat :=
  (spans.take n).foldl (fun acc sp => min (acc + sp.2.val) Usize.max) 0

/-! ## Step 1: `step_geometry` and `journal_batch` (`EDIT-8`) -/

theorem step_geometry_spec (start old_end repl_len : Usize) :
    edit.step_geometry start old_end repl_len ⦃ r =>
      r = (start, old_end, core.num.Usize.saturating_add start repl_len) ∧
      r.2.2.val = min (start.val + repl_len.val) Usize.max ⦄ := by
  unfold edit.step_geometry
  simp only [lift, bind_ok, WP.spec_ok]
  exact ⟨ trivial, saturating_add_val start repl_len ⟩

theorem journal_batch_loop_spec (ranges : Slice (Usize × Usize)) (repl_lens : Slice Usize)
    (out : alloc.vec.Vec (Usize × Usize × Usize)) (k : Usize)
    (hk1 : k.val ≤ ranges.val.length) (hk2 : k.val ≤ repl_lens.val.length)
    (hroom : out.val.length + k.val ≤ Usize.max) :
    edit.journal_batch_loop ranges repl_lens out k ⦃ r =>
      r.val = out.val ++ journalBatchSpec ranges.val repl_lens.val k.val ⦄ := by
  unfold edit.journal_batch_loop
  apply loop.spec_decr_nat
    (fun (st : alloc.vec.Vec (Usize × Usize × Usize) × Usize) => st.2.val)
    (fun (st : alloc.vec.Vec (Usize × Usize × Usize) × Usize) =>
      st.2.val ≤ ranges.val.length ∧ st.2.val ≤ repl_lens.val.length ∧
      st.1.val.length + st.2.val ≤ Usize.max ∧
      st.1.val ++ journalBatchSpec ranges.val repl_lens.val st.2.val =
        out.val ++ journalBatchSpec ranges.val repl_lens.val k.val)
  · intro ⟨ cur, j ⟩ ⟨ hj1, hj2, hcap, heq ⟩
    simp only at hj1 hj2 hcap heq
    unfold edit.journal_batch_loop.body
    try dsimp only
    split
    next hgt =>
      step as ⟨ j1, hj1_eq ⟩
      have hj_succ : j.val = j1.val + 1 := by scalar_tac
      step as ⟨ range, hrange ⟩
      obtain ⟨ s, oe ⟩ := range
      step as ⟨ rlen, hrlen ⟩
      step with step_geometry_spec s oe rlen as ⟨ t, ht, _ ⟩
      step as ⟨ cur1, hcur1 ⟩
      refine ⟨ by omega, by omega, ?_, ?_, by omega ⟩
      · have hcl : cur1.val.length = cur.val.length + 1 := by
          rw [hcur1, List.length_append, List.length_singleton]
        omega
      · have hr_lt : j1.val < ranges.val.length := by omega
        have hl_lt : j1.val < repl_lens.val.length := by omega
        have hr_get : ranges.val[j1.val]? = some (s, oe) := by
          rw [List.getElem?_eq_getElem hr_lt, ← hrange]
        have hl_get : repl_lens.val[j1.val]? = some rlen := by
          rw [List.getElem?_eq_getElem hl_lt, ← hrlen]
        rw [← heq, hj_succ, journalBatchSpec, hr_get, hl_get, hcur1, ht]
        simp only [List.append_assoc, List.singleton_append]
    next hle =>
      have hj0 : j.val = 0 := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hj0]
      simp [journalBatchSpec]
  · exact ⟨ hk1, hk2, hroom, rfl ⟩

/-- `journal_batch` is total and records one `(start, old_end, new_end)` entry
per replacement in application (reverse) order (`EDIT-8`). -/
theorem journal_batch_spec (ranges : Slice (Usize × Usize)) (repl_lens : Slice Usize)
    (out : alloc.vec.Vec (Usize × Usize × Usize)) :
    edit.journal_batch ranges repl_lens out ⦃ r =>
      let n := min ranges.val.length repl_lens.val.length
      if out.val.length < Usize.max / 8 ∧ n < Usize.max / 8
      then r.val = out.val ++ journalBatchSpec ranges.val repl_lens.val n
      else r.val = out.val ⦄ := by
  unfold edit.journal_batch
  have hge := usize_max_ge
  dsimp only
  have hbranch : ∀ (n : Usize), n.val = min ranges.val.length repl_lens.val.length →
      (do
        let b ← roomy (alloc.vec.Vec.len out) n 0#usize
        if b then edit.journal_batch_loop ranges repl_lens out n else ok out) ⦃ r =>
          if out.val.length < Usize.max / 8 ∧ min ranges.val.length repl_lens.val.length < Usize.max / 8
          then r.val = out.val ++ journalBatchSpec ranges.val repl_lens.val (min ranges.val.length repl_lens.val.length)
          else r.val = out.val ⦄ := by
    intro n hn
    apply WP.spec_bind (roomy_spec (alloc.vec.Vec.len out) n 0#usize)
    intro c hc
    subst hc
    have hzero : (0#usize).val < Usize.max / 8 := by scalar_tac
    have hlen_o : (alloc.vec.Vec.len out).val = out.val.length := by scalar_tac
    by_cases h : out.val.length < Usize.max / 8 ∧ min ranges.val.length repl_lens.val.length < Usize.max / 8
    · have hdec : (alloc.vec.Vec.len out).val < Usize.max / 8 ∧ n.val < Usize.max / 8 ∧
          (0#usize).val < Usize.max / 8 := by omega
      simp only [hdec, and_self, decide_true, ↓reduceIte]
      have hcap : out.val.length + n.val ≤ Usize.max := by omega
      apply WP.spec_mono (journal_batch_loop_spec ranges repl_lens out n (by omega) (by omega) hcap)
      intro r hr
      simp only [h]
      rw [← hn]
      exact hr
    · have hdec : ¬ ((alloc.vec.Vec.len out).val < Usize.max / 8 ∧ n.val < Usize.max / 8 ∧
          (0#usize).val < Usize.max / 8) := by omega
      simp only [hdec, decide_false, Bool.false_eq_true, ↓reduceIte, WP.spec_ok]
      split_ifs
  split <;> simp only [bind_ok] <;> apply hbranch <;> scalar_tac

/-! ## Step 2: `splice`, undo inverse (`HIST-3`), and byte preservation (`EDIT-7`) -/

theorem splice_loop0_spec (text : Slice U8) (out : alloc.vec.Vec U8) (s i : Usize)
    (his : i.val ≤ s.val) (hsl : s.val ≤ text.val.length)
    (hcap : out.val.length + (s.val - i.val) ≤ Usize.max) :
    edit.splice_loop0 text out s i ⦃ r =>
      r.val = out.val ++ (text.val.drop i.val).take (s.val - i.val) ⦄ := by
  unfold edit.splice_loop0
  apply loop.spec_decr_nat
    (fun (st : alloc.vec.Vec U8 × Usize) => s.val - st.2.val)
    (fun (st : alloc.vec.Vec U8 × Usize) =>
      st.2.val ≤ s.val ∧ st.1.val.length + (s.val - st.2.val) ≤ Usize.max ∧
      st.1.val ++ (text.val.drop st.2.val).take (s.val - st.2.val) =
        out.val ++ (text.val.drop i.val).take (s.val - i.val))
  · intro ⟨ cur, j ⟩ ⟨ hjs, hcap', heq ⟩
    simp only at hjs hcap' heq
    unfold edit.splice_loop0.body
    try dsimp only
    split
    next hlt =>
      step as ⟨ b, hb ⟩
      step as ⟨ cur1, hcur1 ⟩
      step as ⟨ j1, hj1 ⟩
      refine ⟨ by scalar_tac, ?_, ?_, by scalar_tac ⟩
      · simp [hcur1]; scalar_tac
      · rw [← heq, hcur1, hj1, List.append_assoc, List.singleton_append]
        congr 1
        have hjlt : j.val < text.val.length := by scalar_tac
        have hdrop : text.val.drop j.val = b :: text.val.drop (j.val + 1) := by
          rw [List.drop_eq_getElem_cons hjlt, ← hb]
        have hsub : s.val - j.val = (s.val - (j.val + 1)) + 1 := by scalar_tac
        rw [hdrop, hsub, List.take_succ_cons]
    next hge =>
      have hjeq : j.val = s.val := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hjeq, Nat.sub_self, List.take_zero, List.append_nil]
  · exact ⟨ his, hcap, rfl ⟩

theorem splice_loop1_spec (repl : Slice U8) (out : alloc.vec.Vec U8) (j : Usize)
    (hjl : j.val ≤ repl.val.length)
    (hcap : out.val.length + (repl.val.length - j.val) ≤ Usize.max) :
    edit.splice_loop1 repl out j ⦃ r => r.val = out.val ++ repl.val.drop j.val ⦄ := by
  unfold edit.splice_loop1
  apply loop.spec_decr_nat
    (fun (st : alloc.vec.Vec U8 × Usize) => repl.val.length - st.2.val)
    (fun (st : alloc.vec.Vec U8 × Usize) =>
      st.2.val ≤ repl.val.length ∧ st.1.val.length + (repl.val.length - st.2.val) ≤ Usize.max ∧
      st.1.val ++ repl.val.drop st.2.val = out.val ++ repl.val.drop j.val)
  · intro ⟨ cur, k ⟩ ⟨ hkl, hcap', heq ⟩
    simp only at hkl hcap' heq
    unfold edit.splice_loop1.body
    try dsimp only
    split
    next hlt =>
      have hklt : k.val < repl.val.length := by scalar_tac
      step as ⟨ b, hb ⟩
      step as ⟨ cur1, hcur1 ⟩
      step as ⟨ k1, hk1 ⟩
      refine ⟨ by scalar_tac, ?_, ?_, by scalar_tac ⟩
      · simp [hcur1]; scalar_tac
      · rw [← heq, hcur1, hk1, List.append_assoc, List.singleton_append]
        congr 1
        rw [List.drop_eq_getElem_cons hklt, ← hb]
    next hge =>
      have hkeq : k.val = repl.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hkeq, List.drop_length, List.append_nil]
  · exact ⟨ hjl, hcap, rfl ⟩

theorem splice_loop2_spec (text : Slice U8) (out : alloc.vec.Vec U8) (len t : Usize)
    (hlen : len.val = text.val.length) (htl : t.val ≤ len.val)
    (hcap : out.val.length + (len.val - t.val) ≤ Usize.max) :
    edit.splice_loop2 text out len t ⦃ r => r.val = out.val ++ text.val.drop t.val ⦄ := by
  unfold edit.splice_loop2
  apply loop.spec_decr_nat
    (fun (st : alloc.vec.Vec U8 × Usize) => len.val - st.2.val)
    (fun (st : alloc.vec.Vec U8 × Usize) =>
      st.2.val ≤ len.val ∧ st.1.val.length + (len.val - st.2.val) ≤ Usize.max ∧
      st.1.val ++ text.val.drop st.2.val = out.val ++ text.val.drop t.val)
  · intro ⟨ cur, k ⟩ ⟨ hkl, hcap', heq ⟩
    simp only at hkl hcap' heq
    unfold edit.splice_loop2.body
    try dsimp only
    split
    next hlt =>
      have hklt : k.val < text.val.length := by scalar_tac
      step as ⟨ b, hb ⟩
      step as ⟨ cur1, hcur1 ⟩
      step as ⟨ k1, hk1 ⟩
      refine ⟨ by scalar_tac, ?_, ?_, by scalar_tac ⟩
      · simp [hcur1]; scalar_tac
      · rw [← heq, hcur1, hk1, List.append_assoc, List.singleton_append]
        congr 1
        rw [List.drop_eq_getElem_cons hklt, ← hb]
    next hge =>
      have hkeq : k.val = text.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hkeq, List.drop_length, List.append_nil]
  · exact ⟨ htl, hcap, rfl ⟩

private theorem splice_body_spec (text : Slice U8) (start «end» : Usize)
    (replacement : Slice U8) (out : alloc.vec.Vec U8)
    (ho : out.val.length < Usize.max / 8)
    (ht : text.val.length < Usize.max / 8)
    (hr : replacement.val.length < Usize.max / 8)
    (s e : Usize)
    (hsv : s.val = min start.val text.val.length)
    (hev : e.val = max s.val (min «end».val text.val.length)) :
    (do
      let out1 ← edit.splice_loop0 text out s 0#usize
      let out2 ← edit.splice_loop1 replacement out1 0#usize
      edit.splice_loop2 text out2 (Slice.len text) e) ⦃ r =>
        r.val = out.val ++ spliceSpec text.val start.val «end».val replacement.val ⦄ := by
  have hmax := usize_max_ge
  have hsle : s.val ≤ text.val.length := by omega
  have hele : e.val ≤ text.val.length := by omega
  step with splice_loop0_spec text out s 0#usize (by scalar_tac) hsle (by scalar_tac) as ⟨ out1, hout1 ⟩
  have hout1_len : out1.val.length = out.val.length + s.val := by
    simp [hout1]; omega
  step with splice_loop1_spec replacement out1 0#usize (by scalar_tac) (by scalar_tac) as ⟨ out2, hout2 ⟩
  have hout2_len : out2.val.length = out.val.length + s.val + replacement.val.length := by
    simp [hout2, hout1_len]
  step with splice_loop2_spec text out2 (Slice.len text) e (by scalar_tac) (by scalar_tac)
    (by scalar_tac) as ⟨ out3, hout3 ⟩
  rw [hout3, hout2, hout1]
  unfold spliceSpec
  simp only [Nat.sub_zero, List.drop_zero, hsv, hev, List.append_assoc]

/-- `splice` is total and appends `spliceSpec text start end replacement` to `out`
when `roomy` holds (`EDIT-6`). -/
theorem splice_spec (text : Slice U8) (start «end» : Usize)
    (replacement : Slice U8) (out : alloc.vec.Vec U8) :
    edit.splice text start «end» replacement out ⦃ r =>
      if out.val.length < Usize.max / 8 ∧ text.val.length < Usize.max / 8 ∧
         replacement.val.length < Usize.max / 8
      then r.val = out.val ++ spliceSpec text.val start.val «end».val replacement.val
      else r.val = out.val ⦄ := by
  unfold edit.splice
  dsimp only
  apply WP.spec_bind (roomy_spec (alloc.vec.Vec.len out) (Slice.len text) (Slice.len replacement))
  intro c hc
  subst hc
  have hlo : (alloc.vec.Vec.len out).val = out.val.length := by scalar_tac
  have hlt : (Slice.len text).val = text.val.length := by scalar_tac
  have hlr : (Slice.len replacement).val = replacement.val.length := by scalar_tac
  by_cases h : out.val.length < Usize.max / 8 ∧ text.val.length < Usize.max / 8 ∧
      replacement.val.length < Usize.max / 8
  · have hdec : (alloc.vec.Vec.len out).val < Usize.max / 8 ∧ (Slice.len text).val < Usize.max / 8 ∧
        (Slice.len replacement).val < Usize.max / 8 := by omega
    simp only [hdec, and_self, decide_true, ↓reduceIte]
    apply WP.spec_mono (P₀ := fun r =>
      r.val = out.val ++ spliceSpec text.val start.val «end».val replacement.val)
    · split <;> simp only [bind_ok] <;> split <;> simp only [bind_ok] <;>
        split <;> simp only [bind_ok] <;>
        exact splice_body_spec text start «end» replacement out h.1 h.2.1 h.2.2 _ _
          (by scalar_tac) (by scalar_tac)
    · intro r hr
      simp only [h]
      exact hr
  · have hdec : ¬ ((alloc.vec.Vec.len out).val < Usize.max / 8 ∧ (Slice.len text).val < Usize.max / 8 ∧
        (Slice.len replacement).val < Usize.max / 8) := by omega
    simp only [hdec, decide_false, Bool.false_eq_true, ↓reduceIte, WP.spec_ok]
    split_ifs

/-- `HIST-3`: splicing the removed slice `text[s..e]` back over `s..s + repl.length`
in the post-edit text restores `text` byte for byte. -/
theorem splice_undo_inverse (text repl : List U8) (s e : Nat)
    (hse : s ≤ e) (hel : e ≤ text.length) :
    spliceSpec (spliceSpec text s e repl) s (s + repl.length) ((text.drop s).take (e - s)) =
      text := by
  unfold spliceSpec
  have h1 : min s text.length = s := Nat.min_eq_left (by omega)
  have h2 : min e text.length = e := Nat.min_eq_left hel
  have h3 : max s e = e := Nat.max_eq_right hse
  simp only [h1, h2, h3]
  set after := text.take s ++ repl ++ text.drop e
  have halen : after.length = s + repl.length + (text.length - e) := by
    simp [after, List.length_take, List.length_drop]; omega
  have h4 : min s after.length = s := Nat.min_eq_left (by omega)
  have h5 : min (s + repl.length) after.length = s + repl.length := Nat.min_eq_left (by omega)
  have h6 : max s (s + repl.length) = s + repl.length := Nat.max_eq_right (by omega)
  simp only [h4, h5, h6]
  have htake : after.take s = text.take s := by
    rw [show after = text.take s ++ (repl ++ text.drop e) by simp [after, List.append_assoc]]
    rw [List.take_append_of_le_length (by simp [List.length_take]; omega)]
    rw [List.take_take, Nat.min_self]
  have hdrop : after.drop (s + repl.length) = text.drop e := by
    have hlen1 : (text.take s ++ repl).length = s + repl.length := by
      simp [List.length_take]; omega
    rw [show after = (text.take s ++ repl) ++ text.drop e from rfl]
    rw [List.drop_append, hlen1, Nat.sub_self, List.drop_zero,
      List.drop_eq_nil_of_le (by omega), List.nil_append]
  rw [htake, hdrop]
  have hmid : text.take s ++ (text.drop s).take (e - s) = text.take e := by
    rw [← List.take_append_drop s (text.take e), List.take_take, Nat.min_eq_left hse,
      List.drop_take]
  rw [hmid, List.take_append_drop]

/-- `EDIT-7` (single edit): every byte `p` outside `s..e` sits unchanged at
`mapSpec p s e (s + repl.length)` after `spliceSpec`. -/
theorem splice_preserves_byte (text repl : List U8) (s e p : Nat)
    (hse : s ≤ e) (hel : e ≤ text.length) (hp : p < text.length)
    (hout : p < s ∨ e ≤ p)
    (hfit : s + repl.length + (p - e) ≤ Usize.max) :
    let after := spliceSpec text s e repl
    let q := mapSpec p s e (s + repl.length)
    ∃ hq : q < after.length, after[q]'hq = text[p]'hp := by
  have ha_eq : spliceSpec text s e repl = text.take s ++ repl ++ text.drop e := by
    simp [spliceSpec, Nat.min_eq_left (by omega : s ≤ text.length),
      Nat.min_eq_left hel, Nat.max_eq_right hse]
  have halen : (spliceSpec text s e repl).length = s + repl.length + (text.length - e) := by
    rw [ha_eq]; simp [List.length_take, List.length_drop]; omega
  rcases hout with hlt | hge
  · have hq : mapSpec p s e (s + repl.length) = p := by simp [mapSpec, hlt]
    refine ⟨ by omega, ?_ ⟩
    have h1 : (spliceSpec text s e repl)[mapSpec p s e (s + repl.length)]'(by omega) =
        (text.take s ++ repl ++ text.drop e)[p]'(by rw [← ha_eq]; omega) := by
      simp only [hq, ha_eq]
    rw [h1, List.getElem_append_left (by simp [List.length_take]; omega),
      List.getElem_append_left (by simp [List.length_take]; omega), List.getElem_take]
  · have hq : mapSpec p s e (s + repl.length) = s + repl.length + (p - e) := by
      simp [mapSpec, show ¬ p < s by omega, hge, Nat.min_eq_left hfit]
    refine ⟨ by omega, ?_ ⟩
    have hlen1 : (text.take s ++ repl).length = s + repl.length := by
      simp [List.length_take]; omega
    have h1 : (spliceSpec text s e repl)[mapSpec p s e (s + repl.length)]'(by omega) =
        (text.take s ++ repl ++ text.drop e)[s + repl.length + (p - e)]'(by rw [← ha_eq]; omega) := by
      simp only [hq, ha_eq]
    rw [h1, List.getElem_append_right (by omega)]
    simp only [hlen1, Nat.add_sub_cancel_left, List.getElem_drop]
    congr 1
    omega

/-! ## Step 3: `apply_batch` total spec, `EDIT-6`, and `EDIT-7` -/

theorem sum_span_lens_loop_spec (spans : Slice (Usize × Usize)) (n total i : Usize)
    (hin : i.val ≤ n.val) (hnl : n.val ≤ spans.val.length)
    (htot : total.val = sumSpanLensSpec spans.val i.val) :
    edit.sum_span_lens_loop spans n total i ⦃ r => r.val = sumSpanLensSpec spans.val n.val ⦄ := by
  unfold edit.sum_span_lens_loop
  apply loop.spec_decr_nat
    (fun (st : Usize × Usize) => n.val - st.2.val)
    (fun (st : Usize × Usize) =>
      st.2.val ≤ n.val ∧ st.1.val = sumSpanLensSpec spans.val st.2.val)
  · intro ⟨ acc, j ⟩ ⟨ hjn, hacc ⟩
    simp only at hjn hacc
    unfold edit.sum_span_lens_loop.body
    try dsimp only
    split
    next hlt =>
      step as ⟨ sp0, sp1, hsp ⟩
      simp only [lift, bind_ok]
      step as ⟨ j1, hj1 ⟩
      refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
      have hjlt : j.val < spans.val.length := by scalar_tac
      have htake : spans.val.take (j.val + 1) = spans.val.take j.val ++ [spans.val[j.val]'hjlt] :=
        List.take_succ_eq_append_getElem hjlt
      rw [hj1, sumSpanLensSpec, htake, List.foldl_append, List.foldl_cons, List.foldl_nil]
      rw [← sumSpanLensSpec, ← hacc, saturating_add_val]
      rw [← hsp]
    next hge =>
      have hjeq : j.val = n.val := by scalar_tac
      simp only [WP.spec_ok]
      rw [hacc, hjeq]
  · exact ⟨ hin, htot ⟩

theorem sum_span_lens_spec (spans : Slice (Usize × Usize)) (n : Usize)
    (hnl : n.val ≤ spans.val.length) :
    edit.sum_span_lens spans n ⦃ r => r.val = sumSpanLensSpec spans.val n.val ⦄ := by
  unfold edit.sum_span_lens
  exact sum_span_lens_loop_spec spans n 0#usize 0#usize (by scalar_tac) hnl (by simp [sumSpanLensSpec])

theorem copy_bytes_spec (src : Slice U8) (dst : alloc.vec.Vec U8)
    (hcap : dst.val.length + src.val.length ≤ Usize.max) :
    edit.copy_bytes src dst ⦃ r => r.val = dst.val ++ src.val ⦄ := by
  unfold edit.copy_bytes edit.copy_bytes_loop
  apply loop.spec_decr_nat
    (fun (st : alloc.vec.Vec U8 × Usize) => src.val.length - st.2.val)
    (fun (st : alloc.vec.Vec U8 × Usize) =>
      st.2.val ≤ src.val.length ∧ st.1.val.length + (src.val.length - st.2.val) ≤ Usize.max ∧
      st.1.val ++ src.val.drop st.2.val = dst.val ++ src.val)
  · intro ⟨ cur, j ⟩ ⟨ hjl, hcap', heq ⟩
    simp only at hjl hcap' heq
    unfold edit.copy_bytes_loop.body
    try dsimp only
    split
    next hlt =>
      have hjlt : j.val < src.val.length := by scalar_tac
      step as ⟨ b, hb ⟩
      step as ⟨ cur1, hcur1 ⟩
      step as ⟨ j1, hj1 ⟩
      refine ⟨ by scalar_tac, ?_, ?_, by scalar_tac ⟩
      · simp [hcur1]; scalar_tac
      · rw [← heq, hcur1, hj1, List.append_assoc, List.singleton_append]
        congr 1
        rw [List.drop_eq_getElem_cons hjlt, ← hb]
    next hge =>
      have hjeq : j.val = src.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hjeq, List.drop_length, List.append_nil]
  · exact ⟨ by scalar_tac, by simpa using hcap, by simp ⟩

private theorem sumSpanLens_mono (spans : List (Usize × Usize)) (k : Nat) (hk : k < spans.length) :
    sumSpanLensSpec spans (k + 1) =
      min (sumSpanLensSpec spans k + (spans[k]'hk).2.val) Usize.max := by
  unfold sumSpanLensSpec
  rw [List.take_succ_eq_append_getElem hk, List.foldl_append, List.foldl_cons, List.foldl_nil]

private theorem payloadSlice_length_le (payload : List U8) (span : Usize × Usize) :
    (payloadSlice payload span).length ≤ span.2.val := by
  unfold payloadSlice
  simp only [List.length_take, List.length_drop]
  omega

private theorem spliceSpec_length_le (text repl : List U8) (s e : Nat) :
    (spliceSpec text s e repl).length ≤ text.length + repl.length := by
  unfold spliceSpec
  simp only [List.length_append, List.length_take, List.length_drop]
  omega

private theorem splice_payload_body_spec (cur : Slice U8) (start «end» : Usize)
    (payload : Slice U8) (span : Usize × Usize) (out : alloc.vec.Vec U8)
    (ho : out.val.length < Usize.max / 8)
    (hc : cur.val.length < Usize.max / 8)
    (hs : span.2.val < Usize.max / 8)
    (p0 p1 : Usize)
    (hp0v : p0.val = min span.1.val payload.val.length)
    (hp1v : p1.val = min (min (p0.val + span.2.val) Usize.max) payload.val.length) :
    (do
      let s ← core.slice.index.Slice.index (core.slice.index.SliceIndexRangeUsizeSlice Std.U8)
        payload { start := p0, «end» := p1 }
      edit.splice cur start «end» s out) ⦃ r =>
        r.val = out.val ++ spliceSpec cur.val start.val «end».val (payloadSlice payload.val span) ⦄ := by
  have hge := usize_max_ge
  have hp0le : p0.val ≤ payload.val.length := by omega
  have hp1le : p1.val ≤ payload.val.length := by omega
  have hle : p0.val ≤ p1.val := by scalar_tac
  step as ⟨ sl, hsl ⟩
  have hsl_eq : sl.val = payloadSlice payload.val span := by
    rw [hsl]; unfold List.slice payloadSlice; simp only [hp0v, hp1v]
  have hsl_len : sl.val.length < Usize.max / 8 := by
    rw [hsl_eq]; have := payloadSlice_length_le payload.val span; omega
  step with splice_spec cur start «end» sl out as ⟨ res, hres ⟩
  simp only [ho, hc, hsl_len, and_self, ↓reduceIte] at hres
  rw [hres, hsl_eq]

theorem splice_payload_slice_spec (cur : Slice U8) (start «end» : Usize)
    (payload : Slice U8) (span : Usize × Usize) (out : alloc.vec.Vec U8)
    (ho : out.val.length < Usize.max / 8)
    (hc : cur.val.length < Usize.max / 8)
    (hs : span.2.val < Usize.max / 8) :
    edit.splice_payload_slice cur start «end» payload span out ⦃ r =>
      r.val = out.val ++ spliceSpec cur.val start.val «end».val (payloadSlice payload.val span) ⦄ := by
  unfold edit.splice_payload_slice
  obtain ⟨ p_start, slen ⟩ := span
  change (do
    let p_start1 ← if p_start <= Slice.len payload then ok p_start else ok (Slice.len payload)
    let p_end_raw ← lift (core.num.Usize.saturating_add p_start1 slen)
    let p_end ← if p_end_raw <= Slice.len payload then ok p_end_raw else ok (Slice.len payload)
    let s ←
      core.slice.index.Slice.index (core.slice.index.SliceIndexRangeUsizeSlice Std.U8)
        payload { start := p_start1, «end» := p_end }
    edit.splice cur start «end» s out) ⦃ r =>
      r.val = out.val ++ spliceSpec cur.val start.val «end».val (payloadSlice payload.val (p_start, slen)) ⦄
  split <;> simp only [bind_ok, lift] <;> split <;> simp only [bind_ok] <;>
    exact splice_payload_body_spec cur start «end» payload (p_start, slen) out ho hc hs _ _
      (by scalar_tac)
      (by
        have := saturating_add_val p_start slen
        have := saturating_add_val (Slice.len payload) slen
        scalar_tac)

theorem apply_batch_loop_spec (ranges : Slice (Usize × Usize)) (payload : Slice U8)
    (spans : Slice (Usize × Usize)) (cur : alloc.vec.Vec U8) (k : Usize)
    (hkr : k.val ≤ ranges.val.length) (hks : k.val ≤ spans.val.length)
    (hadd : sumSpanLensSpec spans.val k.val < Usize.max / 8)
    (hroom : cur.val.length + sumSpanLensSpec spans.val k.val < Usize.max / 8) :
    edit.apply_batch_loop ranges payload spans cur k ⦃ r =>
      r.val = applyBackToFront cur.val ranges.val payload.val spans.val k.val ∧
      r.val.length ≤ cur.val.length + sumSpanLensSpec spans.val k.val ⦄ := by
  unfold edit.apply_batch_loop
  apply loop.spec_decr_nat
    (fun (st : alloc.vec.Vec U8 × Usize) => st.2.val)
    (fun (st : alloc.vec.Vec U8 × Usize) =>
      st.2.val ≤ ranges.val.length ∧ st.2.val ≤ spans.val.length ∧
      sumSpanLensSpec spans.val st.2.val < Usize.max / 8 ∧
      st.1.val.length + sumSpanLensSpec spans.val st.2.val ≤
        cur.val.length + sumSpanLensSpec spans.val k.val ∧
      applyBackToFront st.1.val ranges.val payload.val spans.val st.2.val =
        applyBackToFront cur.val ranges.val payload.val spans.val k.val)
  · intro ⟨ c, j ⟩ ⟨ hjr, hjs, hadd', hlen', heq ⟩
    simp only at hjr hjs hadd' hlen' heq
    unfold edit.apply_batch_loop.body
    try dsimp only
    split
    next hgt =>
      step as ⟨ j1, hj1 ⟩
      have hjsucc : j.val = j1.val + 1 := by scalar_tac
      step as ⟨ range, hr ⟩
      obtain ⟨ s, e ⟩ := range
      step as ⟨ sp, hsp ⟩
      have hj1_lt : j1.val < spans.val.length := by omega
      have hmono := sumSpanLens_mono spans.val j1.val hj1_lt
      have hge := usize_max_ge
      have hsum_split : sumSpanLensSpec spans.val j.val =
          sumSpanLensSpec spans.val j1.val + sp.2.val := by
        rw [hjsucc, hmono, ← hsp]
        by_cases hsat : sumSpanLensSpec spans.val j1.val + sp.2.val ≤ Usize.max
        · exact Nat.min_eq_left hsat
        · rw [hjsucc, hmono, ← hsp, Nat.min_eq_right (by omega)] at hadd'
          omega
      have hc_lt : c.val.length < Usize.max / 8 := by omega
      have hsp_lt : sp.2.val < Usize.max / 8 := by omega
      have hderef_lt : (alloc.vec.Vec.deref c).val.length < Usize.max / 8 := by
        simpa [alloc.vec.Vec.deref] using hc_lt
      have hnew_val : (alloc.vec.Vec.new U8).val = [] := rfl
      have hderef_val : (alloc.vec.Vec.deref c).val = c.val := by simp [alloc.vec.Vec.deref]
      step with splice_payload_slice_spec (alloc.vec.Vec.deref c) s e payload sp
        (alloc.vec.Vec.new U8) (by rw [hnew_val]; simp; omega) hderef_lt hsp_lt as ⟨ next, hnext ⟩
      have hnext' : next.val = spliceSpec c.val s.val e.val (payloadSlice payload.val sp) := by
        rw [hnext, hnew_val, hderef_val, List.nil_append]
      refine ⟨ by omega, by omega, by omega, ?_, ?_, by omega ⟩
      · have hnl : next.val.length ≤ c.val.length + sp.2.val := by
          rw [hnext']
          have h1 := spliceSpec_length_le c.val (payloadSlice payload.val sp) s.val e.val
          have h2 := payloadSlice_length_le payload.val sp
          omega
        omega
      · have hr_lt : j1.val < ranges.val.length := by omega
        have hr_get : ranges.val[j1.val]? = some (s, e) := by
          rw [List.getElem?_eq_getElem hr_lt, ← hr]
        have hs_get : spans.val[j1.val]? = some sp := by
          rw [List.getElem?_eq_getElem hj1_lt, ← hsp]
        rw [← heq, hjsucc]
        simp only [applyBackToFront, hr_get, hs_get, hnext']
    next hle =>
      have hj0 : j.val = 0 := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hj0]
      simp only [applyBackToFront]
      have hzero : sumSpanLensSpec spans.val j.val = 0 := by rw [hj0]; simp [sumSpanLensSpec]
      rw [hzero, Nat.add_zero] at hlen'
      exact ⟨ trivial, hlen' ⟩
  · exact ⟨ hkr, hks, hadd, Nat.le_refl _, rfl ⟩

private theorem apply_batch_body_spec (text : Slice U8) (ranges : Slice (Usize × Usize))
    (payload : Slice U8) (spans : Slice (Usize × Usize)) (out : alloc.vec.Vec U8)
    (n : Usize) (hnv : n.val = min ranges.val.length spans.val.length) :
    (do
      let added ← edit.sum_span_lens spans n
      let bound ← core.num.Usize.MAX >>> 3#i32
      let i2 := alloc.vec.Vec.len out
      if i2 >= bound then ok out
      else
        let i3 := Slice.len text
        if i3 >= bound then ok out
        else
          if added >= bound then ok out
          else
            let i4 := Slice.len text
            let i5 ← i4 + added
            if i5 >= bound then ok out
            else
              let cur ← edit.copy_bytes text (alloc.vec.Vec.new U8)
              let cur1 ← edit.apply_batch_loop ranges payload spans cur n
              let s := alloc.vec.Vec.deref cur1
              edit.copy_bytes s out) ⦃ r =>
      let m := min ranges.val.length spans.val.length
      let added := sumSpanLensSpec spans.val m
      if out.val.length < Usize.max / 8 ∧ text.val.length < Usize.max / 8 ∧
         added < Usize.max / 8 ∧ text.val.length + added < Usize.max / 8
      then r.val = out.val ++ applyBackToFront text.val ranges.val payload.val spans.val m
      else r.val = out.val ⦄ := by
  have hge := usize_max_ge
  step with sum_span_lens_spec spans n (by omega) as ⟨ added, hadded ⟩
  step as ⟨ bound, hbound ⟩
  case hy => rcases System.Platform.numBits_eq with h | h <;> simp [h]
  have hbv : bound.val = Usize.max / 8 := by simpa [Nat.shiftRight_eq_div_pow] using hbound
  split
  next ho_ge =>
    simp only [WP.spec_ok]
    have hfail : ¬ (out.val.length < Usize.max / 8 ∧ text.val.length < Usize.max / 8 ∧
        sumSpanLensSpec spans.val (min ranges.val.length spans.val.length) < Usize.max / 8 ∧
        text.val.length + sumSpanLensSpec spans.val (min ranges.val.length spans.val.length) <
          Usize.max / 8) := by scalar_tac
    simp only [hfail, ↓reduceIte]
  next ho_lt =>
    split
    next ht_ge =>
      simp only [WP.spec_ok]
      have hfail : ¬ (out.val.length < Usize.max / 8 ∧ text.val.length < Usize.max / 8 ∧
          sumSpanLensSpec spans.val (min ranges.val.length spans.val.length) < Usize.max / 8 ∧
          text.val.length + sumSpanLensSpec spans.val (min ranges.val.length spans.val.length) <
            Usize.max / 8) := by scalar_tac
      simp only [hfail, ↓reduceIte]
    next ht_lt =>
      split
      next ha_ge =>
        simp only [WP.spec_ok]
        have hfail : ¬ (out.val.length < Usize.max / 8 ∧ text.val.length < Usize.max / 8 ∧
            sumSpanLensSpec spans.val (min ranges.val.length spans.val.length) < Usize.max / 8 ∧
            text.val.length + sumSpanLensSpec spans.val (min ranges.val.length spans.val.length) <
              Usize.max / 8) := by rw [← hnv, ← hadded]; scalar_tac
        simp only [hfail, ↓reduceIte]
      next ha_lt =>
        step as ⟨ tot, htot ⟩
        split
        next htot_ge =>
          simp only [WP.spec_ok]
          have hfail : ¬ (out.val.length < Usize.max / 8 ∧ text.val.length < Usize.max / 8 ∧
              sumSpanLensSpec spans.val (min ranges.val.length spans.val.length) < Usize.max / 8 ∧
              text.val.length + sumSpanLensSpec spans.val (min ranges.val.length spans.val.length) <
                Usize.max / 8) := by rw [← hnv, ← hadded]; scalar_tac
          simp only [hfail, ↓reduceIte]
        next htot_lt =>
          have ho_b : out.val.length < Usize.max / 8 := by scalar_tac
          have ht_b : text.val.length < Usize.max / 8 := by scalar_tac
          have ha_b : added.val < Usize.max / 8 := by scalar_tac
          have htot_b : text.val.length + added.val < Usize.max / 8 := by scalar_tac
          have hnew_val : (alloc.vec.Vec.new U8).val = [] := rfl
          step with copy_bytes_spec text (alloc.vec.Vec.new U8)
            (by rw [hnew_val]; simp)
            as ⟨ cur, hcur ⟩
          have hcur_eq : cur.val = text.val := by rw [hcur, hnew_val, List.nil_append]
          step with apply_batch_loop_spec ranges payload spans cur n
            (by omega) (by omega) (by omega) (by rw [hcur_eq]; omega)
            as ⟨ cur1, hcur1, hcur1_len ⟩
          have hderef_c1 : (alloc.vec.Vec.deref cur1).val = cur1.val := by
            simp [alloc.vec.Vec.deref]
          step with copy_bytes_spec (alloc.vec.Vec.deref cur1) out
            (by rw [hderef_c1]; rw [hcur_eq] at hcur1_len; omega)
            as ⟨ res, hres ⟩
          have hok : out.val.length < Usize.max / 8 ∧ text.val.length < Usize.max / 8 ∧
              sumSpanLensSpec spans.val (min ranges.val.length spans.val.length) < Usize.max / 8 ∧
              text.val.length + sumSpanLensSpec spans.val (min ranges.val.length spans.val.length) <
                Usize.max / 8 := by rw [← hnv, ← hadded]; exact ⟨ ho_b, ht_b, ha_b, htot_b ⟩
          simp only [hok, and_self, ↓reduceIte]
          rw [hres, hderef_c1, hcur1, hcur_eq, hnv]

/-- `apply_batch` is total and appends `applyBackToFront text ranges payload spans n`
to `out` whenever the size guard passes (`EDIT-6`). -/
theorem apply_batch_spec (text : Slice U8) (ranges : Slice (Usize × Usize))
    (payload : Slice U8) (spans : Slice (Usize × Usize)) (out : alloc.vec.Vec U8) :
    edit.apply_batch text ranges payload spans out ⦃ r =>
      let n := min ranges.val.length spans.val.length
      let added := sumSpanLensSpec spans.val n
      if out.val.length < Usize.max / 8 ∧ text.val.length < Usize.max / 8 ∧
         added < Usize.max / 8 ∧ text.val.length + added < Usize.max / 8
      then r.val = out.val ++ applyBackToFront text.val ranges.val payload.val spans.val n
      else r.val = out.val ⦄ := by
  unfold edit.apply_batch
  dsimp only
  split <;> simp only [bind_ok] <;>
    apply apply_batch_body_spec text ranges payload spans out <;> scalar_tac

/-! ## Step 4: Back-to-front equals simultaneous replacement (`EDIT-6`) and byte preservation (`EDIT-7`) -/

/-- `EDIT-6`: on a validated batch (`BatchOk text.length ranges`, `ranges.length = spans.length`),
back-to-front application produces the exact simultaneous replacement
`text[..s0] ++ x0 ++ text[e0..s1] ++ x1 ++ ... ++ text[e(n-1)..]`. -/
theorem apply_batch_eq_simultaneous (text payload : List U8)
    (ranges spans : List (Usize × Usize))
    (hlen : ranges.length = spans.length)
    (hok : BatchOk text.length ranges) :
    applyBackToFront text ranges payload spans ranges.length =
      applySimultaneous text 0 ranges spans payload := by
  suffices ∀ (n : Nat) (t : List U8) (rs sps : List (Usize × Usize)),
      rs.length = n → sps.length = n → BatchOk t.length rs →
      applyBackToFront t rs payload sps n = applySimultaneous t 0 rs sps payload by
    exact this ranges.length text ranges spans rfl hlen.symm hok
  intro n
  induction n with
  | zero =>
      intro t rs sps hrs hsps _
      have hr0 : rs = [] := List.eq_nil_of_length_eq_zero hrs
      have hs0 : sps = [] := List.eq_nil_of_length_eq_zero hsps
      subst hr0 hs0
      simp [applyBackToFront, applySimultaneous]
  | succ k ih =>
      intro t rs sps hrs hsps hok'
      obtain ⟨ rs_init, r_last, hrs_eq ⟩ := List.eq_nil_or_concat rs |>.resolve_left
        (by intro h; simp [h] at hrs)
      obtain ⟨ sp_init, sp_last, hsps_eq ⟩ := List.eq_nil_or_concat sps |>.resolve_left
        (by intro h; simp [h] at hsps)
      rw [List.concat_eq_append] at hrs_eq hsps_eq
      subst hrs_eq hsps_eq
      have hrlen : rs_init.length = k := by simpa using hrs
      have hslen : sp_init.length = k := by simpa using hsps
      have hlast_ib : InBounds t.length r_last := hok'.1 r_last (by simp)
      obtain ⟨ hlast_wf, hlast_le ⟩ := hlast_ib
      have hlast_get : (rs_init ++ [r_last])[k]? = some r_last := by
        rw [List.getElem?_eq_getElem (by simp [hrlen]),
          List.getElem_append_right (by omega)]
        simp [hrlen]
      have hslast_get : (sp_init ++ [sp_last])[k]? = some sp_last := by
        rw [List.getElem?_eq_getElem (by simp [hslen]),
          List.getElem_append_right (by omega)]
        simp [hslen]
      simp only [applyBackToFront, hlast_get, hslast_get]
      set tail := payloadSlice payload sp_last ++ t.drop r_last.2.val
      have hafter : spliceSpec t r_last.1.val r_last.2.val (payloadSlice payload sp_last) =
          t.take r_last.1.val ++ tail := by
        unfold spliceSpec
        have h1 : min r_last.1.val t.length = r_last.1.val := Nat.min_eq_left (by omega)
        have h2 : min r_last.2.val t.length = r_last.2.val := Nat.min_eq_left hlast_le
        have h3 : max r_last.1.val r_last.2.val = r_last.2.val := Nat.max_eq_right hlast_wf
        simp only [h1, h2, h3, tail, List.append_assoc]
      rw [hafter]
      have hinit_ok : BatchOk (t.take r_last.1.val).length rs_init := by
        have htlen : (t.take r_last.1.val).length = r_last.1.val := by
          simp [List.length_take]; omega
        rw [htlen]
        constructor
        · intro r hr
          obtain ⟨ idx, hidx, hget ⟩ := List.mem_iff_getElem.mp hr
          have hmem : r ∈ rs_init ++ [r_last] := List.mem_append_left _ hr
          obtain ⟨ hib_wf, _ ⟩ := hok'.1 r hmem
          have hle : r.2.val ≤ r_last.1.val := by
            have : ∀ j (hj : j < k), (rs_init[j]'(by omega)).2.val ≤ r_last.1.val := by
              intro j hj
              induction hdiff : k - 1 - j generalizing j with
              | zero =>
                  have hjeq : j = k - 1 := by omega
                  have hdis := hok'.2 j (by simp [hrlen]; omega)
                  have hg1 : (rs_init ++ [r_last])[j]'(by simp [hrlen]; omega) = rs_init[j]'(by omega) :=
                    List.getElem_append_left (by omega)
                  have hg2 : (rs_init ++ [r_last])[j + 1]'(by simp [hrlen]; omega) = r_last := by
                    rw [List.getElem_append_right (by omega)]; simp [hrlen, hjeq]
                  rw [hg1, hg2] at hdis; exact hdis.2
              | succ d ihd =>
                  have hnext := ihd (j + 1) (by omega) (by omega)
                  have hdis := hok'.2 j (by simp [hrlen]; omega)
                  have hg1 : (rs_init ++ [r_last])[j]'(by simp [hrlen]; omega) = rs_init[j]'(by omega) :=
                    List.getElem_append_left (by omega)
                  have hg2 : (rs_init ++ [r_last])[j + 1]'(by simp [hrlen]; omega) =
                      rs_init[j + 1]'(by omega) := List.getElem_append_left (by omega)
                  rw [hg1, hg2] at hdis
                  have hdis2 := hdis.2
                  obtain ⟨ hib2_wf, _ ⟩ := hok'.1 (rs_init[j + 1]'(by omega))
                    (List.mem_append_left _ (List.getElem_mem (by omega)))
                  omega
            rw [← hget]; exact this idx (by omega)
          exact ⟨ hib_wf, hle ⟩
        · intro i hi
          have hdis := hok'.2 i (by simp [hrlen]; omega)
          have hg1 : (rs_init ++ [r_last])[i]'(by simp [hrlen]; omega) = rs_init[i]'(by omega) :=
            List.getElem_append_left (by omega)
          have hg2 : (rs_init ++ [r_last])[i + 1]'(by simp [hrlen]; omega) =
              rs_init[i + 1]'(by omega) := List.getElem_append_left (by omega)
          rw [hg1, hg2] at hdis; exact hdis
      have hcomm : ∀ (m : Nat) (pref : List U8) (hm_le : m ≤ k),
          (∀ j (hj : j < m), (rs_init[j]'(by omega)).2.val ≤ pref.length) →
          applyBackToFront (pref ++ tail) (rs_init ++ [r_last]) payload (sp_init ++ [sp_last]) m =
            applyBackToFront pref rs_init payload sp_init m ++ tail := by
        intro m
        induction m with
        | zero => intro pref _ _; simp [applyBackToFront]
        | succ m' ihm =>
            intro pref hm hbound
            have hg1 : (rs_init ++ [r_last])[m']? = some (rs_init[m']'(by omega)) := by
              rw [List.getElem?_eq_getElem (by simp [hrlen]; omega),
                List.getElem_append_left (by omega)]
            have hg2 : rs_init[m']? = some (rs_init[m']'(by omega)) :=
              List.getElem?_eq_getElem (by omega)
            have hs1 : (sp_init ++ [sp_last])[m']? = some (sp_init[m']'(by omega)) := by
              rw [List.getElem?_eq_getElem (by simp [hslen]; omega),
                List.getElem_append_left (by omega)]
            have hs2 : sp_init[m']? = some (sp_init[m']'(by omega)) :=
              List.getElem?_eq_getElem (by omega)
            simp only [applyBackToFront, hg1, hg2, hs1, hs2]
            set rm := rs_init[m']'(by omega)
            set spm := sp_init[m']'(by omega)
            have hrm_le : rm.2.val ≤ pref.length := hbound m' (by omega)
            have hrm_wf : rm.1.val ≤ rm.2.val :=
              (hinit_ok.1 rm (List.getElem_mem (by omega))).1
            have hspl : spliceSpec (pref ++ tail) rm.1.val rm.2.val (payloadSlice payload spm) =
                spliceSpec pref rm.1.val rm.2.val (payloadSlice payload spm) ++ tail := by
              unfold spliceSpec
              have ha1 : min rm.1.val (pref ++ tail).length = rm.1.val := by simp; omega
              have ha2 : min rm.2.val (pref ++ tail).length = rm.2.val := by simp; omega
              have hb1 : min rm.1.val pref.length = rm.1.val := by omega
              have hb2 : min rm.2.val pref.length = rm.2.val := by omega
              have hmax : max rm.1.val rm.2.val = rm.2.val := Nat.max_eq_right hrm_wf
              simp only [ha1, ha2, hb1, hb2, hmax,
                List.take_append_of_le_length (by omega : rm.1.val ≤ pref.length),
                List.drop_append_of_le_length hrm_le, List.append_assoc]
            rw [hspl]
            apply ihm _ (by omega)
            intro j hj
            have hdis : (rs_init[j]'(by omega)).2.val ≤ rm.1.val := by
              have hchain : ∀ d (hd : j + d < m'),
                  (rs_init[j]'(by omega)).2.val ≤ (rs_init[j + d + 1]'(by omega)).1.val := by
                intro d
                induction d with
                | zero => intro hd; exact (hinit_ok.2 j (by omega)).2
                | succ d' ihd' =>
                    intro hd
                    have h1 := ihd' (by omega)
                    have h2 := (hinit_ok.2 (j + d' + 1) (by omega)).2
                    have h3 := (hinit_ok.1 (rs_init[j + d' + 1]'(by omega))
                      (List.getElem_mem (by omega))).1
                    have hidx_assoc : j + (d' + 1) + 1 = j + d' + 1 + 1 := by omega
                    simp only [hidx_assoc]
                    omega
              have := hchain (m' - 1 - j) (by omega)
              have hidx_eq : j + (m' - 1 - j) + 1 = m' := by omega
              simpa [hidx_eq, rm] using this
            have hnewlen : (spliceSpec pref rm.1.val rm.2.val (payloadSlice payload spm)).length ≥
                rm.1.val := by
              unfold spliceSpec
              simp only [List.length_append, List.length_take]
              omega
            omega
      rw [hcomm k (t.take r_last.1.val) (Nat.le_refl k)
        (fun j hj => (hinit_ok.1 (rs_init[j]'(by omega)) (List.getElem_mem (by omega))).2)]
      rw [ih (t.take r_last.1.val) rs_init sp_init hrlen hslen hinit_ok]
      have hsim : ∀ (cursor : Nat) (rs1 sps1 : List (Usize × Usize)),
          rs1.length = sps1.length →
          cursor ≤ r_last.1.val →
          (∀ r ∈ rs1, cursor ≤ r.1.val ∧ r.1.val ≤ r.2.val ∧ r.2.val ≤ r_last.1.val) →
          (∀ i (h : i + 1 < rs1.length), rs1[i].2.val ≤ rs1[i + 1].1.val) →
          applySimultaneous (t.take r_last.1.val) cursor rs1 sps1 payload ++ tail =
            applySimultaneous t cursor (rs1 ++ [r_last]) (sps1 ++ [sp_last]) payload := by
        intro cursor rs1
        induction rs1 generalizing cursor with
        | nil =>
            intro sps1 hsl hcur _ _
            have hs0 : sps1 = [] := List.eq_nil_of_length_eq_zero hsl.symm
            subst hs0
            simp only [List.nil_append, applySimultaneous, tail, List.append_assoc]
            congr 1
            rw [List.drop_take]
        | cons r rest ihr =>
            intro sps1 hsl hcur hmem hord
            cases sps1 with
            | nil => simp at hsl
            | cons sp sps' =>
                have hr := hmem r (by simp)
                have hpref : ((t.take r_last.1.val).drop cursor).take (r.1.val - cursor) =
                    (t.drop cursor).take (r.1.val - cursor) := by
                  rw [List.drop_take, List.take_take, Nat.min_eq_left (by omega)]
                simp only [List.cons_append, applySimultaneous, hpref, List.append_assoc]
                congr 2
                apply ihr r.2.val sps' (by simpa using hsl) (by omega)
                · intro r' hr'
                  have hm' := hmem r' (List.mem_cons_of_mem r hr')
                  obtain ⟨ idx, hidx, hget ⟩ := List.mem_iff_getElem.mp hr'
                  have hle : r.2.val ≤ r'.1.val := by
                    clear ihr hpref hr hm' hr'
                    induction idx generalizing r' with
                    | zero =>
                        have h0 := hord 0 (by simp; omega)
                        simp only [List.getElem_cons_zero, List.getElem_cons_succ] at h0
                        rw [← hget]; exact h0
                    | succ j ihj =>
                        have hprev := ihj rest[j] (by omega) rfl
                        have hj := hord (j + 1) (by simp; omega)
                        simp only [List.getElem_cons_succ] at hj
                        have hwf := hmem rest[j] (List.mem_cons_of_mem r (List.getElem_mem (by omega)))
                        rw [← hget]; omega
                  exact ⟨ hle, hm'.2.1, hm'.2.2 ⟩
                · intro i hi
                  have := hord (i + 1) (by simp; omega)
                  simpa using this
      exact hsim 0 rs_init sp_init (by omega) (Nat.zero_le _)
        (fun r hr => by
          obtain ⟨ h1, h2 ⟩ := hinit_ok.1 r hr
          have htlen : (t.take r_last.1.val).length = r_last.1.val := by
            simp [List.length_take]; omega
          exact ⟨ Nat.zero_le _, h1, by omega ⟩)
        (fun i hi => (hinit_ok.2 i hi).2)

/-- `EDIT-7`: on a validated batch whose replacements all fit inside `payload`
and do not saturate `Usize`, every byte `p` outside all replaced ranges sits
unchanged at `mapThroughEditsSpec p journal` after `applyBackToFront`. -/
theorem apply_batch_preserves_bytes (text payload : List U8)
    (ranges spans : List (Usize × Usize)) (replLens : List Usize) (p : Nat)
    (hlen : ranges.length = spans.length)
    (hllen : replLens.length = ranges.length)
    (hpay : payload.length ≤ Usize.max)
    (hsp_fit : ∀ i (hi : i < spans.length),
      (spans[i]'hi).1.val + (spans[i]'hi).2.val ≤ payload.length ∧
      (replLens[i]'(by omega)).val = (spans[i]'hi).2.val)
    (hok : BatchOk text.length ranges)
    (hcap : text.length + sumSpanLensSpec spans ranges.length ≤ Usize.max)
    (hp : p < text.length)
    (hout : ∀ r ∈ ranges, p < r.1.val ∨ r.2.val ≤ p) :
    let after := applyBackToFront text ranges payload spans ranges.length
    let journal := journalBatchSpec ranges replLens ranges.length
    let q := journal.foldl (fun a e => mapSpec a e.1.val e.2.1.val e.2.2.val) p
    ∃ hq : q < after.length, after[q]'hq = text[p]'hp := by
  intro after journal q
  have htake_back : ∀ (m : Nat) (t : List U8) (rs sps : List (Usize × Usize)),
      m ≤ rs.length → m ≤ sps.length →
      applyBackToFront t (rs.take m) payload (sps.take m) m =
        applyBackToFront t rs payload sps m := by
    intro m
    induction m with
    | zero => intro _ _ _ _ _; simp [applyBackToFront]
    | succ m' ih =>
        intro t rs sps hr hs
        have hg1 : (rs.take (m' + 1))[m']? = some (rs[m']'(by omega)) := by
          rw [List.getElem?_eq_getElem (by simp; omega), List.getElem_take]
        have hg2 : rs[m']? = some (rs[m']'(by omega)) := List.getElem?_eq_getElem (by omega)
        have hs1 : (sps.take (m' + 1))[m']? = some (sps[m']'(by omega)) := by
          rw [List.getElem?_eq_getElem (by simp; omega), List.getElem_take]
        have hs2 : sps[m']? = some (sps[m']'(by omega)) := List.getElem?_eq_getElem (by omega)
        simp only [applyBackToFront, hg1, hg2, hs1, hs2]
        have hr' : (rs.take (m' + 1)).take m' = rs.take m' := by
          rw [List.take_take, Nat.min_eq_left (by omega)]
        have hs' : (sps.take (m' + 1)).take m' = sps.take m' := by
          rw [List.take_take, Nat.min_eq_left (by omega)]
        rw [← ih _ (rs.take (m' + 1)) (sps.take (m' + 1)) (by simp; omega) (by simp; omega),
          hr', hs', ih _ rs sps (by omega) (by omega)]
  have htake_jrn : ∀ (m : Nat) (rs : List (Usize × Usize)) (rls : List Usize),
      m ≤ rs.length → m ≤ rls.length →
      journalBatchSpec (rs.take m) (rls.take m) m = journalBatchSpec rs rls m := by
    intro m
    induction m with
    | zero => intro _ _ _ _; simp [journalBatchSpec]
    | succ m' ih =>
        intro rs rls hr hl
        have hg1 : (rs.take (m' + 1))[m']? = some (rs[m']'(by omega)) := by
          rw [List.getElem?_eq_getElem (by simp; omega), List.getElem_take]
        have hg2 : rs[m']? = some (rs[m']'(by omega)) := List.getElem?_eq_getElem (by omega)
        have hl1 : (rls.take (m' + 1))[m']? = some (rls[m']'(by omega)) := by
          rw [List.getElem?_eq_getElem (by simp; omega), List.getElem_take]
        have hl2 : rls[m']? = some (rls[m']'(by omega)) := List.getElem?_eq_getElem (by omega)
        simp only [journalBatchSpec, hg1, hg2, hl1, hl2]
        congr 1
        have hr' : (rs.take (m' + 1)).take m' = rs.take m' := by
          rw [List.take_take, Nat.min_eq_left (by omega)]
        have hl' : (rls.take (m' + 1)).take m' = rls.take m' := by
          rw [List.take_take, Nat.min_eq_left (by omega)]
        rw [← ih (rs.take (m' + 1)) (rls.take (m' + 1)) (by simp; omega) (by simp; omega),
          hr', hl', ih rs rls (by omega) (by omega)]
  suffices ∀ (k : Nat) (t : List U8) (rs sps : List (Usize × Usize)) (rls : List Usize) (pos : Nat)
      (hpos : pos < t.length) (hrs : rs.length = k) (hsps : sps.length = k) (hrls : rls.length = k),
      (∀ i (hi : i < k),
        (sps[i]'(by omega)).1.val + (sps[i]'(by omega)).2.val ≤ payload.length ∧
        (rls[i]'(by omega)).val = (sps[i]'(by omega)).2.val) →
      BatchOk t.length rs →
      t.length + sumSpanLensSpec sps k ≤ Usize.max →
      (∀ r ∈ rs, pos < r.1.val ∨ r.2.val ≤ pos) →
      let aft := applyBackToFront t rs payload sps k
      let jrn := journalBatchSpec rs rls k
      let pos' := jrn.foldl (fun a e => mapSpec a e.1.val e.2.1.val e.2.2.val) pos
      ∃ hpos' : pos' < aft.length, aft[pos']'hpos' = t[pos]'hpos by
    exact this ranges.length text ranges spans replLens p hp rfl hlen.symm hllen
      (fun i hi => hsp_fit i (by omega)) hok hcap hout
  intro k
  induction k with
  | zero =>
      intro t rs sps rls pos hpos _ _ _ _ _ _ _
      exact ⟨ hpos, rfl ⟩
  | succ m ih =>
      intro t rs sps rls pos hpos hrs hsps hrls hfit hok' hcap' hout'
      have hrm : m < rs.length := by omega
      have hsm : m < sps.length := by omega
      have hlm : m < rls.length := by omega
      set rm := rs[m]'hrm
      set spm := sps[m]'hsm
      set rlm := rls[m]'hlm
      have hr_get : rs[m]? = some rm := List.getElem?_eq_getElem hrm
      have hs_get : sps[m]? = some spm := List.getElem?_eq_getElem hsm
      have hl_get : rls[m]? = some rlm := List.getElem?_eq_getElem hlm
      have hrm_ib : InBounds t.length rm := hok'.1 rm (List.getElem_mem hrm)
      obtain ⟨ hrm_wf, hrm_le ⟩ := hrm_ib
      have hsp_sum : spm.1.val + spm.2.val ≤ payload.length := (hfit m (by omega)).1
      have hsp_len : rlm.val = spm.2.val := (hfit m (by omega)).2
      have hps_len : (payloadSlice payload spm).length = spm.2.val := by
        unfold payloadSlice
        have h1 : min spm.1.val payload.length = spm.1.val := by omega
        have h2 : min (spm.1.val + spm.2.val) Usize.max = spm.1.val + spm.2.val := by omega
        have h3 : min (spm.1.val + spm.2.val) payload.length = spm.1.val + spm.2.val := by omega
        simp only [h1, h2, h3, List.length_take, List.length_drop]
        omega
      have hmono : sumSpanLensSpec sps (m + 1) =
          min (sumSpanLensSpec sps m + spm.2.val) Usize.max := sumSpanLens_mono sps m hsm
      have hsum_no_sat : sumSpanLensSpec sps (m + 1) = sumSpanLensSpec sps m + spm.2.val := by
        by_cases hle : sumSpanLensSpec sps m + spm.2.val ≤ Usize.max
        · rw [hmono]; exact Nat.min_eq_left hle
        · rw [hmono, Nat.min_eq_right (by omega)] at hcap'
          omega
      have hsat_ne : (core.num.Usize.saturating_add rm.1 rlm).val = rm.1.val + spm.2.val := by
        rw [saturating_add_val, hsp_len]; omega
      have hstep_fit : rm.1.val + (payloadSlice payload spm).length + (pos - rm.2.val) ≤ Usize.max := by
        rw [hps_len]; omega
      have hpos_out_m : pos < rm.1.val ∨ rm.2.val ≤ pos := hout' rm (List.getElem_mem hrm)
      obtain ⟨ hpos1_lt, hpos1_eq ⟩ := splice_preserves_byte t (payloadSlice payload spm)
        rm.1.val rm.2.val pos hrm_wf hrm_le hpos hpos_out_m hstep_fit
      set t1 := spliceSpec t rm.1.val rm.2.val (payloadSlice payload spm)
      set pos1 := mapSpec pos rm.1.val rm.2.val (rm.1.val + (payloadSlice payload spm).length)
      have ht1_len : t1.length = rm.1.val + spm.2.val + (t.length - rm.2.val) := by
        unfold t1 spliceSpec
        have h1 : min rm.1.val t.length = rm.1.val := Nat.min_eq_left (by omega)
        have h2 : min rm.2.val t.length = rm.2.val := Nat.min_eq_left hrm_le
        have h3 : max rm.1.val rm.2.val = rm.2.val := Nat.max_eq_right hrm_wf
        simp only [h1, h2, h3, List.length_append, List.length_take, List.length_drop, hps_len]
      have hbefore : ∀ j (hj : j < m), (rs[j]'(by omega)).2.val ≤ rm.1.val := by
        intro j hj
        have hchain : ∀ d (hd : j + d < m),
            (rs[j]'(by omega)).2.val ≤ (rs[j + d + 1]'(by omega)).1.val := by
          intro d
          induction d with
          | zero => intro hd; exact (hok'.2 j (by omega)).2
          | succ d' ihd' =>
              intro hd
              have h1 := ihd' (by omega)
              have h2 := (hok'.2 (j + d' + 1) (by omega)).2
              have h3 := (hok'.1 (rs[j + d' + 1]'(by omega)) (List.getElem_mem (by omega))).1
              have hidx_assoc : j + (d' + 1) + 1 = j + d' + 1 + 1 := by omega
              simp only [hidx_assoc]
              omega
        have := hchain (m - 1 - j) (by omega)
        have hidx_eq : j + (m - 1 - j) + 1 = m := by omega
        simpa [hidx_eq, rm] using this
      have hok1 : BatchOk t1.length (rs.take m) := by
        constructor
        · intro r hr
          obtain ⟨ idx, hidx, hget ⟩ := List.mem_iff_getElem.mp hr
          have hidx' : idx < m := by simp [hrs] at hidx; exact hidx
          rw [List.getElem_take] at hget
          obtain ⟨ hib_wf, _ ⟩ := hok'.1 (rs[idx]'(by omega)) (List.getElem_mem (by omega))
          have hle := hbefore idx hidx'
          rw [← hget]; exact ⟨ hib_wf, by omega ⟩
        · intro i hi
          have hi' : i + 1 < m := by simp [hrs] at hi; exact hi
          simp only [List.getElem_take]
          exact hok'.2 i (by omega)
      have hout1 : ∀ r ∈ rs.take m, pos1 < r.1.val ∨ r.2.val ≤ pos1 := by
        intro r hr
        obtain ⟨ idx, hidx, hget ⟩ := List.mem_iff_getElem.mp hr
        have hidx' : idx < m := by simp [hrs] at hidx; exact hidx
        rw [List.getElem_take] at hget
        have hle := hbefore idx hidx'
        rcases hpos_out_m with hlt | hge
        · have hpeq : pos1 = pos := by simp [pos1, mapSpec, hlt]
          rw [hpeq]
          exact hout' r (List.mem_of_mem_take hr)
        · have hpeq : pos1 = rm.1.val + spm.2.val + (pos - rm.2.val) := by
            have hnotlt : ¬ pos < rm.1.val := by omega
            simp [pos1, mapSpec, hnotlt, hge, hps_len,
              Nat.min_eq_left (by omega : rm.1.val + spm.2.val + (pos - rm.2.val) ≤ Usize.max)]
          right; rw [← hget, hpeq]; omega
      have hsum_take : sumSpanLensSpec (sps.take m) m = sumSpanLensSpec sps m := by
        unfold sumSpanLensSpec; rw [List.take_take, Nat.min_self]
      have hcap1 : t1.length + sumSpanLensSpec (sps.take m) m ≤ Usize.max := by
        rw [hsum_take, ht1_len]; omega
      obtain ⟨ hfinal_lt, hfinal_eq ⟩ := ih t1 (rs.take m) (sps.take m) (rls.take m) pos1 hpos1_lt
        (by simp [hrs]) (by simp [hsps]) (by simp [hrls])
        (fun i hi => by simp only [List.getElem_take]; exact hfit i (by omega))
        hok1 hcap1 hout1
      have haft_eq : applyBackToFront t rs payload sps (m + 1) =
          applyBackToFront t1 (rs.take m) payload (sps.take m) m := by
        simp only [applyBackToFront, hr_get, hs_get]
        exact (htake_back m t1 rs sps (by omega) (by omega)).symm
      have hjrn_eq : (journalBatchSpec rs rls (m + 1)).foldl
          (fun a e => mapSpec a e.1.val e.2.1.val e.2.2.val) pos =
          (journalBatchSpec (rs.take m) (rls.take m) m).foldl
          (fun a e => mapSpec a e.1.val e.2.1.val e.2.2.val) pos1 := by
        simp only [journalBatchSpec, hr_get, hl_get, List.foldl_cons, hsat_ne]
        rw [htake_jrn m rs rls (by omega) (by omega)]
        simp only [pos1, hps_len]
      refine ⟨ by rw [haft_eq, hjrn_eq]; exact hfinal_lt, ?_ ⟩
      calc
        (applyBackToFront t rs payload sps (m + 1))[(journalBatchSpec rs rls (m + 1)).foldl
            (fun a e => mapSpec a e.1.val e.2.1.val e.2.2.val) pos]'(by rw [haft_eq, hjrn_eq]; exact hfinal_lt)
          = (applyBackToFront t1 (rs.take m) payload (sps.take m) m)[
              (journalBatchSpec (rs.take m) (rls.take m) m).foldl
                (fun a e => mapSpec a e.1.val e.2.1.val e.2.2.val) pos1]'hfinal_lt := by
            congr 1
        _ = t1[pos1]'hpos1_lt := hfinal_eq
        _ = t[pos]'hpos := hpos1_eq

end Strop.Kernel
