import Aeneas
import Extracted.StropKernel

/-!
# Ring-0 scheduler ticket and per-target admission calculus (`#1144`)

Machine-checked totality and safety theorems over the Aeneas translation of
`crates/strop-kernel/src/tickets.rs`:
- `SCHED-1`: unique monotonic ticket IDs (`next_ticket_id_spec`) and at-most-once
  ending (`cancel_ticket_spec`, `end_ticket_spec`, `end_ticket_at_most_once`).
- `SCHED-2`: a `Read` finishes iff not cancelled and `holds == true`; a `Write`
  is never rejected by scope loss or shutdown (`end_ticket_read_and_write`).
- `SCHED-3`: after `finish`, no new `Read` is admitted (`can_issue_spec`) and
  every open `Read` is marked cancelled while `Write` is untouched
  (`finish_ticket_spec`).
- `SCHED-4` / `SCHED-14`: `accept_chunk` rejects closed or cancelled tickets
  (`accept_chunk_spec`).
- `SCHED-13`: per-target admission (`admit_slot_spec`, `defer_slot_spec`,
  `land_slot_spec`, `remove_slot_spec`).
-/

namespace Strop.Kernel

open Aeneas Aeneas.Std Result strop_kernel

deriving instance DecidableEq for tickets.TicketClass

private theorem u64_MAX_val : (core.num.U64.MAX).val = U64.max := by
  simp [core.num.U64.MAX, U64.rMax, U64.max_eq]

/-! ## Ticket lifecycle (`SCHED-1`..`SCHED-4`, `SCHED-14`) -/

/-- `tickets.can_issue` is total: after `finish`, no new `Read` is admitted
while `Write` remains allowed (`SCHED-3`). -/
theorem can_issue_spec (finishing : Bool) (cls : tickets.TicketClass) :
    tickets.can_issue finishing cls ⦃ r =>
      r = match cls with
          | .Read => !finishing
          | .Write => true ⦄ := by
  unfold tickets.can_issue
  cases cls <;> cases finishing <;> simp [WP.spec_ok]

/-- `tickets.next_ticket_id` is total, strictly monotonic, and fails only at
`u64::MAX` (`SCHED-1`). -/
theorem next_ticket_id_spec (last_id : U64) :
    tickets.next_ticket_id last_id ⦃ r =>
      if last_id.val = U64.max then
        r = none
      else
        ∃ next : U64, r = some next ∧ last_id.val < next.val ∧ next.val = last_id.val + 1 ⦄ := by
  unfold tickets.next_ticket_id
  split
  next heq =>
    have hmax : last_id.val = U64.max := by rw [heq, u64_MAX_val]
    simp [WP.spec_ok, hmax]
  next hne =>
    have hne_max : last_id.val ≠ U64.max := by
      intro h; apply hne; apply UScalar.eq_of_val_eq; rw [h, u64_MAX_val]
    have hlt : last_id.val < U64.max := by scalar_tac
    step as ⟨ i, hi ⟩
    simp only [hne_max, ↓reduceIte]
    exact ⟨ i, rfl, by omega, by omega ⟩

/-- `tickets.cancel_ticket` is total, marks an open ticket cancelled without
closing it, and leaves a closed ticket unchanged (`SCHED-1`). -/
theorem cancel_ticket_spec (state : tickets.TicketState) :
    tickets.cancel_ticket state ⦃ r =>
      if state.open = true then
        r.1.class = state.class ∧ r.1.open = true ∧ r.1.cancelled = true ∧ r.2 = true
      else
        r.1 = state ∧ r.2 = false ⦄ := by
  unfold tickets.cancel_ticket
  cases state.open <;> simp [WP.spec_ok]

/-- `tickets.finish_ticket` is total: shutdown cancels every open uncancelled
`Read` and leaves `Write`, closed, and already-cancelled tickets untouched
(`SCHED-2`, `SCHED-3`). -/
theorem finish_ticket_spec (state : tickets.TicketState) :
    tickets.finish_ticket state ⦃ r =>
      if state.open = true ∧ state.cancelled = false ∧ state.class = .Read then
        r.1.class = .Read ∧ r.1.open = true ∧ r.1.cancelled = true ∧ r.2 = true
      else
        r.1 = state ∧ r.2 = false ⦄ := by
  unfold tickets.finish_ticket
  cases state.open <;> cases state.cancelled <;> cases state.class <;> simp [WP.spec_ok]

/-- `tickets.end_ticket` is total and implements the exact `SCHED-1`..`SCHED-3`
outcome table. -/
theorem end_ticket_spec (state : tickets.TicketState) (outcome : tickets.OutcomeKind)
    (holds : Bool) :
    tickets.end_ticket state outcome holds ⦃ r =>
      if state.open = false then
        r.1 = state ∧ r.2 = none
      else
        r.1.class = state.class ∧ r.1.open = false ∧ r.1.cancelled = state.cancelled ∧
        r.2 = some (match outcome with
          | .Cancelled => .Cancelled
          | .Success | .Failed =>
            match state.class with
            | .Write => .Finished
            | .Read =>
              if state.cancelled then .Cancelled
              else if holds then .Finished
              else .Rejected) ⦄ := by
  unfold tickets.end_ticket
  cases state.open <;> cases outcome <;> cases state.class <;>
    cases state.cancelled <;> cases holds <;> simp [WP.spec_ok]

/-- `SCHED-1`: a ticket ends at most once — calling `end_ticket` a second time
after any first `end_ticket` always yields `none`. -/
theorem end_ticket_at_most_once (state : tickets.TicketState)
    (o1 o2 : tickets.OutcomeKind) (h1 h2 : Bool) :
    (do
      let (s1, _) ← tickets.end_ticket state o1 h1
      tickets.end_ticket s1 o2 h2) ⦃ r =>
      r.1.open = false ∧ r.2 = none ⦄ := by
  step with end_ticket_spec state o1 h1 as ⟨ s1, e1, hs1 ⟩
  have hclosed : s1.open = false := by
    cases hopen : state.open
    · simp only [hopen, ↓reduceIte] at hs1; rw [hs1.1]; exact hopen
    · simp only [hopen, Bool.true_eq_false, ↓reduceIte] at hs1; exact hs1.2.1
  step with end_ticket_spec s1 o2 h2 as ⟨ r2, hr2 ⟩
  simp only [hclosed, ↓reduceIte] at hr2
  exact ⟨ by rw [hr2.1]; exact hclosed, hr2.2 ⟩

/-- `SCHED-2` & `SCHED-3`: for a non-cancelled outcome on an open ticket, a `Read`
finishes iff `!state.cancelled ∧ holds = true`, while a `Write` always finishes
even after `finish_ticket` or scope loss (`holds = false`). -/
theorem end_ticket_read_and_write (state : tickets.TicketState) (outcome : tickets.OutcomeKind)
    (holds : Bool) (hopen : state.open = true) (hnotc : outcome ≠ .Cancelled) :
    tickets.end_ticket state outcome holds ⦃ r =>
      (state.class = .Write → r.2 = some .Finished) ∧
      (state.class = .Read → (r.2 = some .Finished ↔ state.cancelled = false ∧ holds = true)) ⦄ := by
  apply WP.spec_mono (end_ticket_spec state outcome holds)
  intro r hr
  simp only [hopen, Bool.true_eq_false, ↓reduceIte] at hr
  rcases hr with ⟨ _, _, _, hend ⟩
  rw [hend]
  cases outcome
  · cases state.class <;> cases state.cancelled <;> cases holds <;> simp
  · cases state.class <;> cases state.cancelled <;> cases holds <;> simp
  · exact absurd rfl hnotc

/-- `SCHED-4` / `SCHED-14`: `tickets.accept_chunk` returns `true` iff the ticket
is open and not cancelled. -/
theorem accept_chunk_spec (state : tickets.TicketState) :
    tickets.accept_chunk state ⦃ r =>
      r = (state.open && !state.cancelled) ⦄ := by
  unfold tickets.accept_chunk
  cases state.open <;> cases state.cancelled <;> simp [WP.spec_ok]

/-! ## Per-target admission (`SCHED-13`) -/

/-- `tickets.admit_slot` is total, installs `request` as the sole live holder,
and reports any displaced prior holder (`SCHED-13`). -/
theorem admit_slot_spec (slot : tickets.TargetSlot) (request : U64) :
    tickets.admit_slot slot request ⦃ r =>
      r.1.live_request = some request ∧
      r.1.deferred = slot.deferred ∧
      r.2 = slot.live_request ⦄ := by
  unfold tickets.admit_slot
  simp [WP.spec_ok]

/-- `tickets.defer_slot` is total, sets `deferred = true`, and preserves
`live_request` (`SCHED-13`). -/
theorem defer_slot_spec (slot : tickets.TargetSlot) :
    tickets.defer_slot slot ⦃ r =>
      r.live_request = slot.live_request ∧ r.deferred = true ⦄ := by
  unfold tickets.defer_slot
  simp [WP.spec_ok]

/-- `tickets.land_slot` is total: stale request IDs leave `slot` unchanged and
return `none`; the live request clears the slot and returns `some slot.deferred`
(`SCHED-13`). -/
theorem land_slot_spec (slot : tickets.TargetSlot) (request : U64) :
    tickets.land_slot slot request ⦃ r =>
      if slot.live_request = some request then
        r.1.live_request = none ∧ r.1.deferred = false ∧ r.2 = some slot.deferred
      else
        r.1 = slot ∧ r.2 = none ⦄ := by
  unfold tickets.land_slot
  cases hlive : slot.live_request
  · simp [WP.spec_ok]
  · next current =>
    dsimp only
    split
    next heq =>
      subst heq
      simp [WP.spec_ok]
    next hne =>
      have hne' : some current ≠ some request := fun h => hne (Option.some.inj h)
      simp [WP.spec_ok, hne']

/-- `tickets.remove_slot` is total, clears both `live_request` and `deferred`,
and returns any displaced live request (`SCHED-13`). -/
theorem remove_slot_spec (slot : tickets.TargetSlot) :
    tickets.remove_slot slot ⦃ r =>
      r.1.live_request = none ∧ r.1.deferred = false ∧ r.2 = slot.live_request ⦄ := by
  unfold tickets.remove_slot
  simp [WP.spec_ok]

end Strop.Kernel
