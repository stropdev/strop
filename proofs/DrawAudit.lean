import Lean
import Draw.Vectors
import TautenMachine.Calibrate

/-!
# Axiom audit and calibration of the drawing laws

`Strop.Draw` models the UI's integer arithmetic outside `strop-kernel`, so it
is audited apart from `proofs/Audit.lean`: every theorem under it uses only
Lean's standard axioms, every law below exists, and in one session
`Tauten.Calibrate` perturbs each modelled function and refuses a law whose
proof survives. That the models are the shipped functions is not proved here:
`crates/strop-engine/tests/lean_draw.rs` replays the models' answers.
-/

open Lean Elab Command Tauten.Calibrate

private def allowedAxioms : List Name := [``propext, ``Classical.choice, ``Quot.sound]

private def specs : List ClaimSpec := [
  { fn := ``Strop.Draw.Keyrow.fit,
    theorems := [``Strop.Draw.Keyrow.fit_within_columns, ``Strop.Draw.Keyrow.fit_whole_chords,
      ``Strop.Draw.Keyrow.fit_keeps_rank_zero, ``Strop.Draw.Keyrow.fit_sheds_optional_first] },
  { fn := ``Strop.Draw.Keyrow.fitNotice,
    theorems := [``Strop.Draw.Keyrow.notice_within_cells,
      ``Strop.Draw.Keyrow.notice_whole_chords] },
  { fn := ``Strop.Draw.Tabline.fit,
    theorems := [``Strop.Draw.Tabline.fit_shows_current, ``Strop.Draw.Tabline.fit_within_columns,
      ``Strop.Draw.Tabline.fit_whole_when_it_fits, ``Strop.Draw.Tabline.fit_run_is_maximal] },
  { fn := ``Strop.Draw.Layout.underLine,
    theorems := [``Strop.Draw.Layout.under_line_placement] },
  { fn := ``Strop.Draw.Layout.place,
    theorems := [``Strop.Draw.Layout.place_dividers_and_panes] },
  { fn := ``Strop.Draw.Contrast.linear,
    theorems := [``Strop.Draw.Palette.text_clears_every_plane,
      ``Strop.Draw.Palette.source_inks_clear_base_and_surface,
      ``Strop.Draw.Palette.quiet_inks_clear_reading_planes,
      ``Strop.Draw.Palette.muted_below_three_on_flash] },
  { fn := ``Strop.Draw.Contrast.readable,
    theorems := [``Strop.Draw.Contrast.readable_clears,
      ``Strop.Draw.Palette.painted_ink_clears_every_plane] },
  { fn := ``Strop.Draw.Palette.Palette.syntaxApart,
    theorems := [``Strop.Draw.Palette.syntax_is_never_the_accent] },
]

/-- The laws that are not a claim on one function's behaviour. -/
private def lemmas : List Name := [``Strop.Draw.Contrast.linear_table_exact,
  ``Strop.Draw.Contrast.meets_clears]

run_cmd do
  let env ← getEnv
  let theorems := env.constants.fold (init := (#[] : Array Name)) fun acc decl info =>
    if (`Strop.Draw).isPrefixOf decl && info matches .thmInfo _ then acc.push decl else acc
  for law in specs.flatMap (·.theorems) ++ lemmas do
    unless theorems.contains law do
      throwError "draw audit: required law {law} is missing or is not a theorem"
  for decl in theorems do
    for ax in ← liftCoreM (collectAxioms decl) do
      unless allowedAxioms.contains ax do
        throwError "draw audit: {decl} depends on {ax}, which is not a standard Lean axiom"
  logInfo m!"DRAW_AXIOM_AUDIT ok: {theorems.size} theorems, axioms ⊆ {allowedAxioms}"
  runCalibration `Draw `Draw specs
