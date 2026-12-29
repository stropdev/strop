import Aeneas
import Extracted.StropKernel

/-!
# Ring-0 grammar span lowering (`#1143`)

Machine-checked totality, bounds, forcing involution, exclusive-linewise rule,
charwise containment, and exact functional specifications over the Aeneas
translation of `crates/strop-kernel/src/grammar.rs`.
-/

namespace Strop.Kernel

open Aeneas Aeneas.Std Result strop_kernel

deriving instance BEq, DecidableEq for grammar.SpanKind
deriving instance BEq, DecidableEq for grammar.ForceKind

/-! ## Pure specifications -/

def applyForceSpec (kind : grammar.SpanKind) (force : grammar.ForceKind) : grammar.SpanKind :=
  match force with
  | .None => kind
  | .Linewise => .Linewise
  | .Charwise =>
    match kind with
    | .Exclusive => .Inclusive
    | .Inclusive => .Exclusive
    | .Linewise => .Exclusive

def exclusiveLinewiseSpec (raw : grammar.RawSpan) (forced : grammar.SpanKind)
    (op : grammar.OpFlags) (facts : grammar.OperatedFacts) :
    grammar.SpanKind × Nat × Bool × Bool :=
  if op.has_op && !raw.is_object && (forced == .Exclusive) && facts.multiline &&
      facts.end_at_line_start then
    if facts.start_in_indent then
      (.Linewise, facts.prev_line_start.val, true, true)
    else if facts.prev_line_nonempty then
      (.Inclusive, facts.prev_line_last_char.val, false, true)
    else
      (.Exclusive, facts.prev_line_start.val, false, true)
  else
    (forced, raw.end.val, false, false)

def pastAndBlanksSpec (kind : grammar.SpanKind) (eff_end : Nat) (backed_up : Bool)
    (facts : grammar.OperatedFacts) : Nat × Bool :=
  let eff_end_line_end := if backed_up then facts.prev_line_end.val else facts.end_line_end.val
  if (kind == .Inclusive) && decide (eff_end < eff_end_line_end) then
    if backed_up then (facts.prev_end_cluster_end.val, facts.prev_trailing_blanks_incl)
    else (facts.end_cluster_end.val, facts.trailing_blanks_after_cluster)
  else if backed_up then
    (eff_end, facts.prev_trailing_blanks_excl)
  else
    (eff_end, facts.trailing_blanks_after_end)

def deletePromoteSpec (kind : grammar.SpanKind) (force : grammar.ForceKind)
    (op : grammar.OpFlags) (eff_multiline start_in_indent trailing_blanks : Bool) :
    grammar.SpanKind :=
  if op.has_op && op.is_delete && (force == .None) && !(kind == .Linewise) &&
      eff_multiline && start_in_indent && trailing_blanks then
    .Linewise
  else
    kind

def materializeSpanSpec (kind : grammar.SpanKind)
    (origin eff_end past start_line_start eff_after_end_line buf_len : Nat) :
    Nat × Nat × Bool × Bool :=
  match kind with
  | .Linewise =>
    let s := min start_line_start buf_len
    let e := max (min eff_after_end_line buf_len) s
    (s, e, true, false)
  | .Inclusive =>
    let e := max (min past buf_len) origin
    (origin, e, false, true)
  | .Exclusive =>
    let e := max (min eff_end buf_len) origin
    (origin, e, false, false)

def operatedSpanSpec (raw : grammar.RawSpan) (force : grammar.ForceKind)
    (op : grammar.OpFlags) (facts : grammar.OperatedFacts) :
    Nat × Nat × Bool × Bool × Nat × Bool :=
  let forced := applyForceSpec raw.kind force
  let (kind_after_excl, eff_end, end_adjusted, backed_up) :=
    exclusiveLinewiseSpec raw forced op facts
  let kind_after_on_lines :=
    if op.has_op && op.on_lines then .Linewise else kind_after_excl
  let eff_after_end_line :=
    if backed_up then facts.prev_after_end_line.val else facts.after_end_line.val
  let eff_multiline :=
    if backed_up then facts.prev_multiline else facts.multiline
  let (past, trailing_blanks) := pastAndBlanksSpec kind_after_on_lines eff_end backed_up facts
  let final_kind := deletePromoteSpec kind_after_on_lines force op eff_multiline
    facts.start_in_indent trailing_blanks
  let origin := min raw.start.val facts.buf_len.val
  let (base_start, base_end, base_linewise, base_inclusive) :=
    materializeSpanSpec final_kind origin eff_end past
      facts.start_line_start.val eff_after_end_line facts.buf_len.val
  if op.has_op && op.is_case_op && (raw.kind == .Exclusive) &&
      decide (base_start = base_end) && facts.start_at_line_start then
    let patch_end :=
      if facts.start_line_is_zero then min facts.start_next_char_end.val facts.start_line_end.val
      else facts.start_line_end.val
    let e := max (min patch_end facts.buf_len.val) origin
    (origin, e, false, false, origin, end_adjusted)
  else
    (base_start, base_end, base_linewise, base_inclusive, origin, end_adjusted)

def visualSpanSpec (anchor head : Nat) (mode : grammar.VisualMode) (facts : grammar.VisualFacts) :
    Nat × Nat × Bool × Bool :=
  match mode with
  | .Linewise =>
    let s := min facts.first_line_start.val facts.buf_len.val
    let e := max (min facts.after_last_line.val facts.buf_len.val) s
    (s, e, true, false)
  | .Charwise =>
    let s := min (min anchor head) facts.buf_len.val
    let last := min (max anchor head) facts.buf_len.val
    let raw_e :=
      if facts.at_buffer_end then last
      else if facts.at_line_end then facts.next_line_start.val
      else facts.next_char_end.val
    let e := max (min raw_e facts.buf_len.val) s
    (s, e, false, true)

def objectSelectionSpec (start finish : Nat) (kind : grammar.SpanKind)
    (prev_char buf_len : Nat) : Option (Nat × Nat × Bool) :=
  let s := min start buf_len
  match kind with
  | .Linewise => some (s, min finish buf_len, true)
  | .Inclusive => some (s, min finish buf_len, false)
  | .Exclusive =>
    if finish > start then some (s, min prev_char buf_len, false) else none

/-! ## Helper lemmas -/

private theorem min_usize_spec (a b : Usize) :
    grammar.min_usize a b ⦃ r => r.val = min a.val b.val ⦄ := by
  unfold grammar.min_usize
  split <;> simp only [WP.spec_ok] <;> scalar_tac

private theorem max_usize_spec (a b : Usize) :
    grammar.max_usize a b ⦃ r => r.val = max a.val b.val ⦄ := by
  unfold grammar.max_usize
  split <;> simp only [WP.spec_ok] <;> scalar_tac

private theorem is_exclusive_spec (kind : grammar.SpanKind) :
    grammar.is_exclusive kind ⦃ r => r = (kind == .Exclusive) ⦄ := by
  unfold grammar.is_exclusive; cases kind <;> simp only [WP.spec_ok] <;> decide

private theorem is_inclusive_spec (kind : grammar.SpanKind) :
    grammar.is_inclusive kind ⦃ r => r = (kind == .Inclusive) ⦄ := by
  unfold grammar.is_inclusive; cases kind <;> simp only [WP.spec_ok] <;> decide

private theorem is_linewise_spec (kind : grammar.SpanKind) :
    grammar.is_linewise kind ⦃ r => r = (kind == .Linewise) ⦄ := by
  unfold grammar.is_linewise; cases kind <;> simp only [WP.spec_ok] <;> decide

private theorem is_force_none_spec (force : grammar.ForceKind) :
    grammar.is_force_none force ⦃ r => r = (force == .None) ⦄ := by
  unfold grammar.is_force_none; cases force <;> simp only [WP.spec_ok] <;> decide

/-! ## Forcing -/

/-- `grammar.apply_force` is total and implements `applyForceSpec` (`#1143`). -/
theorem apply_force_spec (kind : grammar.SpanKind) (force : grammar.ForceKind) :
    grammar.apply_force kind force ⦃ r => r = applyForceSpec kind force ⦄ := by
  unfold grammar.apply_force applyForceSpec
  cases force <;> cases kind <;> simp only [WP.spec_ok]

/-- `ForceKind.Charwise` swaps `Exclusive ↔ Inclusive` and is involutive on
charwise kinds (`#1143`). -/
theorem apply_force_charwise_involution (kind : grammar.SpanKind) :
    (do
      let k1 ← grammar.apply_force kind .Charwise
      grammar.apply_force k1 .Charwise) ⦃ r =>
      (kind = .Exclusive → r = .Exclusive) ∧
      (kind = .Inclusive → r = .Inclusive) ∧
      (kind = .Linewise → r = .Inclusive) ⦄ := by
  step with apply_force_spec kind .Charwise as ⟨ k1, hk1 ⟩
  step with apply_force_spec k1 .Charwise as ⟨ k2, hk2 ⟩
  subst k1 k2
  cases kind <;> simp [applyForceSpec]

/-! ## Operator-motion lowering helpers -/

private theorem exclusive_linewise_step_spec (raw : grammar.RawSpan) (forced : grammar.SpanKind)
    (op : grammar.OpFlags) (facts : grammar.OperatedFacts) :
    grammar.exclusive_linewise_step raw forced op facts ⦃ r =>
      let exp := exclusiveLinewiseSpec raw forced op facts
      r.1 = exp.1 ∧ r.2.1.val = exp.2.1 ∧ r.2.2.1 = exp.2.2.1 ∧ r.2.2.2 = exp.2.2.2 ⦄ := by
  unfold grammar.exclusive_linewise_step exclusiveLinewiseSpec
  cases op.has_op
  · simp [WP.spec_ok]
  · cases raw.is_object
    · simp only [Bool.false_eq_true, ↓reduceIte, Bool.not_false, Bool.true_and]
      step with is_exclusive_spec forced as ⟨ bex, hbex ⟩
      subst bex
      cases forced
      · have hte : (grammar.SpanKind.Exclusive == grammar.SpanKind.Exclusive) = true := by decide
        cases facts.multiline <;> cases facts.end_at_line_start <;>
          cases facts.start_in_indent <;> cases facts.prev_line_nonempty <;>
          simp [hte, WP.spec_ok]
      · have hne : (grammar.SpanKind.Inclusive == grammar.SpanKind.Exclusive) = false := by decide
        simp [hne, WP.spec_ok]
      · have hne : (grammar.SpanKind.Linewise == grammar.SpanKind.Exclusive) = false := by decide
        simp [hne, WP.spec_ok]
    · simp [WP.spec_ok]

private theorem past_and_blanks_spec (kind : grammar.SpanKind) (eff_end : Usize)
    (backed_up : Bool) (facts : grammar.OperatedFacts) :
    grammar.past_and_blanks kind eff_end backed_up facts ⦃ r =>
      let exp := pastAndBlanksSpec kind eff_end.val backed_up facts
      r.1.val = exp.1 ∧ r.2 = exp.2 ⦄ := by
  unfold grammar.past_and_blanks pastAndBlanksSpec
  cases backed_up
  · simp only [Bool.false_eq_true, ↓reduceIte, bind_ok]
    step with is_inclusive_spec kind as ⟨ bincl, hbincl ⟩
    subst bincl
    cases kind
    · have hf : (grammar.SpanKind.Exclusive == grammar.SpanKind.Inclusive) = false := by decide
      simp [hf, WP.spec_ok]
    · have ht : (grammar.SpanKind.Inclusive == grammar.SpanKind.Inclusive) = true := by decide
      simp only [ht, ↓reduceIte, Bool.true_and]
      split
      next hlt =>
        have hlt' : eff_end.val < facts.end_line_end.val := by scalar_tac
        simp [hlt', WP.spec_ok]
      next hge =>
        have hge' : ¬ eff_end.val < facts.end_line_end.val := by scalar_tac
        simp [hge', WP.spec_ok]
    · have hf : (grammar.SpanKind.Linewise == grammar.SpanKind.Inclusive) = false := by decide
      simp [hf, WP.spec_ok]
  · simp only [↓reduceIte, bind_ok]
    step with is_inclusive_spec kind as ⟨ bincl, hbincl ⟩
    subst bincl
    cases kind
    · have hf : (grammar.SpanKind.Exclusive == grammar.SpanKind.Inclusive) = false := by decide
      simp [hf, WP.spec_ok]
    · have ht : (grammar.SpanKind.Inclusive == grammar.SpanKind.Inclusive) = true := by decide
      simp only [ht, ↓reduceIte, Bool.true_and]
      split
      next hlt =>
        have hlt' : eff_end.val < facts.prev_line_end.val := by scalar_tac
        simp [hlt', WP.spec_ok]
      next hge =>
        have hge' : ¬ eff_end.val < facts.prev_line_end.val := by scalar_tac
        simp [hge', WP.spec_ok]
    · have hf : (grammar.SpanKind.Linewise == grammar.SpanKind.Inclusive) = false := by decide
      simp [hf, WP.spec_ok]

private theorem delete_promote_spec (kind : grammar.SpanKind) (force : grammar.ForceKind)
    (op : grammar.OpFlags) (eff_multiline start_in_indent trailing_blanks : Bool) :
    grammar.delete_promote kind force op eff_multiline start_in_indent trailing_blanks ⦃ r =>
      r = deletePromoteSpec kind force op eff_multiline start_in_indent trailing_blanks ⦄ := by
  unfold grammar.delete_promote deletePromoteSpec
  cases op.has_op
  · simp [WP.spec_ok]
  · cases op.is_delete
    · simp [WP.spec_ok]
    · simp only [↓reduceIte, Bool.true_and]
      step with is_force_none_spec force as ⟨ bfn, hbfn ⟩
      subst bfn
      cases force
      · have hfn : (grammar.ForceKind.None == grammar.ForceKind.None) = true := by decide
        simp only [hfn, ↓reduceIte, Bool.true_and]
        step with is_linewise_spec kind as ⟨ blw, hblw ⟩
        subst blw
        cases kind
        · have hf : (grammar.SpanKind.Exclusive == grammar.SpanKind.Linewise) = false := by decide
          cases eff_multiline <;> cases start_in_indent <;> cases trailing_blanks <;>
            simp [hf, WP.spec_ok]
        · have hf : (grammar.SpanKind.Inclusive == grammar.SpanKind.Linewise) = false := by decide
          cases eff_multiline <;> cases start_in_indent <;> cases trailing_blanks <;>
            simp [hf, WP.spec_ok]
        · have ht : (grammar.SpanKind.Linewise == grammar.SpanKind.Linewise) = true := by decide
          simp [ht, WP.spec_ok]
      · have hf : (grammar.ForceKind.Charwise == grammar.ForceKind.None) = false := by decide
        simp [hf, WP.spec_ok]
      · have hf : (grammar.ForceKind.Linewise == grammar.ForceKind.None) = false := by decide
        simp [hf, WP.spec_ok]

private theorem materialize_span_spec (kind : grammar.SpanKind)
    (origin eff_end past start_line_start eff_after_end_line buf_len : Usize) :
    grammar.materialize_span kind origin eff_end past start_line_start eff_after_end_line buf_len ⦃ r =>
      let exp := materializeSpanSpec kind origin.val eff_end.val past.val
        start_line_start.val eff_after_end_line.val buf_len.val
      r.1.val = exp.1 ∧ r.2.1.val = exp.2.1 ∧ r.2.2.1 = exp.2.2.1 ∧ r.2.2.2 = exp.2.2.2 ⦄ := by
  unfold grammar.materialize_span materializeSpanSpec
  cases kind
  · step with min_usize_spec eff_end buf_len as ⟨ i, hi ⟩
    step with max_usize_spec i origin as ⟨ e, he ⟩
    simp [he, hi]
  · step with min_usize_spec past buf_len as ⟨ i, hi ⟩
    step with max_usize_spec i origin as ⟨ e, he ⟩
    simp [he, hi]
  · step with min_usize_spec start_line_start buf_len as ⟨ s, hs ⟩
    step with min_usize_spec eff_after_end_line buf_len as ⟨ i, hi ⟩
    step with max_usize_spec i s as ⟨ e, he ⟩
    simp [hs, he, hi]

/-! ## `operated_span` -/

/-- `grammar.operated_span` is total and implements `operatedSpanSpec` (`#1143`). -/
theorem operated_span_spec (raw : grammar.RawSpan) (force : grammar.ForceKind)
    (op : grammar.OpFlags) (facts : grammar.OperatedFacts) :
    grammar.operated_span raw force op facts ⦃ r =>
      let exp := operatedSpanSpec raw force op facts
      r.start.val = exp.1 ∧
      r.end.val = exp.2.1 ∧
      r.linewise = exp.2.2.1 ∧
      r.inclusive = exp.2.2.2.1 ∧
      r.origin.val = exp.2.2.2.2.1 ∧
      r.end_adjusted = exp.2.2.2.2.2 ⦄ := by
  unfold grammar.operated_span operatedSpanSpec
  step with apply_force_spec raw.kind force as ⟨ forced, hforced ⟩
  step with exclusive_linewise_step_spec raw forced op facts as
    ⟨ k_excl, eff_end, end_adj, backed_up, hk_excl, heff_end, hend_adj, hbacked ⟩
  have h_on_lines :
      (if op.has_op = true then
        if op.on_lines = true then ok grammar.SpanKind.Linewise else ok k_excl
      else ok k_excl) ⦃ k =>
        k = (if op.has_op && op.on_lines then grammar.SpanKind.Linewise else k_excl) ⦄ := by
    cases op.has_op <;> cases op.on_lines <;> simp [WP.spec_ok]
  step with h_on_lines as ⟨ k_ol, hk_ol ⟩
  have h_after :
      (if backed_up = true then ok facts.prev_after_end_line else ok facts.after_end_line) ⦃ a =>
        a.val = (if backed_up then facts.prev_after_end_line.val else facts.after_end_line.val) ⦄ := by
    cases backed_up <;> simp [WP.spec_ok]
  step with h_after as ⟨ eff_after, heff_after ⟩
  have h_mul :
      (if backed_up = true then ok facts.prev_multiline else ok facts.multiline) ⦃ m =>
        m = (if backed_up then facts.prev_multiline else facts.multiline) ⦄ := by
    cases backed_up <;> simp [WP.spec_ok]
  step with h_mul as ⟨ eff_mul, heff_mul ⟩
  step with past_and_blanks_spec k_ol eff_end backed_up facts as ⟨ past, tblanks, hpast, htblanks ⟩
  step with delete_promote_spec k_ol force op eff_mul facts.start_in_indent tblanks as ⟨ fk, hfk ⟩
  step with min_usize_spec raw.start facts.buf_len as ⟨ origin, horigin ⟩
  step with materialize_span_spec fk origin eff_end past facts.start_line_start eff_after facts.buf_len as
    ⟨ bs, be, blw, bincl, hbs, hbe, hblw, hbincl ⟩
  subst hforced hk_excl hend_adj hbacked hk_ol heff_mul htblanks hfk hblw hbincl
  simp only [heff_end, heff_after, hpast, horigin] at hbs hbe ⊢
  cases hhas : op.has_op
  · simp [hhas, WP.spec_ok, hbs, hbe, horigin]
  · cases hcase : op.is_case_op
    · simp [hhas, WP.spec_ok, hbs, hbe, horigin]
    · simp only [↓reduceIte, Bool.true_and]
      step with is_exclusive_spec raw.kind as ⟨ bex, hbex ⟩
      subst bex
      cases hkind : raw.kind
      · have htx : (grammar.SpanKind.Exclusive == grammar.SpanKind.Exclusive) = true := by decide
        simp only [hhas, hkind, htx, ↓reduceIte, Bool.true_and] at hbs hbe ⊢
        split
        next heq =>
          have heq_val : bs.val = be.val := congrArg UScalar.val heq
          rw [hbs, hbe] at heq_val
          simp only [heq_val, decide_true, Bool.true_and]
          cases hsat : facts.start_at_line_start
          · simp [WP.spec_ok, hbs, hbe, heq_val, horigin]
          · simp only [↓reduceIte]
            have hpatch :
                (if facts.start_line_is_zero = true then
                  grammar.min_usize facts.start_next_char_end facts.start_line_end
                else ok facts.start_line_end) ⦃ p =>
                  p.val = (if facts.start_line_is_zero then
                    min facts.start_next_char_end.val facts.start_line_end.val
                  else facts.start_line_end.val) ⦄ := by
              cases facts.start_line_is_zero
              · simp [WP.spec_ok]
              · simpa using min_usize_spec facts.start_next_char_end facts.start_line_end
            step with hpatch as ⟨ patch_end, hpatch_end ⟩
            step with min_usize_spec patch_end facts.buf_len as ⟨ i, hi ⟩
            step with max_usize_spec i origin as ⟨ e, he ⟩
            simp [horigin, he, hi, hpatch_end]
        next hne =>
          have hne_val : bs.val ≠ be.val := by
            intro hv; apply hne; exact UScalar.eq_of_val_eq hv
          rw [hbs, hbe] at hne_val
          simp [hne_val, WP.spec_ok, hbs, hbe, horigin]
      · have hf : (grammar.SpanKind.Inclusive == grammar.SpanKind.Exclusive) = false := by decide
        simp [hhas, hkind, hf, WP.spec_ok, hbs, hbe, horigin]
      · have hf : (grammar.SpanKind.Linewise == grammar.SpanKind.Exclusive) = false := by decide
        simp [hhas, hkind, hf, WP.spec_ok, hbs, hbe, horigin]

/-- `operated_span` unconditionally produces a valid, in-bounds span
`start ≤ end ≤ buf_len` (`#1143`). -/
theorem operated_span_bounds (raw : grammar.RawSpan) (force : grammar.ForceKind)
    (op : grammar.OpFlags) (facts : grammar.OperatedFacts) :
    grammar.operated_span raw force op facts ⦃ r =>
      r.start.val ≤ r.end.val ∧ r.end.val ≤ facts.buf_len.val ⦄ := by
  apply WP.spec_mono (operated_span_spec raw force op facts)
  intro r ⟨ hs, he, _, _, _, _ ⟩
  rw [hs, he]
  unfold operatedSpanSpec
  dsimp only
  split_ifs
  all_goals dsimp only
  all_goals try omega
  all_goals (unfold materializeSpanSpec; cases deletePromoteSpec _ _ _ _ _ _ <;> dsimp only <;> omega)

/-- Exclusive-linewise promotion (`end_adjusted = true`) fires iff an operator
runs on a non-object span whose forced kind is `Exclusive`, spanning multiple
lines, ending at column 0, with `start_in_indent` (`#1143`). -/
theorem operated_span_exclusive_linewise (raw : grammar.RawSpan) (force : grammar.ForceKind)
    (op : grammar.OpFlags) (facts : grammar.OperatedFacts) :
    grammar.operated_span raw force op facts ⦃ r =>
      r.end_adjusted = true ↔
        (op.has_op = true ∧ raw.is_object = false ∧
         applyForceSpec raw.kind force = .Exclusive ∧
         facts.multiline = true ∧ facts.end_at_line_start = true ∧
         facts.start_in_indent = true) ⦄ := by
  apply WP.spec_mono (operated_span_spec raw force op facts)
  intro r ⟨ _, _, _, _, _, hadj ⟩
  rw [hadj]
  unfold operatedSpanSpec
  dsimp only
  have h1 : (grammar.SpanKind.Exclusive == grammar.SpanKind.Exclusive) = true := by decide
  have h2 : (grammar.SpanKind.Inclusive == grammar.SpanKind.Exclusive) = false := by decide
  have h3 : (grammar.SpanKind.Linewise == grammar.SpanKind.Exclusive) = false := by decide
  split_ifs <;>
  · dsimp only
    unfold exclusiveLinewiseSpec
    cases op.has_op <;> cases raw.is_object <;> cases applyForceSpec raw.kind force <;>
      cases facts.multiline <;> cases facts.end_at_line_start <;>
      cases facts.start_in_indent <;> cases facts.prev_line_nonempty <;> simp [h1, h2, h3]

/-- A non-backed-up charwise `operated_span` result covers `[raw.start, raw.end)`
whenever the input span and buffer line/cluster facts are well-ordered within
`buf_len` (`#1143`). -/
theorem operated_span_charwise_contains (raw : grammar.RawSpan) (force : grammar.ForceKind)
    (op : grammar.OpFlags) (facts : grammar.OperatedFacts)
    (h_no_backup : (exclusiveLinewiseSpec raw (applyForceSpec raw.kind force) op facts).2.2.2 = false)
    (h_ord : raw.start.val ≤ raw.end.val)
    (h_fit : raw.end.val ≤ facts.buf_len.val)
    (h_line_lo : facts.start_line_start.val ≤ raw.start.val)
    (h_line_hi : raw.end.val ≤ facts.after_end_line.val)
    (h_cluster : raw.end.val < facts.end_line_end.val → raw.end.val ≤ facts.end_cluster_end.val) :
    grammar.operated_span raw force op facts ⦃ r =>
      r.linewise = false → r.start.val = raw.start.val ∧ raw.end.val ≤ r.end.val ⦄ := by
  apply WP.spec_mono (operated_span_spec raw force op facts)
  intro r ⟨ hs, he, hlw, _, _, _ ⟩ hnotlw
  rw [hs, he]
  rw [hlw] at hnotlw
  unfold operatedSpanSpec at hnotlw ⊢
  dsimp only at hnotlw ⊢
  have hex_nb :
      exclusiveLinewiseSpec raw (applyForceSpec raw.kind force) op facts =
        (applyForceSpec raw.kind force, raw.end.val, false, false) := by
    unfold exclusiveLinewiseSpec at h_no_backup ⊢
    split_ifs at h_no_backup ⊢ <;> simp_all
  rw [hex_nb] at hnotlw ⊢
  simp only [Bool.false_eq_true, ↓reduceIte] at hnotlw ⊢
  have horig : min raw.start.val facts.buf_len.val = raw.start.val := by omega
  generalize hk_ol :
    (if op.has_op && op.on_lines then grammar.SpanKind.Linewise
      else applyForceSpec raw.kind force) = k_ol at hnotlw ⊢
  have hpast_ge : raw.end.val ≤ (pastAndBlanksSpec k_ol raw.end.val false facts).1 := by
    unfold pastAndBlanksSpec
    simp only [Bool.false_eq_true, ↓reduceIte]
    by_cases hcond : ((k_ol == grammar.SpanKind.Inclusive) && decide (raw.end.val < facts.end_line_end.val)) = true
    · simp only [hcond, ↓reduceIte]
      simp only [Bool.and_eq_true, decide_eq_true_eq] at hcond
      exact h_cluster hcond.2
    · simp only [hcond, Bool.false_eq_true, ↓reduceIte]
      exact Nat.le_refl _
  generalize hfk :
    deletePromoteSpec k_ol force op facts.multiline facts.start_in_indent
      (pastAndBlanksSpec k_ol raw.end.val false facts).2 = fk at hnotlw ⊢
  generalize hbase :
    materializeSpanSpec fk (min raw.start.val facts.buf_len.val) raw.end.val
      (pastAndBlanksSpec k_ol raw.end.val false facts).1
      facts.start_line_start.val facts.after_end_line.val facts.buf_len.val = base at hnotlw ⊢
  by_cases hpatch :
      (op.has_op && op.is_case_op && (raw.kind == grammar.SpanKind.Exclusive) &&
        decide (base.1 = base.2.1) && facts.start_at_line_start) = true
  · simp only [hpatch, ↓reduceIte]
    simp only [Bool.and_eq_true, decide_eq_true_eq] at hpatch
    have hpeq : base.1 = base.2.1 := hpatch.1.2
    rw [← hbase] at hpeq
    unfold materializeSpanSpec at hpeq
    cases fk <;> dsimp only at hpeq
    · exact ⟨ horig, by omega ⟩
    · exact ⟨ horig, by omega ⟩
    · exact ⟨ horig, by omega ⟩
  · simp only [hpatch, Bool.false_eq_true, ↓reduceIte] at hnotlw ⊢
    rw [← hbase] at hnotlw ⊢
    unfold materializeSpanSpec at hnotlw ⊢
    cases fk <;> dsimp only at hnotlw ⊢
    · exact ⟨ horig, by omega ⟩
    · exact ⟨ horig, by omega ⟩
    · exact absurd hnotlw (by decide)

/-! ## `visual_span` -/

/-- `grammar.visual_span` is total, implements `visualSpanSpec`, and always
satisfies `start ≤ end ≤ buf_len` (`#1143`). -/
theorem visual_span_spec (anchor head : Usize) (mode : grammar.VisualMode)
    (facts : grammar.VisualFacts) :
    grammar.visual_span anchor head mode facts ⦃ r =>
      let exp := visualSpanSpec anchor.val head.val mode facts
      r.start.val = exp.1 ∧
      r.end.val = exp.2.1 ∧
      r.linewise = exp.2.2.1 ∧
      r.inclusive = exp.2.2.2 ∧
      r.origin.val = r.start.val ∧
      r.end_adjusted = false ∧
      r.start.val ≤ r.end.val ∧
      r.end.val ≤ facts.buf_len.val ⦄ := by
  unfold grammar.visual_span visualSpanSpec
  cases mode
  · step with min_usize_spec anchor head as ⟨ i, hi ⟩
    step with min_usize_spec i facts.buf_len as ⟨ s, hs ⟩
    step with max_usize_spec anchor head as ⟨ i1, hi1 ⟩
    step with min_usize_spec i1 facts.buf_len as ⟨ last, hlast ⟩
    have hraw :
        (if facts.at_buffer_end = true then ok last
        else if facts.at_line_end = true then ok facts.next_line_start
        else ok facts.next_char_end) ⦃ re =>
          re.val = (if facts.at_buffer_end then last.val
            else if facts.at_line_end then facts.next_line_start.val
            else facts.next_char_end.val) ⦄ := by
      cases facts.at_buffer_end <;> cases facts.at_line_end <;> simp [WP.spec_ok]
    step with hraw as ⟨ raw_e, hraw_e ⟩
    step with min_usize_spec raw_e facts.buf_len as ⟨ i2, hi2 ⟩
    step with max_usize_spec i2 s as ⟨ e, he ⟩
    simp [hs, hi, he, hi2, hraw_e, hlast, hi1]
  · step with min_usize_spec facts.first_line_start facts.buf_len as ⟨ s, hs ⟩
    step with min_usize_spec facts.after_last_line facts.buf_len as ⟨ i, hi ⟩
    step with max_usize_spec i s as ⟨ e, he ⟩
    simp [hs, he, hi]

/-! ## `object_selection` -/

/-- `grammar.object_selection` is total, implements `objectSelectionSpec`, and
returns offsets bounded by `buf_len` (`#1143`). -/
theorem object_selection_spec (start finish : Usize) (kind : grammar.SpanKind)
    (prev_char_before_end buf_len : Usize) :
    grammar.object_selection start finish kind prev_char_before_end buf_len ⦃ r =>
      match objectSelectionSpec start.val finish.val kind prev_char_before_end.val buf_len.val with
      | none => r = none
      | some (a, h, lw) =>
        ∃ o : grammar.ObjectSpan, r = some o ∧
          o.anchor.val = a ∧ o.head.val = h ∧ o.linewise = lw ∧
          o.anchor.val ≤ buf_len.val ∧ o.head.val ≤ buf_len.val ⦄ := by
  unfold grammar.object_selection objectSelectionSpec
  step with min_usize_spec start buf_len as ⟨ s, hs ⟩
  cases kind
  · dsimp only
    split
    next hgt =>
      have hgt' : finish.val > start.val := by scalar_tac
      simp only [hgt', ↓reduceIte]
      step with min_usize_spec prev_char_before_end buf_len as ⟨ i, hi ⟩
      refine ⟨ _, rfl, hs, hi, rfl, ?_, ?_ ⟩ <;> dsimp only <;> omega
    next hle =>
      have hle' : ¬ finish.val > start.val := by scalar_tac
      simp only [hle', ↓reduceIte, WP.spec_ok]
  · dsimp only
    step with min_usize_spec finish buf_len as ⟨ i, hi ⟩
    refine ⟨ _, rfl, hs, hi, rfl, ?_, ?_ ⟩ <;> dsimp only <;> omega
  · dsimp only
    step with min_usize_spec finish buf_len as ⟨ i, hi ⟩
    refine ⟨ _, rfl, hs, hi, rfl, ?_, ?_ ⟩ <;> dsimp only <;> omega

end Strop.Kernel
