import Lean
import Kernel
import TautenMachine.Calibrate

/-!
# Axiom, totality, coverage, and in-Lean calibration audit

Every theorem under `Strop.Kernel` is audited: its transitive axioms must be a
subset of Lean's standard three. Every headline claim must exist, every public
kernel function the translation contains must appear in the statement of some
claim and be proved total, and every public kernel function is calibrated in
a single Lean session via `Tauten.Calibrate.runCalibration` (`tauten v2.11.1`).
-/
open Lean Elab Command Meta Tauten.Calibrate

/-- Lean's standard axioms. -/
def allowedAxioms : List Name := [``propext, ``Classical.choice, ``Quot.sound]

/-- The headline claims (plans/0086 §4, ring 0; plans/0094 §3.1; plans/0099 §3.1;
plans/0104 §9; plans/0108 D4; plans/0111 D9; line-geometry kernel RFC;
measured-performance RFC, 0.79 amendment; mouse RFC; indent detection RFC;
many-selections and pending-key cards RFCs). -/
def claims : List Name := [
  ``Strop.Kernel.admission_resource_exact,
  ``Strop.Kernel.admission_stamp_exact,
  ``Strop.Kernel.admission_origin_exact,
  ``Strop.Kernel.admission_authorized_producer,
  ``Strop.Kernel.admit_live_answer,
  ``Strop.Kernel.refresh_settles_only_captured,
  -- #512: Ring-0 position-mapping rules (POS-5..POS-9, POS-12)
  ``Strop.Kernel.map_mark_spec,
  ``Strop.Kernel.map_line_mark_spec,
  ``Strop.Kernel.map_line_entry_spec,
  ``Strop.Kernel.map_fragile_span_spec,
  ``Strop.Kernel.map_fragile_span_preserves_length,
  ``Strop.Kernel.map_view_counters_spec,
  ``Strop.Kernel.original_position_spec,
  ``Strop.Kernel.original_position_inverts_outside,
  ``Strop.Kernel.deepest_boundary,
  -- #514: Ring-0 bridge protocol machines (BRIDGE-3, BRIDGE-5..BRIDGE-9)
  ``Strop.Kernel.bridge_negotiate_spec,
  ``Strop.Kernel.bridge_negotiate_symmetric,
  ``Strop.Kernel.bridge_window_constants_spec,
  ``Strop.Kernel.bridge_can_send_spec,
  ``Strop.Kernel.bridge_next_seq_spec,
  ``Strop.Kernel.bridge_ack_release_spec,
  ``Strop.Kernel.bridge_frame_is_full_spec,
  ``Strop.Kernel.bridge_validate_frame_header_spec,
  ``Strop.Kernel.bridge_encode_row_diff_spec,
  ``Strop.Kernel.bridge_apply_row_diff_spec,
  ``Strop.Kernel.bridge_diff_apply_roundtrip,
  ``Strop.Kernel.bridge_diff_facts_spec,
  ``Strop.Kernel.bridge_apply_facts_spec,
  ``Strop.Kernel.bridge_facts_roundtrip,
  ``Strop.Kernel.clipboard_begin_read_spec,
  ``Strop.Kernel.clipboard_accept_reply_spec,
  ``Strop.Kernel.clipboard_abort_read_spec,
  ``Strop.Kernel.clipboard_stale_reply_rejected,
  ``Strop.Kernel.candidate_hints_only_prioritize,
  ``Strop.Kernel.settle_certifies_verified_walk,
  ``Strop.Kernel.workspace_all_and_loose,
  ``Strop.Kernel.vacant_spec,
  ``Strop.Kernel.holds_spec,
  ``Strop.Kernel.find_spec,
  ``Strop.Kernel.retire_spec,
  ``Strop.Kernel.find_after_retire,
  ``Strop.Kernel.touch_spec,
  ``Strop.Kernel.selects_spec,
  ``Strop.Kernel.victim_spec,
  ``Strop.Kernel.place_spec,
  ``Strop.Kernel.total_cost_le,
  ``Strop.Kernel.placed_bounded,
  ``Strop.Kernel.placed_entries,
  ``Strop.Kernel.find_after_place,
  ``Strop.Kernel.place_evicts_oldest,
  -- #510: Ring-0 edit spine (EDIT-6, EDIT-7, EDIT-8, HIST-3)
  ``Strop.Kernel.step_geometry_spec,
  ``Strop.Kernel.journal_batch_spec,
  ``Strop.Kernel.splice_spec,
  ``Strop.Kernel.splice_undo_inverse,
  ``Strop.Kernel.splice_preserves_byte,
  ``Strop.Kernel.apply_batch_spec,
  ``Strop.Kernel.apply_batch_eq_simultaneous,
  ``Strop.Kernel.apply_batch_preserves_bytes,
  ``Strop.Kernel.map_position_spec,
  ``Strop.Kernel.mapSpec_monotone,
  ``Strop.Kernel.mapSpec_in_bounds,
  ``Strop.Kernel.validate_batch_spec,
  ``Strop.Kernel.map_through_edits_spec,
  ``Strop.Kernel.map_through_edits_monotone,
  ``Strop.Kernel.map_through_edits_composition,
  ``Strop.Kernel.consecutive_of_batchOk,
  ``Strop.Kernel.map_span_spec,
  ``Strop.Kernel.map_span_keeps_order,
  ``Strop.Kernel.keep_disjoint_spec,
  ``Strop.Kernel.admits_spec,
  ``Strop.Kernel.source_edit_spec,
  ``Strop.Kernel.toSource_in_span,
  ``Strop.Kernel.source_edit_commutes,
  ``Strop.Kernel.next_generation_spec,
  -- #1143: Ring-0 grammar span lowering (operated_span, visual_span, object_selection)
  ``Strop.Kernel.apply_force_spec,
  ``Strop.Kernel.apply_force_charwise_involution,
  ``Strop.Kernel.operated_span_spec,
  ``Strop.Kernel.operated_span_bounds,
  ``Strop.Kernel.operated_span_exclusive_linewise,
  ``Strop.Kernel.operated_span_charwise_contains,
  ``Strop.Kernel.visual_span_spec,
  ``Strop.Kernel.object_selection_spec,
  -- #511: Ring-0 undo history tree (HIST-1, HIST-2, HIST-4, HIST-5)
  ``Strop.Kernel.valid_spec,
  ``Strop.Kernel.commit_spec,
  ``Strop.Kernel.undo_spec,
  ``Strop.Kernel.redo_spec,
  ``Strop.Kernel.undo_redo_inverse,
  ``Strop.Kernel.redo_undo_inverse,
  ``Strop.Kernel.jump_spec,
  ``Strop.Kernel.jump_lands_on_target_text,
  ``Strop.Kernel.undo_k_redo_k_inverse,
  ``Strop.Kernel.index_for_len_spec,
  ``Strop.Kernel.project_spec,
  ``Strop.Kernel.cover_spec,
  ``Strop.Kernel.uncover_spec,
  ``Strop.Kernel.replace_window_spec,
  ``Strop.Kernel.clip_spec,
  ``Strop.Kernel.minimum_spec,
  ``Strop.Kernel.total_spec,
  ``Strop.Kernel.share_spec,
  ``Strop.Kernel.tile_spec,
  ``Strop.Kernel.tile_in_bounds,
  ``Strop.Kernel.tile_exact,
  ``Strop.Kernel.tile_minimum,
  ``Strop.Kernel.tile_fair,
  ``Strop.Kernel.tile_fair_leaves,
  ``Strop.Kernel.runs_spec,
  ``Strop.Kernel.runs_coherent,
  ``Strop.Kernel.coherent_spec,
  ``Strop.Kernel.span_spec,
  ``Strop.Kernel.old_line_spec,
  ``Strop.Kernel.new_line_spec,
  ``Strop.Kernel.old_span_spec,
  ``Strop.Kernel.kept_respects_regions,
  ``Strop.Kernel.Viewport.rows_spec,
  ``Strop.Kernel.Viewport.rows_crop,
  ``Strop.Kernel.Viewport.clamp_top_spec,
  ``Strop.Kernel.Viewport.follow_spec,
  ``Strop.Kernel.Viewport.clip_spec,
  ``Strop.Kernel.Viewport.clip_crop,
  ``Strop.Kernel.Viewport.covers_spec,
  ``Strop.Kernel.Rank.before_spec,
  ``Strop.Kernel.Rank.merge_spec,
  ``Strop.Kernel.Rank.merge_is_sort,
  -- selection sets (many-selections and pending-key cards RFCs, 2026-11-29)
  ``Strop.Kernel.merge_sorted,
  ``Strop.Kernel.merge_covers,
  ``Strop.Kernel.merge_apart,
  ``Strop.Kernel.merge_primary,
  ``Strop.Kernel.merge_fixed,
  ``Strop.Kernel.merge_batch,
  ``Strop.Kernel.offsets_spec,
  ``Strop.Kernel.offsets_agrees,
  ``Strop.Kernel.offsets_landing,
  ``Strop.Kernel.remap_after_inserts_spec,
  -- #1144: Ring-0 scheduler ticket & per-target admission calculus (SCHED-1..4, SCHED-13, SCHED-14)
  ``Strop.Kernel.can_issue_spec,
  ``Strop.Kernel.next_ticket_id_spec,
  ``Strop.Kernel.cancel_ticket_spec,
  ``Strop.Kernel.finish_ticket_spec,
  ``Strop.Kernel.end_ticket_spec,
  ``Strop.Kernel.end_ticket_at_most_once,
  ``Strop.Kernel.end_ticket_read_and_write,
  ``Strop.Kernel.accept_chunk_spec,
  ``Strop.Kernel.admit_slot_spec,
  ``Strop.Kernel.defer_slot_spec,
  ``Strop.Kernel.land_slot_spec,
  ``Strop.Kernel.remove_slot_spec,
  ``Strop.Kernel.piece_own,
  ``Strop.Kernel.piece_whole,
  ``Strop.Kernel.innermost_holds,
  ``Strop.Kernel.innermost_least,
  ``Strop.Kernel.innermost_none,
  ``Strop.Kernel.map_span_closed_spec,
  ``Strop.Kernel.map_span_closed_keeps_order,
  ``Strop.Kernel.sign_row_spec,
  -- mouse RFC: the pointer
  ``Strop.Kernel.Viewport.cell_at_clip,
  ``Strop.Kernel.Viewport.glyph_at_spec,
  ``Strop.Kernel.Viewport.glyph_at_bound,
  ``Strop.Kernel.Viewport.glyph_at_monotone,
  ``Strop.Kernel.Viewport.line_at_rows,
  ``Strop.Kernel.Viewport.keep_spec,
  ``Strop.Kernel.Viewport.keep_follow,
  ``Strop.Kernel.Viewport.pick_spec,
  -- #509: every function that grew a hypothesis is total without one
  ``Strop.Kernel.project_total,
  ``Strop.Kernel.cover_total,
  ``Strop.Kernel.uncover_total,
  ``Strop.Kernel.replace_window_total,
  ``Strop.Kernel.clip_total,
  ``Strop.Kernel.minimum_sat,
  ``Strop.Kernel.total_sat,
  ``Strop.Kernel.share_sat,
  ``Strop.Kernel.tile_total,
  ``Strop.Kernel.runs_total,
  ``Strop.Kernel.map_span_total,
  ``Strop.Kernel.keep_disjoint_total,
  ``Strop.Kernel.Rank.merge_total,
]

/-- The public kernel functions no theorem proves total. Empty since #509:
every function is total with no hypothesis (the arithmetic saturates, the
loops that grow a `Vec` ask `roomy` first, `proofs/Kernel/Roomy.lean`), so the
Aeneas model, which fails on overflow, agrees with a release build that
wraps or saturates. An entry would name the function, the hypothesis its claims
carry and the call site that checks it in release; a public function with no
total theorem and no entry fails the audit. -/
def conditional : List (Name × String × String) := []

/-- The namespace the theorems live in. -/
def audited : Name := `Strop.Kernel

/-- Every theorem under `Strop.Kernel`, sorted by name. -/
def kernelTheorems (env : Environment) : Array Name :=
  (env.constants.fold (init := (#[] : Array Name)) fun acc decl info =>
    if audited.isPrefixOf decl && decl.isInternal = false && info.isThm then acc.push decl
    else acc).qsort (fun a b => a.toString < b.toString)

/-- Every `Strop.Kernel` theorem the proof of `decl` rests on, itself included
(auxiliary `_proof` lemmas are walked through but are part of their parent). -/
partial def kernelDeps (env : Environment) (decl : Name) : NameSet :=
  go {} [decl]
where
  go (seen : NameSet) : List Name → NameSet
    | [] => seen
    | n :: rest =>
      if seen.contains n then go seen rest else
      match env.find? n with
      | some info =>
        let used := info.getUsedConstantsAsSet.toList.filter fun m =>
          audited.isPrefixOf m && (env.find? m).any (·.isThm)
        go (seen.insert n) (used ++ rest)
      | none => go (seen.insert n) rest

/-- The public functions of the translated crate: Aeneas documents each
extracted definition with its Rust path and visibility; loops are the
translation's own helpers, not functions of the crate. -/
def publicFunctions : CommandElabM (Array Name) := do
  let env ← getEnv
  let mut found := #[]
  for (decl, info) in env.constants.toList do
    -- trait implementations (`Insts`) are derived, not functions of the crate
    unless (`strop_kernel).isPrefixOf decl && info matches .defnInfo _ do continue
    if decl.components.contains `Insts then continue
    let some doc ← liftIO (findDocString? env decl) | continue
    let has (part : String) := (doc.splitOn part).length > 1
    if has "[strop_kernel::" && has "Visibility: public" && !has "Trait implementation"
        && !has "loop" then
      found := found.push decl
  return found.qsort (fun a b => a.toString < b.toString)

/-- The function a theorem states never fails on any input, if it has the
shape `∀ (x₁ : α₁) … (xₙ : αₙ), f x₁ … xₙ ⦃ _ ⦄` where no `αᵢ` is a
proposition and `f` is applied to exactly those variables (the check of
tauten's proofs template, MIT). -/
def totalOver (type : Expr) : MetaM (Option Name) :=
  forallTelescope type fun xs body => do
    for x in xs do
      if ← isProp (← inferType x) then return none
    unless body.isAppOfArity ``Aeneas.Std.WP.spec 3 do return none
    let program := body.getAppArgs[1]!
    let fn := program.getAppFn
    unless fn.isConst do return none
    let args := program.getAppArgs
    unless args.size == xs.size do return none
    for (arg, x) in args.zip xs do
      unless arg == x do return none
    return some fn.constName!

/-- Whether a definition's type ends in `Result _`: a translated function,
as opposed to a translated constant. -/
def returnsResult : Expr → Bool
  | .forallE _ _ body _ => returnsResult body
  | e => e.isAppOf ``Aeneas.Std.Result

/-- Classify every public function as total (a theorem of `totalOver`'s
shape names it) or conditional (listed in `conditional`), and refuse a
function that is neither, or listed although total. -/
def auditTotality (sorted : Array Name) (functions : Array Name) :
    CommandElabM (NameMap Name × NameSet) := do
  let env ← getEnv
  let mut total : NameMap Name := {}
  for decl in sorted do
    let some info := env.find? decl | continue
    if let some fn ← liftTermElabM (totalOver info.type) then
      unless total.contains fn do total := total.insert fn decl
  let mut unlisted := #[]
  let mut constants : NameSet := {}
  for fn in functions do
    -- a public constant (`WIDTHS`) is a value, not a program: it cannot fail
    let some fnInfo := env.find? fn | continue
    unless returnsResult fnInfo.type do
      logInfo m!"CONSTANT {fn}"
      constants := constants.insert fn
      continue
    match total.find? fn, conditional.find? (·.1 == fn) with
    | some thm, none => logInfo m!"TOTAL {thm} {fn}"
    | some thm, some _ =>
      throwError "totality audit: {fn} is total ({thm}) but listed in `conditional`"
    | none, some (_, hyp, site) => logInfo m!"CONDITIONAL {fn}: {hyp}; established at {site}"
    | none, none => unlisted := unlisted.push fn
  for (fn, _) in conditional do
    unless functions.contains fn do
      throwError "totality audit: `conditional` lists {fn}, which is not a public kernel function"
  unless unlisted.isEmpty do
    throwError "totality audit: public kernel functions with no total theorem and not listed in `conditional`: {unlisted.toList}"
  return (total, constants)

-- `name` is a reserved token once the Aeneas library is imported (its attribute
-- syntax), so declarations are called `decl` here.
def auditAxioms : CommandElabM Unit := do
  let env ← getEnv
  let sorted := kernelTheorems env
  if sorted.isEmpty then
    throwError "axiom audit: no theorems under Strop.Kernel"
  for decl in sorted do
    let axioms := (← collectAxioms decl).qsort (fun a b => a.toString < b.toString)
    logInfo m!"AXIOMS {decl}: {axioms.toList}"
    for ax in axioms do
      unless allowedAxioms.contains ax do
        throwError "axiom audit: {decl} depends on {ax}, which is not a standard Lean axiom"
  let mut stated : NameSet := {}
  let mut statedBy : Array (Name × Array Name) := #[]
  for claim in claims do
    unless sorted.contains claim do
      throwError "axiom audit: required claim {claim} is missing or is not a theorem"
    let some info := env.find? claim | throwError "axiom audit: {claim} vanished"
    for used in info.type.getUsedConstants do
      stated := stated.insert used
    statedBy := statedBy.push (claim, info.type.getUsedConstants)
    let deps := (kernelDeps env claim).toList.filter (!·.isInternal) |>.map toString
      |>.toArray.qsort (· < ·)
    logInfo m!"CLAIM_DEPS {claim}: {String.intercalate " " deps.toList}"
  let functions ← publicFunctions
  if functions.isEmpty then
    throwError "claim audit: the translation documents no public kernel function"
  let unclaimed := functions.filter (!stated.contains ·)
  unless unclaimed.isEmpty do
    throwError "claim audit: public kernel functions in no claim's statement: {unclaimed.toList}"
  let (totals, constants) ← auditTotality sorted functions
  let mut specs : Array ClaimSpec := #[]
  for fn in functions do
    if constants.contains fn then continue
    let mut thms : Array Name := #[]
    for (claim, used) in statedBy do
      if used.contains fn && !thms.contains claim then
        thms := thms.push claim
    let tot? := totals.find? fn
    if let some tot := tot? then
      if !thms.contains tot then
        thms := thms.push tot
    specs := specs.push {
      fn := fn
      theorems := thms.toList
      total := tot?
      mutants := [fn.toString]
    }
  let equations := sorted.filter fun decl => match decl with
    | .str _ part => part.startsWith "eq_"
    | _ => false
  logInfo m!"AXIOM_AUDIT ok: {sorted.size} theorems ({equations.size} equation lemmas), {claims.length} claims, {functions.size} public functions claimed, axioms ⊆ {allowedAxioms}"
  runCalibration `Extracted `Kernel specs.toList

run_cmd auditAxioms
