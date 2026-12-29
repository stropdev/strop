import Aeneas
import Extracted.StropKernel
import Kernel.Roomy

/-!
# Ring-0 bridge protocol machines (`#514`, `docs/specs/bridge.md`)

Machine-checked totality and safety theorems over the Aeneas translation of
`crates/strop-kernel/src/bridge.rs`:
- `BRIDGE-3`: symmetric handshake negotiation (`bridge_negotiate_spec`,
  `bridge_negotiate_symmetric`).
- `BRIDGE-5`, `BRIDGE-8`: windowed flow control, strictly monotonic frame
  sequence numbers, and cumulative acknowledgements (`bridge_can_send_spec`,
  `bridge_next_seq_spec`, `bridge_ack_release_spec`).
- `BRIDGE-6`, `BRIDGE-7`: frame fullness, header validation, interned row diff
  and atomic mirror application, grid round-trip equivalence, and fact
  round-trip equivalence (`bridge_frame_is_full_spec`,
  `bridge_validate_frame_header_spec`, `bridge_encode_row_diff_spec`,
  `bridge_apply_row_diff_spec`, `bridge_diff_apply_roundtrip`,
  `bridge_diff_facts_spec`, `bridge_apply_facts_spec`, `bridge_facts_roundtrip`).
- `BRIDGE-9`: single-outstanding monotonic clipboard read ticket
  (`clipboard_begin_read_spec`, `clipboard_accept_reply_spec`,
  `clipboard_abort_read_spec`, `clipboard_stale_reply_rejected`).
-/

namespace Strop.Kernel

open Aeneas Aeneas.Std Result strop_kernel

private theorem bridge_u64_MAX_val : (core.num.U64.MAX).val = U64.max := by
  simp [core.num.U64.MAX, U64.rMax, U64.max_eq]

private theorem bridge_sat_sub_val (a b : Usize) :
    (core.num.Usize.saturating_sub a b).val = a.val - b.val := by
  change (UScalar.saturating_sub a b).val = a.val - b.val
  simp only [UScalar.saturating_sub, UScalar.val]
  have ha : a.val < 2 ^ System.Platform.numBits := a.bv.isLt
  have hlt : a.val - b.val < 2 ^ System.Platform.numBits := by omega
  simpa using Nat.mod_eq_of_lt hlt

private theorem bridge_frame_cap_val : bridge.FRAME_CAP.val = 8 := by
  simp [bridge.FRAME_CAP]

private theorem bridge_byte_budget_val : bridge.BYTE_BUDGET.val = 32768 := by
  simp [bridge.BYTE_BUDGET]

/-! ## Pure specifications -/

def ackReleaseSpec (ack : Nat) (dropped bytes : Nat) : List bridge.InFlight → Nat × Nat
  | [] => (dropped, bytes)
  | entry :: rest =>
    if entry.seq.val ≤ ack then
      ackReleaseSpec ack (dropped + 1) (bytes - entry.bytes.val) rest
    else
      (dropped, bytes)

def encodeAllSpec (i : Nat) : List U64 → List (Nat × U64)
  | [] => []
  | r :: rest => (i, r) :: encodeAllSpec (i + 1) rest

def encodeChangedSpec (i : Nat) : List U64 → List U64 → List (Nat × U64)
  | b :: bs, n :: ns =>
    if b ≠ n then (i, n) :: encodeChangedSpec (i + 1) bs ns
    else encodeChangedSpec (i + 1) bs ns
  | _, _ => []

def updatesValidFrom (height : Nat) (prev : Option Nat) : List bridge.RowUpdate → Bool
  | [] => true
  | u :: rest =>
    if height ≤ u.row.val then false
    else match prev with
      | none => updatesValidFrom height (some u.row.val) rest
      | some p =>
        if u.row.val ≤ p then false
        else updatesValidFrom height (some u.row.val) rest

def patchListSpec (mirror : List U64) : List bridge.RowUpdate → List U64
  | [] => mirror
  | u :: rest =>
    let next := if u.row.val < mirror.length then mirror.set u.row.val u.id else mirror
    patchListSpec next rest

/-! ## `BRIDGE-3`: Handshake negotiation -/

/-- `bridge.negotiate` is total and implements `BRIDGE-3`. -/
theorem bridge_negotiate_spec (loc peer : bridge.HelloCaps) (mask : U64) :
    bridge.negotiate loc peer mask ⦃ r =>
      let p := min loc.protocol.val peer.protocol.val
      if p < loc.lowest.val ∨ p < peer.lowest.val then
        r = none
      else
        ∃ a : bridge.AgreedCaps, r = some a ∧
          a.protocol.val = p ∧
          a.cap_bits = (loc.cap_bits &&& peer.cap_bits) &&& mask ∧
          a.color_depth.val = max loc.color_depth.val peer.color_depth.val ⦄ := by
  unfold bridge.negotiate
  have hp :
      (if loc.protocol ≤ peer.protocol then ok loc.protocol else ok peer.protocol) ⦃ pr =>
        pr.val = min loc.protocol.val peer.protocol.val ⦄ := by
    split <;> simp only [WP.spec_ok] <;> scalar_tac
  step with hp as ⟨ pr, hpr ⟩
  split
  next hlt1 =>
    have hfail : min loc.protocol.val peer.protocol.val < loc.lowest.val ∨
        min loc.protocol.val peer.protocol.val < peer.lowest.val :=
      Or.inl (by rw [← hpr]; scalar_tac)
    simp only [WP.spec_ok, hfail, ↓reduceIte]
  next hge1 =>
    split
    next hlt2 =>
      have hfail : min loc.protocol.val peer.protocol.val < loc.lowest.val ∨
          min loc.protocol.val peer.protocol.val < peer.lowest.val :=
        Or.inr (by rw [← hpr]; scalar_tac)
      simp only [WP.spec_ok, hfail, ↓reduceIte]
    next hge2 =>
      have hok : ¬ (min loc.protocol.val peer.protocol.val < loc.lowest.val ∨
          min loc.protocol.val peer.protocol.val < peer.lowest.val) := by
        intro h; rcases h with h1 | h2 <;> (rw [← hpr] at *; scalar_tac)
      simp only [lift, bind_ok, hok, ↓reduceIte]
      split
      next hcd =>
        simp only [WP.spec_ok]
        exact ⟨ _, rfl, hpr, rfl, by scalar_tac ⟩
      next hcd =>
        simp only [WP.spec_ok]
        exact ⟨ _, rfl, hpr, rfl, by scalar_tac ⟩

/-- `BRIDGE-3`: handshake negotiation is symmetric — swapping `local` and
`peer` yields the exact same `Option AgreedCaps`. -/
theorem bridge_negotiate_symmetric (loc peer : bridge.HelloCaps) (mask : U64) :
    (do
      let a ← bridge.negotiate loc peer mask
      let b ← bridge.negotiate peer loc mask
      ok (a, b)) ⦃ r => r.1 = r.2 ⦄ := by
  step with bridge_negotiate_spec loc peer mask as ⟨ a, ha ⟩
  step with bridge_negotiate_spec peer loc mask as ⟨ b, hb ⟩
  have hmin : min loc.protocol.val peer.protocol.val = min peer.protocol.val loc.protocol.val :=
    Nat.min_comm _ _
  have hmax : max loc.color_depth.val peer.color_depth.val =
      max peer.color_depth.val loc.color_depth.val := Nat.max_comm _ _
  have hdisj :
      (min loc.protocol.val peer.protocol.val < loc.lowest.val ∨
        min loc.protocol.val peer.protocol.val < peer.lowest.val) ↔
      (min peer.protocol.val loc.protocol.val < peer.lowest.val ∨
        min peer.protocol.val loc.protocol.val < loc.lowest.val) := by
    rw [hmin]; exact Or.comm
  by_cases hfail :
      min loc.protocol.val peer.protocol.val < loc.lowest.val ∨
      min loc.protocol.val peer.protocol.val < peer.lowest.val
  · have hfail2 := hdisj.mp hfail
    simp only [hfail, ↓reduceIte] at ha
    simp only [hfail2, ↓reduceIte] at hb
    rw [ha, hb]
  · have hfail2 : ¬ (min peer.protocol.val loc.protocol.val < peer.lowest.val ∨
        min peer.protocol.val loc.protocol.val < loc.lowest.val) := fun h => hfail (hdisj.mpr h)
    simp only [hfail, ↓reduceIte] at ha
    simp only [hfail2, ↓reduceIte] at hb
    obtain ⟨ x, hx, hxp, hxc, hxcd ⟩ := ha
    obtain ⟨ y, hy, hyp, hyc, hycd ⟩ := hb
    rw [hx, hy]
    congr 1
    cases x; cases y
    dsimp only at hxp hxc hxcd hyp hyc hycd
    congr 1
    · exact UScalar.eq_of_val_eq (by omega)
    · rw [hxc, hyc]
      apply UScalar.eq_of_val_eq
      change (((loc.cap_bits.bv &&& peer.cap_bits.bv) &&& mask.bv).toNat) =
        (((peer.cap_bits.bv &&& loc.cap_bits.bv) &&& mask.bv).toNat)
      rw [BitVec.and_comm loc.cap_bits.bv peer.cap_bits.bv]
    · exact UScalar.eq_of_val_eq (by omega)

/-! ## `BRIDGE-5`, `BRIDGE-8`: Flow control & cumulative ack -/

/-- `BRIDGE-5` window limits: `FRAME_CAP = 8` and `BYTE_BUDGET = 32 KiB`. -/
theorem bridge_window_constants_spec :
    bridge.FRAME_CAP.val = 8 ∧ bridge.BYTE_BUDGET.val = 32768 :=
  ⟨ bridge_frame_cap_val, bridge_byte_budget_val ⟩

/-- `bridge.can_send` is total and implements `BRIDGE-5`. -/
theorem bridge_can_send_spec (count bytes : Usize) :
    bridge.can_send count bytes ⦃ r =>
      r = decide (count.val = 0 ∨ (count.val < 8 ∧ bytes.val < 32768)) ⦄ := by
  unfold bridge.can_send
  split
  next h0 =>
    have h0' : count.val = 0 := by scalar_tac
    simp [WP.spec_ok, h0']
  next hne =>
    have hne' : count.val ≠ 0 := by scalar_tac
    split
    next hcap =>
      have hcap' : count.val < 8 := by
        have hc := bridge_frame_cap_val; scalar_tac
      have hbb := bridge_byte_budget_val
      by_cases hb : bytes.val < 32768
      · have hb' : bytes < bridge.BYTE_BUDGET := by scalar_tac
        simp [WP.spec_ok, hne', hcap', hb, hb']
      · have hb' : ¬ (bytes < bridge.BYTE_BUDGET) := by scalar_tac
        simp [WP.spec_ok, hne', hcap', hb, hb']
    next hge =>
      have hge' : ¬ count.val < 8 := by
        have hc := bridge_frame_cap_val; scalar_tac
      simp [WP.spec_ok, hne', hge']

/-- `bridge.next_seq` is total, strictly monotonic, and fails only at `u64::MAX`. -/
theorem bridge_next_seq_spec (seq : U64) :
    bridge.next_seq seq ⦃ r =>
      if seq.val = U64.max then
        r = none
      else
        ∃ next : U64, r = some next ∧ seq.val < next.val ∧ next.val = seq.val + 1 ⦄ := by
  unfold bridge.next_seq
  split
  next heq =>
    have hmax : seq.val = U64.max := by rw [heq, bridge_u64_MAX_val]
    simp [WP.spec_ok, hmax]
  next hne =>
    have hne_max : seq.val ≠ U64.max := by
      intro h; apply hne; apply UScalar.eq_of_val_eq; rw [h, bridge_u64_MAX_val]
    have hlt : seq.val < U64.max := by scalar_tac
    step as ⟨ i, hi ⟩
    simp only [hne_max, ↓reduceIte]
    exact ⟨ i, rfl, by omega, by omega ⟩

private theorem ack_release_loop_spec (ack : U64) (in_flight : Slice bridge.InFlight)
    (dropped bytes : Usize) (hd : dropped.val ≤ in_flight.val.length) :
    bridge.ack_release_loop ack in_flight dropped bytes ⦃ r =>
      let exp := ackReleaseSpec ack.val dropped.val bytes.val (in_flight.val.drop dropped.val)
      r.1.val = exp.1 ∧ r.2.val = exp.2 ∧
      dropped.val ≤ r.1.val ∧ r.1.val ≤ in_flight.val.length ∧
      (∀ k (hklen : k < in_flight.val.length), dropped.val ≤ k → k < r.1.val →
        (in_flight.val[k]'hklen).seq.val ≤ ack.val) ∧
      (∀ (hrlen : r.1.val < in_flight.val.length),
        ack.val < (in_flight.val[r.1.val]'hrlen).seq.val) ⦄ := by
  unfold bridge.ack_release_loop
  apply loop.spec_decr_nat
    (fun st : Usize × Usize => in_flight.val.length - st.1.val)
    (fun st : Usize × Usize =>
      dropped.val ≤ st.1.val ∧
      st.1.val ≤ in_flight.val.length ∧
      ackReleaseSpec ack.val st.1.val st.2.val (in_flight.val.drop st.1.val) =
        ackReleaseSpec ack.val dropped.val bytes.val (in_flight.val.drop dropped.val) ∧
      ∀ k (hklen : k < in_flight.val.length), dropped.val ≤ k → k < st.1.val →
        (in_flight.val[k]'hklen).seq.val ≤ ack.val)
  · intro ⟨ cur_d, cur_b ⟩ ⟨ hge, hle, heq, hall ⟩
    simp only at hge hle heq hall
    unfold bridge.ack_release_loop.body
    try dsimp only
    split
    next hlt =>
      have hdlt : cur_d.val < in_flight.val.length := by scalar_tac
      step as ⟨ entry, hentry ⟩
      have hdrop : in_flight.val.drop cur_d.val = entry :: in_flight.val.drop (cur_d.val + 1) := by
        rw [List.drop_eq_getElem_cons hdlt, ← hentry]
      split
      next hseq =>
        have hseq' : entry.seq.val ≤ ack.val := by scalar_tac
        simp only [lift, bind_ok]
        step as ⟨ d1, hd1 ⟩
        refine ⟨ by omega, by omega, ?_, ?_, by omega ⟩
        · rw [← heq, hdrop]
          simp only [ackReleaseSpec, hseq', ↓reduceIte, bridge_sat_sub_val, hd1]
        · intro k hklen hk1 hk2
          by_cases hke : k = cur_d.val
          · subst hke; rw [← hentry]; exact hseq'
          · exact hall k hklen hk1 (by omega)
      next hgt =>
        have hgt' : ¬ entry.seq.val ≤ ack.val := by scalar_tac
        simp only [WP.spec_ok]
        have hres : ackReleaseSpec ack.val dropped.val bytes.val (in_flight.val.drop dropped.val) =
            (cur_d.val, cur_b.val) := by
          rw [← heq, hdrop]; simp [ackReleaseSpec, hgt']
        refine ⟨ by rw [hres], by rw [hres], hge, hle, hall, ?_ ⟩
        intro _
        rw [← hentry]; omega
    next hge_len =>
      have heq_len : cur_d.val = in_flight.val.length := by scalar_tac
      simp only [WP.spec_ok]
      have hres : ackReleaseSpec ack.val dropped.val bytes.val (in_flight.val.drop dropped.val) =
          (cur_d.val, cur_b.val) := by
        rw [← heq, heq_len, List.drop_length]; rfl
      refine ⟨ by rw [hres], by rw [hres], hge, hle, hall, fun hrlen => by omega ⟩
  · refine ⟨ Nat.le_refl _, hd, rfl, ?_ ⟩
    intro k _ hk1 hk2
    dsimp only at hk2
    omega

/-- `bridge.ack_release` is total and implements `BRIDGE-5` & `BRIDGE-8`:
rejects `ack = 0` or `ack > seq`; otherwise releases the exact leading prefix
with `entry.seq ≤ ack` and leaves every entry with `entry.seq > ack` intact. -/
theorem bridge_ack_release_spec (seq ack : U64) (in_flight : Slice bridge.InFlight)
    (in_flight_bytes : Usize) :
    bridge.ack_release seq ack in_flight in_flight_bytes ⦃ r =>
      if ack.val = 0 ∨ seq.val < ack.val then
        r = none
      else
        let exp := ackReleaseSpec ack.val 0 in_flight_bytes.val in_flight.val
        ∃ d b : Usize, r = some (d, b) ∧
          d.val = exp.1 ∧ b.val = exp.2 ∧ d.val ≤ in_flight.val.length ∧
          (∀ k (hklen : k < in_flight.val.length), k < d.val →
            (in_flight.val[k]'hklen).seq.val ≤ ack.val) ∧
          (∀ (hdlen : d.val < in_flight.val.length),
            ack.val < (in_flight.val[d.val]'hdlen).seq.val) ⦄ := by
  unfold bridge.ack_release
  split
  next h0 =>
    have hbad : ack.val = 0 ∨ seq.val < ack.val := Or.inl (by scalar_tac)
    simp only [WP.spec_ok, hbad, ↓reduceIte]
  next hne0 =>
    split
    next hgt =>
      have hbad : ack.val = 0 ∨ seq.val < ack.val := Or.inr (by scalar_tac)
      simp only [WP.spec_ok, hbad, ↓reduceIte]
    next hle =>
      have hgood : ¬ (ack.val = 0 ∨ seq.val < ack.val) := by
        intro h; rcases h with h1 | h2 <;> scalar_tac
      step with ack_release_loop_spec ack in_flight 0#usize in_flight_bytes (by scalar_tac) as
        ⟨ d, b, hd, hb, _, hlen, hall, hstop ⟩
      simp only [hgood, ↓reduceIte]
      simp only [List.drop_zero] at hd hb
      exact ⟨ d, b, rfl, hd, hb, hlen, fun k hklen hk => hall k hklen (by scalar_tac) hk, hstop ⟩

/-! ## `BRIDGE-6`, `BRIDGE-7`: Frame fullness, header validation, row diff & mirror apply -/

/-- `bridge.frame_is_full` is total and implements `BRIDGE-6`/`BRIDGE-7`. -/
theorem bridge_frame_is_full_spec (has_base full_req : Bool)
    (base_dims next_dims : bridge.GridDims) :
    bridge.frame_is_full has_base full_req base_dims next_dims ⦃ r =>
      r = decide (has_base = false ∨ full_req = true ∨
        base_dims.cols ≠ next_dims.cols ∨ base_dims.rows ≠ next_dims.rows) ⦄ := by
  unfold bridge.frame_is_full
  cases has_base
  · simp [WP.spec_ok]
  · cases full_req
    · by_cases hcols : base_dims.cols = next_dims.cols <;>
        by_cases hrows : base_dims.rows = next_dims.rows <;>
        simp [WP.spec_ok, hcols, hrows, bne_iff_ne]
    · simp [WP.spec_ok]

/-- `bridge.validate_frame_header` is total and implements `BRIDGE-6`. -/
theorem bridge_validate_frame_header_spec (last_seq : U64) (cur_dims : bridge.GridDims)
    (header : bridge.FrameHeader) (max_cells : U32) :
    bridge.validate_frame_header last_seq cur_dims header max_cells ⦃ r =>
      r = decide (
        last_seq.val < U64.max ∧
        header.seq.val = last_seq.val + 1 ∧
        header.dims.cols.val > 0 ∧
        header.dims.rows.val > 0 ∧
        header.dims.cols.val * header.dims.rows.val ≤ max_cells.val ∧
        ((cur_dims.cols ≠ header.dims.cols ∨ cur_dims.rows ≠ header.dims.rows ∨ header.full = true) →
          header.carried_rows.val = header.dims.rows.val)) ⦄ := by
  unfold bridge.validate_frame_header
  split
  next hmax =>
    have hlt : ¬ last_seq.val < U64.max := by rw [hmax, bridge_u64_MAX_val]; omega
    simp [WP.spec_ok, hlt]
  next hnotmax =>
    have hlt : last_seq.val < U64.max := by
      have hne : last_seq.val ≠ U64.max := by
        intro h; apply hnotmax; apply UScalar.eq_of_val_eq; rw [h, bridge_u64_MAX_val]
      scalar_tac
    step as ⟨ i, hi ⟩
    by_cases hseq_eq : header.seq = i
    · have hseq' : header.seq.val = last_seq.val + 1 := by rw [hseq_eq]; omega
      simp only [hseq_eq, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
      split
      next hc0 =>
        have hc0' : ¬ header.dims.cols.val > 0 := by scalar_tac
        simp [WP.spec_ok, hc0']
      next hcpos =>
        have hcpos' : header.dims.cols.val > 0 := by scalar_tac
        split
        next hr0 =>
          have hr0' : ¬ header.dims.rows.val > 0 := by scalar_tac
          simp [WP.spec_ok, hr0']
        next hrpos =>
          have hrpos' : header.dims.rows.val > 0 := by scalar_tac
          simp only [lift, bind_ok]
          have hcast1 : (UScalar.cast .U32 header.dims.cols).val = header.dims.cols.val := by
            scalar_tac
          have hcast2 : (UScalar.cast .U32 header.dims.rows).val = header.dims.rows.val := by
            scalar_tac
          step as ⟨ cells, hcells ⟩
          have hcells' : cells.val = header.dims.cols.val * header.dims.rows.val := by
            rw [hcells, hcast1, hcast2]
          split
          next hbig =>
            have hbig' : ¬ header.dims.cols.val * header.dims.rows.val ≤ max_cells.val := by
              rw [← hcells']; scalar_tac
            simp [WP.spec_ok, hbig']
          next hok_cells =>
            have hok_cells' : header.dims.cols.val * header.dims.rows.val ≤ max_cells.val := by
              rw [← hcells']; scalar_tac
            have hcast3 : (UScalar.cast .Usize header.dims.rows).val = header.dims.rows.val := by
              have h16 : U16.max = 65535 := by simp [U16.max_eq]
              have hu := usize_max_ge
              scalar_tac
            have hcr_iff :
                (header.carried_rows = UScalar.cast .Usize header.dims.rows) ↔
                (header.carried_rows.val = header.dims.rows.val) := by
              constructor
              · intro h; rw [h, hcast3]
              · intro h; exact UScalar.eq_of_val_eq (by rw [h, hcast3])
            by_cases hcols : cur_dims.cols = header.dims.cols <;>
              by_cases hrows : cur_dims.rows = header.dims.rows <;>
              cases hfull : header.full <;>
              by_cases hcr : header.carried_rows = UScalar.cast .Usize header.dims.rows <;>
              simp [WP.spec_ok, hlt, hi, hcpos', hrpos', hok_cells',
                hcols, hrows, hcr, mt hcr_iff.mpr, bne_iff_ne]
    · have hseq' : header.seq.val ≠ last_seq.val + 1 := by
        intro h; apply hseq_eq; exact UScalar.eq_of_val_eq (by omega)
      simp [WP.spec_ok, hseq_eq, hseq', bne_iff_ne]

private theorem push_all_rows_loop_spec (next : Slice U64) (out : alloc.vec.Vec bridge.RowUpdate)
    (i : Usize) (hi : i.val ≤ next.val.length)
    (hcap : out.val.length + (next.val.length - i.val) ≤ Usize.max) :
    bridge.push_all_rows_loop next out i ⦃ r =>
      r.val.map (fun u => (u.row.val, u.id)) =
        out.val.map (fun u => (u.row.val, u.id)) ++ encodeAllSpec i.val (next.val.drop i.val) ⦄ := by
  unfold bridge.push_all_rows_loop
  apply loop.spec_decr_nat
    (fun st : alloc.vec.Vec bridge.RowUpdate × Usize => next.val.length - st.2.val)
    (fun st : alloc.vec.Vec bridge.RowUpdate × Usize =>
      st.2.val ≤ next.val.length ∧
      st.1.val.length + (next.val.length - st.2.val) ≤ Usize.max ∧
      st.1.val.map (fun u => (u.row.val, u.id)) ++ encodeAllSpec st.2.val (next.val.drop st.2.val) =
        out.val.map (fun u => (u.row.val, u.id)) ++ encodeAllSpec i.val (next.val.drop i.val))
  · intro ⟨ cur, j ⟩ ⟨ hj, hcap', heq ⟩
    simp only at hj hcap' heq
    unfold bridge.push_all_rows_loop.body
    try dsimp only
    split
    next hlt =>
      have hjlt : j.val < next.val.length := by scalar_tac
      step as ⟨ id, hid ⟩
      step as ⟨ cur1, hcur1 ⟩
      step as ⟨ j1, hj1 ⟩
      refine ⟨ by omega, ?_, ?_, by omega ⟩
      · simp [hcur1]; omega
      · rw [← heq, hcur1, hj1, List.map_append, List.map_singleton, List.append_assoc,
          List.singleton_append]
        congr 1
        rw [List.drop_eq_getElem_cons hjlt, ← hid]; rfl
    next hge =>
      have hj_eq : j.val = next.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hj_eq, List.drop_length]; simp [encodeAllSpec]
  · exact ⟨ hi, hcap, rfl ⟩

private theorem push_changed_rows_loop_spec (base next : Slice U64)
    (out : alloc.vec.Vec bridge.RowUpdate) (i : Usize)
    (hlen : base.val.length = next.val.length)
    (hi : i.val ≤ next.val.length)
    (hcap : out.val.length + (next.val.length - i.val) ≤ Usize.max) :
    bridge.push_changed_rows_loop base next out i ⦃ r =>
      r.val.map (fun u => (u.row.val, u.id)) =
        out.val.map (fun u => (u.row.val, u.id)) ++
          encodeChangedSpec i.val (base.val.drop i.val) (next.val.drop i.val) ⦄ := by
  unfold bridge.push_changed_rows_loop
  apply loop.spec_decr_nat
    (fun st : alloc.vec.Vec bridge.RowUpdate × Usize => next.val.length - st.2.val)
    (fun st : alloc.vec.Vec bridge.RowUpdate × Usize =>
      st.2.val ≤ next.val.length ∧
      st.1.val.length + (next.val.length - st.2.val) ≤ Usize.max ∧
      st.1.val.map (fun u => (u.row.val, u.id)) ++
          encodeChangedSpec st.2.val (base.val.drop st.2.val) (next.val.drop st.2.val) =
        out.val.map (fun u => (u.row.val, u.id)) ++
          encodeChangedSpec i.val (base.val.drop i.val) (next.val.drop i.val))
  · intro ⟨ cur, j ⟩ ⟨ hj, hcap', heq ⟩
    simp only at hj hcap' heq
    unfold bridge.push_changed_rows_loop.body
    try dsimp only
    split
    next hlt =>
      have hjlt : j.val < next.val.length := by scalar_tac
      have hjlt_b : j.val < base.val.length := by omega
      step as ⟨ id, hid ⟩
      step as ⟨ bid, hbid ⟩
      have hdrop_n : next.val.drop j.val = id :: next.val.drop (j.val + 1) := by
        rw [List.drop_eq_getElem_cons hjlt, ← hid]
      have hdrop_b : base.val.drop j.val = bid :: base.val.drop (j.val + 1) := by
        rw [List.drop_eq_getElem_cons hjlt_b, ← hbid]
      have hstep :
          (if bid != id then alloc.vec.Vec.push cur ({ row := j, id } : bridge.RowUpdate)
           else ok cur) ⦃ cur1 =>
            cur1.val.length ≤ cur.val.length + 1 ∧
            cur1.val.map (fun u => (u.row.val, u.id)) =
              if bid ≠ id then cur.val.map (fun u => (u.row.val, u.id)) ++ [(j.val, id)]
              else cur.val.map (fun u => (u.row.val, u.id)) ⦄ := by
        by_cases hbid_eq : bid = id
        · simp [hbid_eq, WP.spec_ok]
        · simp only [hbid_eq, bne_iff_ne, ne_eq, not_false_eq_true, ↓reduceIte]
          step as ⟨ cur1, hcur1 ⟩
          simp [hcur1]
      step with hstep as ⟨ cur1, hlen1, hmap1 ⟩
      step as ⟨ j1, hj1 ⟩
      refine ⟨ by omega, by omega, ?_, by omega ⟩
      rw [← heq, hdrop_b, hdrop_n, hmap1, hj1]
      by_cases hbid_eq : bid = id
      · simp only [hbid_eq, ne_eq, not_true_eq_false, ↓reduceIte, encodeChangedSpec]
      · simp only [hbid_eq, ne_eq, not_false_eq_true, ↓reduceIte, encodeChangedSpec,
          List.append_assoc, List.singleton_append]
    next hge =>
      have hj_eq : j.val = next.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hj_eq, List.drop_length, ← hlen, List.drop_length]
      simp [encodeChangedSpec]
  · exact ⟨ hi, hcap, rfl ⟩

/-- `bridge.encode_row_diff` is total and emits `encodeAllSpec` (when `full` or
length differs) or `encodeChangedSpec` (when lengths match) under `roomy`
(`BRIDGE-6`, `BRIDGE-7`). -/
theorem bridge_encode_row_diff_spec (base next : Slice U64) (full : Bool)
    (out : alloc.vec.Vec bridge.RowUpdate) :
    bridge.encode_row_diff base next full out ⦃ r =>
      if next.val.length < Usize.max / 8 then
        r.1 = true ∧
        r.2.val.map (fun u => (u.row.val, u.id)) =
          if full = true ∨ base.val.length ≠ next.val.length then
            encodeAllSpec 0 next.val
          else
            encodeChangedSpec 0 base.val next.val
      else
        r.1 = false ∧ r.2.val = [] ⦄ := by
  unfold bridge.encode_row_diff
  step with roomy_spec 0#usize (Slice.len next) 0#usize as ⟨ b, hb ⟩
  have hu := usize_max_ge
  have hb' : b = decide (next.val.length < Usize.max / 8) := by
    rw [hb]
    have h8 : 8 ≤ Usize.max := by omega
    have hl : (Slice.len next).val = next.val.length := by scalar_tac
    simp [hl, h8]
  rw [hb']
  have hnew_empty : (alloc.vec.Vec.new bridge.RowUpdate).val = [] := by simp [alloc.vec.Vec.new]
  by_cases hroom : next.val.length < Usize.max / 8
  · have hb_true : decide (next.val.length < Usize.max / 8) = true := decide_eq_true hroom
    rw [hb_true]
    simp only [↓reduceIte, hroom]
    have hcap : (alloc.vec.Vec.new bridge.RowUpdate).val.length +
        (next.val.length - (0#usize).val) ≤ Usize.max := by
      simp [hnew_empty]
    cases full
    · by_cases hlen : Slice.len base = Slice.len next
      · have heq' : base.val.length = next.val.length := by
          have := congrArg UScalar.val hlen; scalar_tac
        simp only [hlen, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
        unfold bridge.push_changed_rows
        step with push_changed_rows_loop_spec base next (alloc.vec.Vec.new bridge.RowUpdate)
          0#usize heq' (by scalar_tac) hcap as ⟨ out2, hout2 ⟩
        simp [hout2, hnew_empty, heq']
      · have hne' : base.val.length ≠ next.val.length := by
          intro h; apply hlen; exact UScalar.eq_of_val_eq (by scalar_tac)
        simp only [hlen, bne_iff_ne, ne_eq, not_false_eq_true, ↓reduceIte]
        unfold bridge.push_all_rows
        step with push_all_rows_loop_spec next (alloc.vec.Vec.new bridge.RowUpdate)
          0#usize (by scalar_tac) hcap as ⟨ out2, hout2 ⟩
        simp [hout2, hnew_empty, hne']
    · simp only [↓reduceIte]
      unfold bridge.push_all_rows
      step with push_all_rows_loop_spec next (alloc.vec.Vec.new bridge.RowUpdate)
        0#usize (by scalar_tac) hcap as ⟨ out2, hout2 ⟩
      simp [hout2, hnew_empty]
  · have hb_false : decide (next.val.length < Usize.max / 8) = false := decide_eq_false hroom
    rw [hb_false]
    simp only [Bool.false_eq_true, ↓reduceIte, hroom, WP.spec_ok, hnew_empty, and_self]

private def prevRow (updates : List bridge.RowUpdate) (idx : Nat) : Option Nat :=
  if h : 0 < idx ∧ idx ≤ updates.length then some (updates[idx - 1]'(by omega)).row.val else none

private theorem updates_valid_loop_spec (height : Usize) (updates : Slice bridge.RowUpdate)
    (i : Usize) (hi : i.val ≤ updates.val.length) :
    bridge.updates_valid_loop height updates i ⦃ r =>
      r = updatesValidFrom height.val (prevRow updates.val i.val) (updates.val.drop i.val) ⦄ := by
  unfold bridge.updates_valid_loop
  apply loop.spec_decr_nat
    (fun j : Usize => updates.val.length - j.val)
    (fun j : Usize =>
      j.val ≤ updates.val.length ∧
      updatesValidFrom height.val (prevRow updates.val j.val) (updates.val.drop j.val) =
        updatesValidFrom height.val (prevRow updates.val i.val) (updates.val.drop i.val))
  · intro j ⟨ hj, heq ⟩
    unfold bridge.updates_valid_loop.body
    try dsimp only
    split
    next hlt =>
      have hjlt : j.val < updates.val.length := by scalar_tac
      step as ⟨ ru, hru ⟩
      have hdrop : updates.val.drop j.val = ru :: updates.val.drop (j.val + 1) := by
        rw [List.drop_eq_getElem_cons hjlt, ← hru]
      split
      next hge_h =>
        have hge_h' : height.val ≤ ru.row.val := by scalar_tac
        simp only [WP.spec_ok]
        rw [← heq, hdrop]; simp [updatesValidFrom, hge_h']
      next hlt_h =>
        have hlt_h' : ¬ height.val ≤ ru.row.val := by scalar_tac
        split
        next hpos =>
          have hpos' : 0 < j.val := by scalar_tac
          step as ⟨ jprev, hjprev ⟩
          step as ⟨ ru1, hru1 ⟩
          have hprev_j : prevRow updates.val j.val = some ru1.row.val := by
            unfold prevRow
            split_ifs
            · have : jprev.val = j.val - 1 := by omega
              simp only [← this, hru1]
            · omega
          split
          next hle_prev =>
            have hle_prev' : ru.row.val ≤ ru1.row.val := by scalar_tac
            simp only [WP.spec_ok]
            rw [← heq, hdrop, hprev_j]
            simp [updatesValidFrom, hlt_h', hle_prev']
          next hgt_prev =>
            have hgt_prev' : ¬ ru.row.val ≤ ru1.row.val := by scalar_tac
            step as ⟨ j1, hj1 ⟩
            refine ⟨ by omega, ?_, by omega ⟩
            have hprev_j1 : prevRow updates.val j1.val = some ru.row.val := by
              unfold prevRow
              split_ifs
              · have : j1.val - 1 = j.val := by omega
                simp only [this, ← hru]
              · omega
            rw [← heq, hdrop, hprev_j, hprev_j1, hj1]
            simp [updatesValidFrom, hlt_h', hgt_prev']
        next hzero =>
          have hzero' : ¬ 0 < j.val := by scalar_tac
          step as ⟨ j1, hj1 ⟩
          refine ⟨ by omega, ?_, by omega ⟩
          have hprev_j : prevRow updates.val j.val = none := by
            unfold prevRow; simp [hzero']
          have hprev_j1 : prevRow updates.val j1.val = some ru.row.val := by
            unfold prevRow
            split_ifs
            · have : j1.val - 1 = j.val := by omega
              simp only [this, ← hru]
            · omega
          rw [← heq, hdrop, hprev_j, hprev_j1, hj1]
          simp [updatesValidFrom, hlt_h']
    next hge =>
      have hj_eq : j.val = updates.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hj_eq, List.drop_length]; rfl
  · exact ⟨ hi, rfl ⟩

private theorem fill_mirror_loop_spec (mirror : alloc.vec.Vec U64)
    (updates : Slice bridge.RowUpdate) (j : Usize) (hj : j.val ≤ updates.val.length)
    (hcap : mirror.val.length + (updates.val.length - j.val) ≤ Usize.max) :
    bridge.fill_mirror_loop mirror updates j ⦃ r =>
      r.val = mirror.val ++ (updates.val.drop j.val).map (fun u => u.id) ⦄ := by
  unfold bridge.fill_mirror_loop
  apply loop.spec_decr_nat
    (fun st : alloc.vec.Vec U64 × Usize => updates.val.length - st.2.val)
    (fun st : alloc.vec.Vec U64 × Usize =>
      st.2.val ≤ updates.val.length ∧
      st.1.val.length + (updates.val.length - st.2.val) ≤ Usize.max ∧
      st.1.val ++ (updates.val.drop st.2.val).map (fun u => u.id) =
        mirror.val ++ (updates.val.drop j.val).map (fun u => u.id))
  · intro ⟨ cur, k ⟩ ⟨ hk, hcap', heq ⟩
    simp only at hk hcap' heq
    unfold bridge.fill_mirror_loop.body
    try dsimp only
    split
    next hlt =>
      have hklt : k.val < updates.val.length := by scalar_tac
      step as ⟨ ru, hru ⟩
      step as ⟨ cur1, hcur1 ⟩
      step as ⟨ k1, hk1 ⟩
      refine ⟨ by omega, ?_, ?_, by omega ⟩
      · simp [hcur1]; omega
      · rw [← heq, hcur1, hk1, List.append_assoc, List.singleton_append]
        congr 1
        rw [List.drop_eq_getElem_cons hklt, ← hru]; rfl
    next hge =>
      have hk_eq : k.val = updates.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hk_eq, List.drop_length]; simp
  · exact ⟨ hj, hcap, rfl ⟩

private theorem fill_mirror_spec (mirror : alloc.vec.Vec U64) (updates : Slice bridge.RowUpdate)
    (hcap : updates.val.length ≤ Usize.max) :
    bridge.fill_mirror mirror updates ⦃ r =>
      r.val = updates.val.map (fun u => u.id) ⦄ := by
  unfold bridge.fill_mirror
  have hnew : (alloc.vec.Vec.new U64).val = [] := by simp [alloc.vec.Vec.new]
  step with fill_mirror_loop_spec (alloc.vec.Vec.new U64) updates 0#usize (by scalar_tac)
    (by simp [hnew, hcap]) as ⟨ m2, hm2 ⟩
  simpa [hnew] using hm2

private theorem patch_mirror_loop_spec (mirror : Slice U64) (updates : Slice bridge.RowUpdate)
    (j : Usize) (hj : j.val ≤ updates.val.length) :
    bridge.patch_mirror_loop mirror updates j ⦃ r =>
      r.val = patchListSpec mirror.val (updates.val.drop j.val) ⦄ := by
  unfold bridge.patch_mirror_loop
  apply loop.spec_decr_nat
    (fun st : Slice U64 × Usize => updates.val.length - st.2.val)
    (fun st : Slice U64 × Usize =>
      st.2.val ≤ updates.val.length ∧
      patchListSpec st.1.val (updates.val.drop st.2.val) =
        patchListSpec mirror.val (updates.val.drop j.val))
  · intro ⟨ cur, k ⟩ ⟨ hk, heq ⟩
    simp only at hk heq
    unfold bridge.patch_mirror_loop.body
    try dsimp only
    split
    next hlt =>
      have hklt : k.val < updates.val.length := by scalar_tac
      step as ⟨ ru, hru ⟩
      have hdrop : updates.val.drop k.val = ru :: updates.val.drop (k.val + 1) := by
        rw [List.drop_eq_getElem_cons hklt, ← hru]
      have hupd :
          (if ru.row < Slice.len cur then Slice.update cur ru.row ru.id else ok cur) ⦃ cur1 =>
            cur1.val =
              if ru.row.val < cur.val.length then cur.val.set ru.row.val ru.id else cur.val ⦄ := by
        split
        next hlt_m =>
          have hlt_m' : ru.row.val < cur.val.length := by scalar_tac
          step as ⟨ cur1, hcur1 ⟩
          simp [hcur1, hlt_m']
        next hge_m =>
          have hge_m' : ¬ ru.row.val < cur.val.length := by scalar_tac
          simp [WP.spec_ok, hge_m']
      step with hupd as ⟨ cur1, hcur1 ⟩
      step as ⟨ k1, hk1 ⟩
      refine ⟨ by omega, ?_, by omega ⟩
      rw [← heq, hdrop, hk1]
      simp only [patchListSpec, ← hcur1]
    next hge =>
      have hk_eq : k.val = updates.val.length := by scalar_tac
      simp only [WP.spec_ok]
      rw [← heq, hk_eq, List.drop_length]; rfl
  · exact ⟨ hj, rfl ⟩

/-- `bridge.apply_row_diff` is total, refuses invalid frames atomically
without mutating `mirror`, and otherwise replaces or patches `mirror`
(`BRIDGE-6`). -/
theorem bridge_apply_row_diff_spec (mirror : alloc.vec.Vec U64) (height : Usize) (full : Bool)
    (updates : Slice bridge.RowUpdate) :
    bridge.apply_row_diff mirror height full updates ⦃ r =>
      let okCond :=
        height.val < Usize.max / 8 ∧
        updates.val.length < Usize.max / 8 ∧
        ((full = true ∨ mirror.val.length ≠ height.val) → updates.val.length = height.val) ∧
        updatesValidFrom height.val none updates.val = true
      if okCond then
        r.1 = true ∧
        r.2.val =
          if full = true ∨ mirror.val.length ≠ height.val then
            updates.val.map (fun u => u.id)
          else
            patchListSpec mirror.val updates.val
      else
        r.1 = false ∧ r.2 = mirror ⦄ := by
  unfold bridge.apply_row_diff
  step with roomy_spec 0#usize height (Slice.len updates) as ⟨ b, hb ⟩
  have hu := usize_max_ge
  have hb' : b = decide (height.val < Usize.max / 8 ∧ updates.val.length < Usize.max / 8) := by
    rw [hb]
    have h8 : 8 ≤ Usize.max := by omega
    have hl : (Slice.len updates).val = updates.val.length := by scalar_tac
    simp [hl, h8]
  rw [hb']
  have hprev0 : prevRow updates.val 0 = none := by unfold prevRow; simp
  by_cases hroom : height.val < Usize.max / 8 ∧ updates.val.length < Usize.max / 8
  · have hb_true : decide (height.val < Usize.max / 8 ∧ updates.val.length < Usize.max / 8) = true :=
      decide_eq_true hroom
    rw [hb_true]
    simp only [↓reduceIte]
    cases full
    · by_cases hm_eq : alloc.vec.Vec.len mirror = height
      · have hm_eq' : mirror.val.length = height.val := by
          have := congrArg UScalar.val hm_eq; scalar_tac
        simp only [hm_eq, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
        unfold bridge.updates_valid
        step with updates_valid_loop_spec height updates 0#usize (by scalar_tac) as ⟨ b1, hb1 ⟩
        simp only [hprev0, List.drop_zero] at hb1
        subst hb1
        cases hv : updatesValidFrom height.val none updates.val
        · simp [WP.spec_ok]
        · simp only [↓reduceIte, lift, bind_ok]
          unfold bridge.patch_mirror
          rcases hdm : alloc.vec.Vec.deref_mut mirror with ⟨ s, back ⟩
          step with patch_mirror_loop_spec s updates 0#usize (by scalar_tac) as ⟨ s1, hs1 ⟩
          simp only [List.drop_zero] at hs1
          have hdm1 : s.val = mirror.val := by
            have := congrArg (fun p => p.1.val) hdm
            simp only [alloc.vec.Vec.deref_mut] at this
            exact this.symm
          have hdm2 : (back s1).val = s1.val := by
            have := congrArg (fun p => (p.2 s1).val) hdm
            simp only [alloc.vec.Vec.deref_mut] at this
            exact this.symm
          simp [hroom.1, hroom.2, hm_eq', hdm2, hs1, hdm1]
      · have hm_ne' : mirror.val.length ≠ height.val := by
          intro h; apply hm_eq; exact UScalar.eq_of_val_eq (by scalar_tac)
        simp only [hm_eq, bne_iff_ne, ne_eq, not_false_eq_true, ↓reduceIte]
        by_cases hu_eq : Slice.len updates = height
        · have hu_eq' : updates.val.length = height.val := by
            have := congrArg UScalar.val hu_eq; scalar_tac
          simp only [hu_eq, Bool.false_eq_true, not_true_eq_false, ↓reduceIte]
          unfold bridge.updates_valid
          step with updates_valid_loop_spec height updates 0#usize (by scalar_tac) as ⟨ b1, hb1 ⟩
          simp only [hprev0, List.drop_zero] at hb1
          subst hb1
          cases hv : updatesValidFrom height.val none updates.val
          · simp [WP.spec_ok]
          · simp only [↓reduceIte]
            step with fill_mirror_spec mirror updates (by omega) as ⟨ m1, hm1 ⟩
            simp [hroom.1, hu_eq', hm_ne', hm1]
        · have hu_ne' : updates.val.length ≠ height.val := by
            intro h; apply hu_eq; exact UScalar.eq_of_val_eq (by scalar_tac)
          simp [WP.spec_ok, hu_eq, hm_ne', hu_ne']
    · by_cases hu_eq : Slice.len updates = height
      · have hu_eq' : updates.val.length = height.val := by
          have := congrArg UScalar.val hu_eq; scalar_tac
        simp only [hu_eq, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
        unfold bridge.updates_valid
        step with updates_valid_loop_spec height updates 0#usize (by scalar_tac) as ⟨ b1, hb1 ⟩
        simp only [hprev0, List.drop_zero] at hb1
        subst hb1
        cases hv : updatesValidFrom height.val none updates.val
        · simp [WP.spec_ok]
        · simp only [↓reduceIte]
          step with fill_mirror_spec mirror updates (by omega) as ⟨ m1, hm1 ⟩
          simp [hroom.1, hu_eq', hm1]
      · have hu_ne' : updates.val.length ≠ height.val := by
          intro h; apply hu_eq; exact UScalar.eq_of_val_eq (by scalar_tac)
        simp [WP.spec_ok, hu_eq, bne_iff_ne, hu_ne']
  · have hb_false : decide (height.val < Usize.max / 8 ∧ updates.val.length < Usize.max / 8) = false :=
      decide_eq_false hroom
    have hfail : ¬ (height.val < Usize.max / 8 ∧ updates.val.length < Usize.max / 8 ∧
        ((full = true ∨ mirror.val.length ≠ height.val) → updates.val.length = height.val) ∧
        updatesValidFrom height.val none updates.val = true) := by
      intro ⟨ h1, h2, _, _ ⟩; exact hroom ⟨ h1, h2 ⟩
    rw [hb_false]
    simp only [Bool.false_eq_true, ↓reduceIte, hfail, WP.spec_ok, and_self]

/-! ### `BRIDGE-6` round-trip helpers & theorem -/

private theorem encodeAllSpec_len (i : Nat) (l : List U64) :
    (encodeAllSpec i l).length = l.length := by
  induction l generalizing i with
  | nil => rfl
  | cons _ _ ih => simp [encodeAllSpec, ih]

private theorem encodeAllSpec_snd (i : Nat) (l : List U64) :
    (encodeAllSpec i l).map Prod.snd = l := by
  induction l generalizing i with
  | nil => rfl
  | cons _ _ ih => simp [encodeAllSpec, ih]

private theorem encodeAllSpec_valid (i : Nat) (l : List U64) (us : List bridge.RowUpdate)
    (prev : Option Nat)
    (hmap : us.map (fun u => (u.row.val, u.id)) = encodeAllSpec i l)
    (hprev : ∀ p, prev = some p → p < i) :
    updatesValidFrom (i + l.length) prev us = true := by
  induction l generalizing i us prev with
  | nil =>
    cases us with
    | nil => rfl
    | cons _ _ => simp [encodeAllSpec] at hmap
  | cons x xs ih =>
    cases us with
    | nil => simp [encodeAllSpec] at hmap
    | cons u rest =>
      simp only [List.map_cons, encodeAllSpec, List.cons.injEq, Prod.mk.injEq] at hmap
      rcases hmap with ⟨ ⟨ hrow, _ ⟩, hrest ⟩
      unfold updatesValidFrom
      have hlt : ¬ (i + (x :: xs).length ≤ u.row.val) := by simp; omega
      simp only [hlt, ↓reduceIte]
      have hlen : i + (x :: xs).length = (i + 1) + xs.length := by simp; omega
      rw [hlen]
      cases prev with
      | none =>
        rw [hrow]
        exact ih (i + 1) rest (some i) hrest (fun q hq => by cases hq; omega)
      | some p =>
        rw [hrow]
        have hp : p < i := hprev p rfl
        have hnotle : ¬ (i ≤ p) := by omega
        simp only [hnotle, ↓reduceIte]
        exact ih (i + 1) rest (some i) hrest (fun q hq => by cases hq; omega)

private theorem encodeChangedSpec_len_le (i : Nat) (bs ns : List U64) :
    (encodeChangedSpec i bs ns).length ≤ ns.length := by
  induction bs generalizing i ns with
  | nil => cases ns <;> simp [encodeChangedSpec]
  | cons b bs ih =>
    cases ns with
    | nil => simp [encodeChangedSpec]
    | cons n ns =>
      unfold encodeChangedSpec
      split_ifs
      · simp; have := ih (i + 1) ns; omega
      · simp; have := ih (i + 1) ns; omega

private theorem encodeChangedSpec_valid (i : Nat) (bs ns : List U64)
    (us : List bridge.RowUpdate) (prev : Option Nat)
    (hlen : bs.length = ns.length)
    (hmap : us.map (fun u => (u.row.val, u.id)) = encodeChangedSpec i bs ns)
    (hprev : ∀ p, prev = some p → p < i) :
    updatesValidFrom (i + ns.length) prev us = true := by
  induction bs generalizing i ns us prev with
  | nil =>
    cases ns with
    | nil =>
      cases us with
      | nil => rfl
      | cons _ _ => simp [encodeChangedSpec] at hmap
    | cons _ _ => simp at hlen
  | cons b bs ih =>
    cases ns with
    | nil => simp at hlen
    | cons n ns =>
      have hlen' : bs.length = ns.length := by simp at hlen; omega
      have hsum : i + (n :: ns).length = (i + 1) + ns.length := by simp; omega
      rw [hsum]
      unfold encodeChangedSpec at hmap
      split_ifs at hmap with hne
      · cases us with
        | nil => simp at hmap
        | cons u rest =>
          simp only [List.map_cons, List.cons.injEq, Prod.mk.injEq] at hmap
          rcases hmap with ⟨ ⟨ hrow, _ ⟩, hrest ⟩
          unfold updatesValidFrom
          have hlt : ¬ ((i + 1) + ns.length ≤ u.row.val) := by omega
          simp only [hlt, ↓reduceIte]
          cases prev with
          | none =>
            rw [hrow]
            exact ih (i + 1) ns rest (some i) hlen' hrest (fun q hq => by cases hq; omega)
          | some p =>
            rw [hrow]
            have hp : p < i := hprev p rfl
            have hnotle : ¬ (i ≤ p) := by omega
            simp only [hnotle, ↓reduceIte]
            exact ih (i + 1) ns rest (some i) hlen' hrest (fun q hq => by cases hq; omega)
      · exact ih (i + 1) ns us prev hlen' hmap (fun q hq => by have := hprev q hq; omega)

private theorem patchListSpec_encodeChanged (i : Nat) (cur bs ns : List U64)
    (us : List bridge.RowUpdate)
    (hcur_len : cur.length = i + ns.length)
    (hlen : bs.length = ns.length)
    (hcur_tail : cur.drop i = bs)
    (hmap : us.map (fun u => (u.row.val, u.id)) = encodeChangedSpec i bs ns) :
    patchListSpec cur us = cur.take i ++ ns := by
  induction bs generalizing i cur ns us with
  | nil =>
    cases ns with
    | nil =>
      cases us with
      | nil =>
        simp only [patchListSpec, List.append_nil]
        have : cur.length = i := by simp at hcur_len; omega
        rw [List.take_of_length_le (by omega)]
      | cons _ _ => simp [encodeChangedSpec] at hmap
    | cons _ _ => simp at hlen
  | cons b bs ih =>
    cases ns with
    | nil => simp at hlen
    | cons n ns =>
      have hlen' : bs.length = ns.length := by simp at hlen; omega
      have hilt : i < cur.length := by simp at hcur_len; omega
      have hcur_i : cur[i]'hilt = b := by
        have hdrop := List.drop_eq_getElem_cons hilt
        rw [hcur_tail] at hdrop
        exact (List.cons.inj hdrop).1.symm
      have hcur_drop1 : cur.drop (i + 1) = bs := by
        have hdrop := List.drop_eq_getElem_cons hilt
        rw [hcur_tail] at hdrop
        exact (List.cons.inj hdrop).2.symm
      unfold encodeChangedSpec at hmap
      split_ifs at hmap with hne
      · cases us with
        | nil => simp at hmap
        | cons u rest =>
          simp only [List.map_cons, List.cons.injEq, Prod.mk.injEq] at hmap
          rcases hmap with ⟨ ⟨ hrow, hid ⟩, hrest ⟩
          unfold patchListSpec
          simp only [hrow, hid, hilt, ↓reduceIte]
          have hset_len : (cur.set i n).length = (i + 1) + ns.length := by
            simp [List.length_set]; simp at hcur_len; omega
          have hset_drop : (cur.set i n).drop (i + 1) = bs := by
            rw [List.drop_set_of_lt (by omega), hcur_drop1]
          rw [ih (i + 1) (cur.set i n) ns rest hset_len hlen' hset_drop hrest]
          have htake : (cur.set i n).take (i + 1) = cur.take i ++ [n] := by
            apply List.ext_getElem
            · simp [List.length_take, List.length_set]; omega
            · intro k hk1 hk2
              by_cases hki : k < i
              · rw [List.getElem_take, List.getElem_set_ne (by omega : i ≠ k),
                  List.getElem_append_left (by simp [List.length_take]; omega), List.getElem_take]
              · have hke : k = i := by simp [List.length_take, List.length_set] at hk1; omega
                subst k
                rw [List.getElem_take, List.getElem_set_self,
                  List.getElem_append_right (by simp [List.length_take])]
                simp [List.length_take, Nat.min_eq_left (by omega : i ≤ cur.length)]
          rw [htake, List.append_assoc, List.singleton_append]
      · have hbn : b = n := by simp only [not_not] at hne; exact hne
        subst hbn
        have hcur_len1 : cur.length = (i + 1) + ns.length := by simp at hcur_len; omega
        rw [ih (i + 1) cur ns us hcur_len1 hlen' hcur_drop1 hmap]
        have htake : cur.take (i + 1) = cur.take i ++ [b] := by
          rw [List.take_succ_eq_append_getElem hilt, hcur_i]
        rw [htake, List.append_assoc, List.singleton_append]

/-- `BRIDGE-6`: after encoding `next` against `base` (starting with the client's
`mirror` equal to `base`) and applying the resulting updates to `mirror`, the
client succeeds and its mirrored row IDs equal `next` row-for-row. -/
theorem bridge_diff_apply_roundtrip (base next : Slice U64)
    (mirror : alloc.vec.Vec U64) (out : alloc.vec.Vec bridge.RowUpdate) (full : Bool)
    (hmirror : mirror.val = base.val)
    (hroom : next.val.length < Usize.max / 8) :
    (do
      let (ok1, out1) ← bridge.encode_row_diff base next full out
      let updates : Slice bridge.RowUpdate := alloc.vec.Vec.deref out1
      let (ok2, mirror1) ← bridge.apply_row_diff mirror (Slice.len next) full updates
      ok (ok1, ok2, mirror1)) ⦃ r =>
      r.1 = true ∧ r.2.1 = true ∧ r.2.2.val = next.val ⦄ := by
  step with bridge_encode_row_diff_spec base next full out as ⟨ ok1, out1, hout1 ⟩
  simp only [hroom, ↓reduceIte] at hout1
  rcases hout1 with ⟨ hok1, hmap ⟩
  let updates : Slice bridge.RowUpdate := alloc.vec.Vec.deref out1
  step with bridge_apply_row_diff_spec mirror (Slice.len next) full updates as
    ⟨ ok2, mirror1, hm1 ⟩
  have hlen_next : (Slice.len next).val = next.val.length := by scalar_tac
  have hto : updates.val = out1.val := by simp [updates, alloc.vec.Vec.deref]
  rw [hlen_next, hto] at hm1
  by_cases hfull_or_ne : full = true ∨ base.val.length ≠ next.val.length
  · simp only [hfull_or_ne, ↓reduceIte] at hmap
    have hulen : out1.val.length = next.val.length := by
      have := congrArg List.length hmap
      simp [encodeAllSpec_len] at this
      exact this
    have huval : updatesValidFrom next.val.length none out1.val = true := by
      have h0 : 0 + next.val.length = next.val.length := Nat.zero_add _
      rw [← h0]
      exact encodeAllSpec_valid 0 next.val out1.val none hmap (fun p hp => by cases hp)
    have hfull_m : full = true ∨ mirror.val.length ≠ next.val.length := by
      rw [hmirror]; exact hfull_or_ne
    have hcond : next.val.length < Usize.max / 8 ∧ out1.val.length < Usize.max / 8 ∧
        ((full = true ∨ mirror.val.length ≠ next.val.length) →
          out1.val.length = next.val.length) ∧
        updatesValidFrom next.val.length none out1.val = true :=
      ⟨ hroom, by omega, fun _ => hulen, huval ⟩
    simp only [hcond, ↓reduceIte, hfull_m] at hm1
    have hids : out1.val.map (fun u => u.id) = next.val := by
      have := congrArg (List.map Prod.snd) hmap
      simp [List.map_map, Function.comp_def, encodeAllSpec_snd] at this
      exact this
    exact ⟨ hok1, hm1.1, by rw [hm1.2, hids] ⟩
  · simp only [hfull_or_ne, ↓reduceIte] at hmap
    have hlen_eq : base.val.length = next.val.length := by
      by_contra hne; exact hfull_or_ne (Or.inr hne)
    have hulen_le : out1.val.length ≤ next.val.length := by
      have := congrArg List.length hmap
      simp at this
      rw [this]
      exact encodeChangedSpec_len_le 0 base.val next.val
    have huval : updatesValidFrom next.val.length none out1.val = true := by
      have h0 : 0 + next.val.length = next.val.length := Nat.zero_add _
      rw [← h0]
      exact encodeChangedSpec_valid 0 base.val next.val out1.val none hlen_eq hmap
        (fun p hp => by cases hp)
    have hnot_full_m : ¬ (full = true ∨ mirror.val.length ≠ next.val.length) := by
      rw [hmirror]; exact hfull_or_ne
    have hcond : next.val.length < Usize.max / 8 ∧ out1.val.length < Usize.max / 8 ∧
        ((full = true ∨ mirror.val.length ≠ next.val.length) →
          out1.val.length = next.val.length) ∧
        updatesValidFrom next.val.length none out1.val = true :=
      ⟨ hroom, by omega, fun h => absurd h hnot_full_m, huval ⟩
    simp only [hcond, ↓reduceIte, hnot_full_m] at hm1
    have hpatch : patchListSpec mirror.val out1.val = next.val := by
      have hp := patchListSpec_encodeChanged 0 mirror.val base.val next.val out1.val
        (by rw [hmirror, hlen_eq]; simp) hlen_eq (by simp [hmirror]) hmap
      simpa using hp
    exact ⟨ hok1, hm1.1, by rw [hm1.2, hpatch] ⟩

/-! ## `BRIDGE-6` (D-035): Facts delta & apply -/

/-- `bridge.diff_facts` is total and implements `BRIDGE-6` (D-035). -/
theorem bridge_diff_facts_spec (base_facts next_facts : U64)
    (has_base full next_nonempty : Bool) :
    bridge.diff_facts base_facts next_facts has_base full next_nonempty ⦃ r =>
      r = if next_nonempty = true ∧ (has_base = false ∨ full = true ∨ base_facts ≠ next_facts)
          then some next_facts
          else none ⦄ := by
  unfold bridge.diff_facts
  cases next_nonempty
  · simp [WP.spec_ok]
  · cases has_base
    · simp [WP.spec_ok]
    · cases full
      · by_cases heq : base_facts = next_facts <;>
          simp [WP.spec_ok, heq, bne_iff_ne]
      · simp [WP.spec_ok]

/-- `bridge.apply_facts` is total and implements `BRIDGE-6` (D-035). -/
theorem bridge_apply_facts_spec (cur_facts : U64) (frame_facts : Option U64) :
    bridge.apply_facts cur_facts frame_facts ⦃ r =>
      r = match frame_facts with
          | none => cur_facts
          | some next => next ⦄ := by
  unfold bridge.apply_facts
  cases frame_facts <;> simp [WP.spec_ok]

/-- `BRIDGE-6` (D-035): applying `diff_facts` to `base_facts` recovers
`next_facts` whenever `next_facts` is non-empty or unchanged. -/
theorem bridge_facts_roundtrip (base_facts next_facts : U64)
    (has_base full next_nonempty : Bool)
    (h : next_nonempty = true ∨ base_facts = next_facts) :
    (do
      let delta ← bridge.diff_facts base_facts next_facts has_base full next_nonempty
      bridge.apply_facts base_facts delta) ⦃ r => r = next_facts ⦄ := by
  step with bridge_diff_facts_spec base_facts next_facts has_base full next_nonempty as ⟨ d, hd ⟩
  step with bridge_apply_facts_spec base_facts d as ⟨ r, hr ⟩
  rw [hr, hd]
  split_ifs with hcond
  · rfl
  · rcases h with hne | heq
    · cases has_base <;> cases full
      · exact absurd ⟨ hne, Or.inl rfl ⟩ hcond
      · exact absurd ⟨ hne, Or.inl rfl ⟩ hcond
      · by_contra hne_f
        exact hcond ⟨ hne, Or.inr (Or.inr hne_f) ⟩
      · exact absurd ⟨ hne, Or.inr (Or.inl rfl) ⟩ hcond
    · exact heq

/-! ## `BRIDGE-9`: Clipboard read ticket -/

/-- `bridge.clipboard_begin_read` is total, enforces at most one pending read,
and allocates strictly monotonic IDs (`BRIDGE-9`). -/
theorem clipboard_begin_read_spec (ticket : bridge.ClipboardTicket) :
    bridge.clipboard_begin_read ticket ⦃ r =>
      if ticket.pending.isSome ∨ ticket.last_id.val = U64.max then
        r = none
      else
        ∃ next : bridge.ClipboardTicket, ∃ id : U64,
          r = some (next, id) ∧
          ticket.last_id.val < id.val ∧
          id.val = ticket.last_id.val + 1 ∧
          next.last_id = id ∧
          next.pending = some id ⦄ := by
  unfold bridge.clipboard_begin_read
  cases hp : ticket.pending
  · dsimp only
    split
    next hmax =>
      have hmax' : ticket.last_id.val = U64.max := by rw [hmax, bridge_u64_MAX_val]
      simp [WP.spec_ok, hmax']
    next hne =>
      have hne_max : ticket.last_id.val ≠ U64.max := by
        intro h; apply hne; apply UScalar.eq_of_val_eq; rw [h, bridge_u64_MAX_val]
      have hlt : ticket.last_id.val < U64.max := by scalar_tac
      step as ⟨ id, hid ⟩
      simp only [Option.isSome_none, Bool.false_eq_true, hne_max, or_self, ↓reduceIte]
      exact ⟨ _, id, rfl, by omega, by omega, rfl, rfl ⟩
  · simp [WP.spec_ok]

/-- `bridge.clipboard_accept_reply` is total: accepts and clears `pending` iff
`pending = some id`; stale IDs are rejected without mutating `ticket`
(`BRIDGE-9`). -/
theorem clipboard_accept_reply_spec (ticket : bridge.ClipboardTicket) (id : U64) :
    bridge.clipboard_accept_reply ticket id ⦃ r =>
      if ticket.pending = some id then
        r.1.last_id = ticket.last_id ∧ r.1.pending = none ∧ r.2 = true
      else
        r.1 = ticket ∧ r.2 = false ⦄ := by
  unfold bridge.clipboard_accept_reply
  cases hp : ticket.pending
  · simp [WP.spec_ok]
  · next current =>
    dsimp only
    split
    next heq =>
      subst heq
      simp [WP.spec_ok]
    next hne =>
      have hne' : some current ≠ some id := fun h => hne (Option.some.inj h)
      simp [WP.spec_ok, hne']

/-- `bridge.clipboard_abort_read` is total, clears `pending`, and preserves
`last_id` so aborted IDs are never reused (`BRIDGE-9`). -/
theorem clipboard_abort_read_spec (ticket : bridge.ClipboardTicket) :
    bridge.clipboard_abort_read ticket ⦃ r =>
      r.1.last_id = ticket.last_id ∧ r.1.pending = none ∧ r.2 = ticket.pending ⦄ := by
  unfold bridge.clipboard_abort_read
  simp [WP.spec_ok]

/-- `BRIDGE-9`: a reply carrying the ID of a timed-out/aborted clipboard read
is rejected both immediately after abort and after a subsequent read begins. -/
theorem clipboard_stale_reply_rejected (ticket : bridge.ClipboardTicket)
    (hnone : ticket.pending = none)
    (hcap : ticket.last_id.val + 2 ≤ U64.max) :
    (do
      let r1 ← bridge.clipboard_begin_read ticket
      match r1 with
      | none => ok (false, false)
      | some (t1, id1) =>
        let (t2, _) ← bridge.clipboard_abort_read t1
        let (_, acc_aborted) ← bridge.clipboard_accept_reply t2 id1
        let r2 ← bridge.clipboard_begin_read t2
        match r2 with
        | none => ok (acc_aborted, false)
        | some (t3, _) =>
          let (_, acc_next) ← bridge.clipboard_accept_reply t3 id1
          ok (acc_aborted, acc_next)) ⦃ r =>
      r.1 = false ∧ r.2 = false ⦄ := by
  step with clipboard_begin_read_spec ticket as ⟨ r1, hr1 ⟩
  have hok1 : ¬ (ticket.pending.isSome ∨ ticket.last_id.val = U64.max) := by
    simp [hnone]; omega
  simp only [hok1, ↓reduceIte] at hr1
  obtain ⟨ t1, id1, hr1_eq, _, hid1_eq, ht1_last, _ ⟩ := hr1
  subst hr1_eq
  dsimp only
  step with clipboard_abort_read_spec t1 as ⟨ t2, _, ht2_last, ht2_pend, _ ⟩
  step with clipboard_accept_reply_spec t2 id1 as ⟨ _, acc1, hacc1 ⟩
  simp only [ht2_pend, reduceCtorEq, ↓reduceIte] at hacc1
  step with clipboard_begin_read_spec t2 as ⟨ r2, hr2 ⟩
  have hok2 : ¬ (t2.pending.isSome ∨ t2.last_id.val = U64.max) := by
    simp [ht2_pend, ht2_last, ht1_last]; omega
  simp only [hok2, ↓reduceIte] at hr2
  obtain ⟨ t3, id2, hr2_eq, hid2_gt, _, _, ht3_pend ⟩ := hr2
  subst hr2_eq
  dsimp only
  step with clipboard_accept_reply_spec t3 id1 as ⟨ _, acc2, hacc2 ⟩
  have hne : some id2 ≠ some id1 := by
    intro h; have := Option.some.inj h; subst this
    rw [ht2_last, ht1_last] at hid2_gt; omega
  simp only [ht3_pend, hne, ↓reduceIte] at hacc2
  exact ⟨ hacc1.2, hacc2.2 ⟩

end Strop.Kernel
