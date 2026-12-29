import Extracted.StropKernel
import Kernel.EditMap
import Kernel.Roomy

/-!
# Ring-0 position-mapping rules (`#512`, `POS-5`..`POS-9`, `POS-12`)

Theorems over the Aeneas translation of `strop_kernel::anchors`:

- `map_mark_spec` (`POS-5`): Vim mark-with-line rule — drops the mark iff a
  whole-line deletion starting at column 0 covers `pos`; else moves by `mapSpec`.
- `map_line_mark_spec` (`POS-6`): `gv` / `gi` row rule — moves with lines
  inserted or deleted above it, including whole lines opened at column 0 of its row.
- `map_line_entry_spec` (`POS-7`): `:g` `MarkedLines` per-line rule.
- `map_fragile_span_spec`, `map_fragile_span_preserves_length` (`POS-8`):
  excerpt match span rule — drops on overlap, preserves span length and
  covers unchanged bytes when surviving.
- `map_view_counters_spec` (`POS-9`): collection view `(view_line, view_lines)`
  counter update rule.
- `original_position_spec`, `original_position_inverts_outside` (`POS-12`):
  word-completion journal inverse over sorted disjoint changed windows.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel

private theorem saturating_sub_val (x y : Usize) :
    (core.num.Usize.saturating_sub x y).val = x.val - y.val := by
  simp only [core.num.Usize.saturating_sub, UScalar.saturating_sub, UScalar.val,
    BitVec.toNat_ofNat]
  have hx : x.val < 2 ^ UScalarTy.Usize.numBits := x.hBounds
  rw [Nat.mod_eq_of_lt (by omega)]
  omega

/-! ## Pure specifications -/

/-- Pure specification of `anchors.map_line_mark` (`POS-6`). -/
def mapLineMarkSpec (row old_end new_end : Nat) (opens_lines : Bool) : Nat :=
  if row > old_end ∨ (opens_lines = true ∧ row = old_end) then
    min ((row - old_end) + new_end) Usize.max
  else
    min row new_end

/-- Pure specification of `anchors.map_line_entry` (`POS-7`). -/
def mapLineEntrySpec (line_start line_end start old_end new_end : Nat) (breaks : Bool) :
    Option (Nat × Nat) :=
  if line_start < start then
    let next_end :=
      if line_end ≥ old_end then min ((line_end - old_end) + new_end) Usize.max
      else if line_end ≥ start then start
      else line_end
    some (line_start, next_end)
  else if line_start = start ∧ start = old_end then
    let next_start := if breaks = true then new_end else line_start
    let next_end := min ((line_end - old_end) + new_end) Usize.max
    some (next_start, next_end)
  else if line_start ≥ old_end then
    let next_start := min ((line_start - old_end) + new_end) Usize.max
    let next_end := min ((line_end - old_end) + new_end) Usize.max
    some (next_start, next_end)
  else if start < line_start ∨ old_end > line_end then
    none
  else
    let next_end := min ((line_end - old_end) + new_end) Usize.max
    some (line_start, next_end)

/-- Saturating adjustment of `base` by signed row delta `new_end_row - old_end_row`. -/
def adjustRowSpec (base old_end_row new_end_row : Nat) : Nat :=
  if new_end_row ≥ old_end_row then
    min (base + (new_end_row - old_end_row)) Usize.max
  else
    base - (old_end_row - new_end_row)

/-- Pure specification of `anchors.map_view_counters` (`POS-9`). -/
def mapViewCountersSpec (view_start view_end view_line view_lines s e old_end_row new_end_row : Nat) :
    Nat × Nat :=
  if s ≥ view_start ∧ e ≤ view_end then
    (view_line, adjustRowSpec view_lines old_end_row new_end_row)
  else if e ≤ view_start then
    (adjustRowSpec view_line old_end_row new_end_row, view_lines)
  else
    (view_line, view_lines)

/-- Pure recursive specification of `anchors.original_position` (`POS-12`). -/
def originalPositionSpec (prev_before prev_after pos : Nat) (is_end : Bool) :
    List (Usize × Usize × Usize × Usize) → Nat
  | [] => min (prev_before + (pos - prev_after)) Usize.max
  | (bs, be, as_, ae) :: rest =>
      if pos < as_.val ∨ (pos = as_.val ∧ is_end = false) then
        min (prev_before + (pos - prev_after)) Usize.max
      else if pos ≤ ae.val then
        if pos = ae.val then be.val
        else if is_end = true then be.val else bs.val
      else
        originalPositionSpec be.val ae.val pos is_end rest

/-- A list of changed windows `(before_start, before_end, after_start, after_end)`
preserves untouched gaps: each gap `prev_after..after_start` has the same byte
length as `prev_before..before_start`, and windows are ordered and disjoint. -/
def GapPreserving (prev_before prev_after : Nat) :
    List (Usize × Usize × Usize × Usize) → Prop
  | [] => True
  | (bs, be, as_, ae) :: rest =>
      prev_before ≤ bs.val ∧ bs.val ≤ be.val ∧
      prev_after ≤ as_.val ∧ as_.val ≤ ae.val ∧
      as_.val - prev_after = bs.val - prev_before ∧
      GapPreserving be.val ae.val rest

/-- Forward mapping of an original offset `orig` outside all `before` windows
into the post-edit coordinate space of a `GapPreserving` window list. -/
def forwardOutside (prev_before prev_after orig : Nat) :
    List (Usize × Usize × Usize × Usize) → Nat
  | [] => prev_after + (orig - prev_before)
  | (bs, be, _, ae) :: rest =>
      if orig ≤ bs.val then prev_after + (orig - prev_before)
      else forwardOutside be.val ae.val orig rest

/-- `orig` lies strictly outside every `before` window (`orig < bs` or `be < orig`). -/
def OutsideBefore (prev_before orig : Nat) :
    List (Usize × Usize × Usize × Usize) → Prop
  | [] => prev_before ≤ orig
  | (bs, be, _, _) :: rest =>
      (prev_before ≤ orig ∧ orig < bs.val) ∨
      (be.val < orig ∧ OutsideBefore be.val orig rest)

/-! ## `POS-5`: `map_mark` -/

/-- `anchors.map_mark` is total, drops the mark iff a whole-line deletion
starting at column 0 covers `pos`, and otherwise moves `pos` by `mapSpec` (`POS-5`). -/
theorem map_mark_spec (pos start old_end new_end : Usize) (starts_line whole_lines : Bool) :
    anchors.map_mark pos start old_end new_end starts_line whole_lines ⦃ r =>
      if starts_line = true ∧ whole_lines = true ∧ new_end = start ∧
         start.val ≤ pos.val ∧ pos.val < old_end.val then
        r = none
      else
        ∃ m : Usize, r = some m ∧ m.val = mapSpec pos.val start.val old_end.val new_end.val ⦄ := by
  unfold anchors.map_mark
  cases starts_line
  · simp only [Bool.false_eq_true, false_and, ↓reduceIte]
    step with map_position_spec pos start old_end new_end as ⟨ m, hm ⟩
    exact ⟨ m, rfl, hm ⟩
  · cases whole_lines
    · simp only [Bool.false_eq_true, false_and, and_false, ↓reduceIte]
      step with map_position_spec pos start old_end new_end as ⟨ m, hm ⟩
      exact ⟨ m, rfl, hm ⟩
    · simp only [↓reduceIte, true_and]
      split
      next h3 =>
        subst new_end
        split
        next h4 =>
          split
          next h5 =>
            simp only [WP.spec_ok]
            have hcond : start.val ≤ pos.val ∧ pos.val < old_end.val :=
              ⟨ by scalar_tac, by scalar_tac ⟩
            simp only [hcond, and_self, ↓reduceIte]
          next h5 =>
            step with map_position_spec pos start old_end start as ⟨ m, hm ⟩
            have hneg : ¬ (start.val ≤ pos.val ∧ pos.val < old_end.val) := by
              intro h; have := h.2; scalar_tac
            simp only [hneg, ↓reduceIte]
            exact ⟨ m, rfl, hm ⟩
        next h4 =>
          step with map_position_spec pos start old_end start as ⟨ m, hm ⟩
          have hneg : ¬ (start.val ≤ pos.val ∧ pos.val < old_end.val) := by
            intro h; have := h.1; scalar_tac
          simp only [hneg, ↓reduceIte]
          exact ⟨ m, rfl, hm ⟩
      next h3 =>
        step with map_position_spec pos start old_end new_end as ⟨ m, hm ⟩
        simp only [h3, false_and, ↓reduceIte]
        exact ⟨ m, rfl, hm ⟩

/-! ## `POS-6`: `map_line_mark` -/

/-- `anchors.map_line_mark` is total and implements `mapLineMarkSpec` (`POS-6`). -/
theorem map_line_mark_spec (row old_end new_end : Usize) (opens_lines : Bool) :
    anchors.map_line_mark row old_end new_end opens_lines ⦃ r =>
      r.val = mapLineMarkSpec row.val old_end.val new_end.val opens_lines ⦄ := by
  unfold anchors.map_line_mark mapLineMarkSpec
  split
  next hgt =>
    simp only [lift, bind_ok, WP.spec_ok, saturating_add_val, saturating_sub_val]
    have hcond : row.val > old_end.val ∨ (opens_lines = true ∧ row.val = old_end.val) :=
      Or.inl (by scalar_tac)
    simp only [hcond, ↓reduceIte]
  next hle =>
    cases opens_lines
    · simp only [Bool.false_eq_true, false_and, or_false, ↓reduceIte]
      have hneg : ¬ row.val > old_end.val := by scalar_tac
      simp only [hneg, ↓reduceIte]
      split <;> simp only [WP.spec_ok] <;> scalar_tac
    · simp only [true_and, ↓reduceIte]
      split
      next heq =>
        simp only [lift, bind_ok, WP.spec_ok, saturating_add_val, saturating_sub_val]
        have hcond : row.val > old_end.val ∨ row.val = old_end.val := Or.inr (by scalar_tac)
        simp only [hcond, ↓reduceIte]
      next hne =>
        have hneg : ¬ (row.val > old_end.val ∨ row.val = old_end.val) := by
          intro h; rcases h with h1 | h2 <;> scalar_tac
        simp only [hneg, ↓reduceIte]
        split <;> simp only [WP.spec_ok] <;> scalar_tac

/-! ## `POS-7`: `map_line_entry` -/

/-- `anchors.map_line_entry` is total and implements `mapLineEntrySpec` (`POS-7`). -/
theorem map_line_entry_spec (line_start line_end start old_end new_end : Usize) (breaks : Bool) :
    anchors.map_line_entry line_start line_end start old_end new_end breaks ⦃ r =>
      match mapLineEntrySpec line_start.val line_end.val start.val old_end.val new_end.val breaks with
      | none => r = none
      | some (ns, ne) => ∃ a b : Usize, r = some (a, b) ∧ a.val = ns ∧ b.val = ne ⦄ := by
  unfold anchors.map_line_entry mapLineEntrySpec
  split
  next hlt =>
    have hlt' : line_start.val < start.val := by scalar_tac
    simp only [hlt', ↓reduceIte]
    split
    next hge =>
      simp only [lift, bind_ok, WP.spec_ok]
      have hge' : line_end.val ≥ old_end.val := by scalar_tac
      simp only [hge', ↓reduceIte]
      exact ⟨ line_start, _, rfl, rfl, by simp [saturating_add_val, saturating_sub_val] ⟩
    next hlt2 =>
      have hlt2' : ¬ line_end.val ≥ old_end.val := by scalar_tac
      simp only [hlt2', ↓reduceIte]
      split
      next hge3 =>
        have hge3' : line_end.val ≥ start.val := by scalar_tac
        simp only [WP.spec_ok, hge3', ↓reduceIte]
        exact ⟨ line_start, start, rfl, rfl, rfl ⟩
      next hlt3 =>
        have hlt3' : ¬ line_end.val ≥ start.val := by scalar_tac
        simp only [WP.spec_ok, hlt3', ↓reduceIte]
        exact ⟨ line_start, line_end, rfl, rfl, rfl ⟩
  next hge_s =>
    have hnlt : ¬ line_start.val < start.val := by scalar_tac
    simp only [hnlt, ↓reduceIte]
    split
    next heq_s =>
      have heq_s' : line_start.val = start.val := by scalar_tac
      split
      next heq_o =>
        have heq_o' : start.val = old_end.val := by scalar_tac
        simp only [heq_s', heq_o', and_self, ↓reduceIte]
        cases breaks
        · simp only [Bool.false_eq_true, ↓reduceIte, bind_ok, lift, WP.spec_ok]
          exact ⟨ line_start, _, rfl, by omega, by simp [saturating_add_val, saturating_sub_val] ⟩
        · simp only [↓reduceIte, bind_ok, lift, WP.spec_ok]
          exact ⟨ new_end, _, rfl, rfl, by simp [saturating_add_val, saturating_sub_val] ⟩
      next hne_o =>
        have hne_o' : ¬ (line_start.val = start.val ∧ start.val = old_end.val) := by
          intro ⟨ _, h ⟩; scalar_tac
        simp only [hne_o', ↓reduceIte]
        split
        next hge_o =>
          have hge_o' : line_start.val ≥ old_end.val := by scalar_tac
          simp only [lift, bind_ok, WP.spec_ok, hge_o', ↓reduceIte]
          exact ⟨ _, _, rfl, by simp [saturating_add_val, saturating_sub_val],
            by simp [saturating_add_val, saturating_sub_val] ⟩
        next hlt_o =>
          have hlt_o' : ¬ line_start.val ≥ old_end.val := by scalar_tac
          simp only [hlt_o', ↓reduceIte]
          split
          next hgt_s =>
            have hdrop : start.val < line_start.val ∨ old_end.val > line_end.val :=
              Or.inl (by scalar_tac)
            simp only [WP.spec_ok, hdrop, ↓reduceIte]
          next hle_s =>
            split
            next hgt_e =>
              have hdrop : start.val < line_start.val ∨ old_end.val > line_end.val :=
                Or.inr (by scalar_tac)
              simp only [WP.spec_ok, hdrop, ↓reduceIte]
            next hle_e =>
              have hkeep : ¬ (start.val < line_start.val ∨ old_end.val > line_end.val) := by
                intro h; rcases h with h1 | h2 <;> scalar_tac
              simp only [lift, bind_ok, WP.spec_ok, hkeep, ↓reduceIte]
              exact ⟨ line_start, _, rfl, rfl, by simp [saturating_add_val, saturating_sub_val] ⟩
    next hne_s =>
      have hne_s' : ¬ (line_start.val = start.val ∧ start.val = old_end.val) := by
        intro ⟨ h, _ ⟩; scalar_tac
      simp only [hne_s', ↓reduceIte]
      split
      next hge_o =>
        have hge_o' : line_start.val ≥ old_end.val := by scalar_tac
        simp only [lift, bind_ok, WP.spec_ok, hge_o', ↓reduceIte]
        exact ⟨ _, _, rfl, by simp [saturating_add_val, saturating_sub_val],
          by simp [saturating_add_val, saturating_sub_val] ⟩
      next hlt_o =>
        have hlt_o' : ¬ line_start.val ≥ old_end.val := by scalar_tac
        simp only [hlt_o', ↓reduceIte]
        split
        next hgt_s =>
          have hdrop : start.val < line_start.val ∨ old_end.val > line_end.val :=
            Or.inl (by scalar_tac)
          simp only [WP.spec_ok, hdrop, ↓reduceIte]
        next hle_s =>
          split
          next hgt_e =>
            have hdrop : start.val < line_start.val ∨ old_end.val > line_end.val :=
              Or.inr (by scalar_tac)
            simp only [WP.spec_ok, hdrop, ↓reduceIte]
          next hle_e =>
            have hkeep : ¬ (start.val < line_start.val ∨ old_end.val > line_end.val) := by
              intro h; rcases h with h1 | h2 <;> scalar_tac
            simp only [lift, bind_ok, WP.spec_ok, hkeep, ↓reduceIte]
            exact ⟨ line_start, _, rfl, rfl, by simp [saturating_add_val, saturating_sub_val] ⟩

/-! ## `POS-8`: `map_fragile_span` -/

/-- `anchors.map_fragile_span` is total, drops overlapping spans, and moves
non-overlapping spans as two `Point`s (`POS-8`). -/
theorem map_fragile_span_spec (span_start span_len start old_end new_end : Usize) :
    anchors.map_fragile_span span_start span_len start old_end new_end ⦃ r =>
      let finish := min (span_start.val + span_len.val) Usize.max
      if start.val < finish ∧ old_end.val > span_start.val then
        r = none
      else
        ∃ ms ml : Usize, r = some (ms, ml) ∧
          ms.val = mapSpec span_start.val start.val old_end.val new_end.val ∧
          ml.val = mapSpec finish start.val old_end.val new_end.val - ms.val ⦄ := by
  unfold anchors.map_fragile_span
  simp only [lift, bind_ok]
  set finish := core.num.Usize.saturating_add span_start span_len
  have hfin : finish.val = min (span_start.val + span_len.val) Usize.max :=
    saturating_add_val span_start span_len
  split
  next hlt =>
    split
    next hgt =>
      simp only [WP.spec_ok]
      have hov : start.val < min (span_start.val + span_len.val) Usize.max ∧
          old_end.val > span_start.val := by rw [← hfin]; exact ⟨ by scalar_tac, by scalar_tac ⟩
      simp only [hov, and_self, ↓reduceIte]
    next hle =>
      step with map_position_spec span_start start old_end new_end as ⟨ ms, hms ⟩
      step with map_position_spec finish start old_end new_end as ⟨ me, hme ⟩
      have hnov : ¬ (start.val < min (span_start.val + span_len.val) Usize.max ∧
          old_end.val > span_start.val) := by intro ⟨ _, h2 ⟩; scalar_tac
      simp only [hnov, ↓reduceIte]
      exact ⟨ ms, core.num.Usize.saturating_sub me ms, rfl, hms, by
        rw [saturating_sub_val, hme, hfin] ⟩
  next hge =>
    step with map_position_spec span_start start old_end new_end as ⟨ ms, hms ⟩
    step with map_position_spec finish start old_end new_end as ⟨ me, hme ⟩
    have hnov : ¬ (start.val < min (span_start.val + span_len.val) Usize.max ∧
        old_end.val > span_start.val) := by
      intro ⟨ h1, _ ⟩; rw [← hfin] at h1; scalar_tac
    simp only [hnov, ↓reduceIte]
    exact ⟨ ms, core.num.Usize.saturating_sub me ms, rfl, hms, by
      rw [saturating_sub_val, hme, hfin] ⟩

/-- `POS-8` preservation: a fragile span strictly before an edit (`finish < start`),
at or after its end (`old_end ≤ span_start`), or with `span_len = 0` keeps its
exact byte length and every byte `p ∈ span_start..span_start+span_len` lies
outside `start..old_end` (hence unchanged by `splice_preserves_byte`). -/
theorem map_fragile_span_preserves_length (span_start span_len start old_end new_end : Usize)
    (hse : start.val ≤ old_end.val)
    (hfin_fit : span_start.val + span_len.val ≤ Usize.max)
    (hshift_fit : new_end.val + (span_start.val + span_len.val - old_end.val) ≤ Usize.max)
    (hapart : span_start.val + span_len.val < start.val ∨ old_end.val ≤ span_start.val) :
    anchors.map_fragile_span span_start span_len start old_end new_end ⦃ r =>
      ∃ ms ml : Usize, r = some (ms, ml) ∧
        ml.val = span_len.val ∧
        ∀ p, span_start.val ≤ p → p < span_start.val + span_len.val →
          p < start.val ∨ old_end.val ≤ p ⦄ := by
  apply WP.spec_mono (map_fragile_span_spec span_start span_len start old_end new_end)
  intro r hr
  have hmin : min (span_start.val + span_len.val) Usize.max = span_start.val + span_len.val :=
    Nat.min_eq_left hfin_fit
  have hnov : ¬ (start.val < span_start.val + span_len.val ∧ old_end.val > span_start.val) := by
    intro ⟨ h1, h2 ⟩; rcases hapart with h | h <;> omega
  simp only [hmin, hnov, ↓reduceIte] at hr
  obtain ⟨ ms, ml, hreq, hms, hml ⟩ := hr
  refine ⟨ ms, ml, hreq, ?_, ?_ ⟩
  · rcases hapart with hlt | hge
    · have hs_lt : span_start.val < start.val := by omega
      have hms' : ms.val = span_start.val := by rw [hms]; simp [mapSpec, hs_lt]
      have hme' : mapSpec (span_start.val + span_len.val) start.val old_end.val new_end.val =
          span_start.val + span_len.val := by simp [mapSpec, hlt]
      rw [hml, hme', hms']; omega
    · have hms' : ms.val = new_end.val + (span_start.val - old_end.val) := by
        rw [hms]
        have hnlt : ¬ span_start.val < start.val := by omega
        simp [mapSpec, hnlt, hge,
          Nat.min_eq_left (by omega : new_end.val + (span_start.val - old_end.val) ≤ Usize.max)]
      have hme' : mapSpec (span_start.val + span_len.val) start.val old_end.val new_end.val =
          new_end.val + (span_start.val + span_len.val - old_end.val) := by
        have hnlt : ¬ span_start.val + span_len.val < start.val := by omega
        have hge2 : old_end.val ≤ span_start.val + span_len.val := by omega
        simp [mapSpec, hnlt, hge2, Nat.min_eq_left hshift_fit]
      rw [hml, hme', hms']; omega
  · intro p hp1 hp2
    rcases hapart with hlt | hge
    · left; omega
    · right; omega

/-! ## `POS-9`: `map_view_counters` -/

/-- `anchors.map_view_counters` is total and implements `mapViewCountersSpec` (`POS-9`). -/
theorem map_view_counters_spec (view_span : anchors.ByteSpan) (view_line view_lines : Usize)
    (edit_span : anchors.ByteSpan) (old_end_row new_end_row : Usize) :
    anchors.map_view_counters view_span view_line view_lines edit_span old_end_row new_end_row ⦃ r =>
      let exp := mapViewCountersSpec view_span.start.val view_span.end.val view_line.val view_lines.val
        edit_span.start.val edit_span.end.val old_end_row.val new_end_row.val
      r.1.val = exp.1 ∧ r.2.val = exp.2 ⦄ := by
  unfold anchors.map_view_counters mapViewCountersSpec adjustRowSpec
  by_cases hs : edit_span.start ≥ view_span.start <;>
    by_cases he : edit_span.end ≤ view_span.end <;>
    by_cases hbef : edit_span.end ≤ view_span.start <;>
    by_cases hrow : new_end_row ≥ old_end_row
  all_goals simp only [hs, he, hbef, hrow, ↓reduceIte]
  all_goals try (step as ⟨ d, hd ⟩)
  all_goals simp only [lift, bind_ok, WP.spec_ok, saturating_add_val, saturating_sub_val]
  all_goals split_ifs <;> try (constructor <;> scalar_tac)
  all_goals omega

/-! ## `POS-12`: `original_position` -/

theorem original_position_loop_spec
    (windows : Slice (Usize × Usize × Usize × Usize))
    (position : Usize) (is_end : Bool) (pb pa i : Usize)
    (hi : i.val ≤ windows.val.length) :
    anchors.original_position_loop windows position is_end pb pa i ⦃ r =>
      r.val = originalPositionSpec pb.val pa.val position.val is_end (windows.val.drop i.val) ⦄ := by
  unfold anchors.original_position_loop
  apply loop.spec_decr_nat
    (fun st : Usize × Usize × Usize => windows.val.length - st.2.2.val)
    (fun st : Usize × Usize × Usize =>
      st.2.2.val ≤ windows.val.length ∧
      originalPositionSpec st.1.val st.2.1.val position.val is_end (windows.val.drop st.2.2.val) =
        originalPositionSpec pb.val pa.val position.val is_end (windows.val.drop i.val))
  · intro ⟨ cur_pb, cur_pa, j ⟩ ⟨ hj, heq ⟩
    simp only at hj heq
    unfold anchors.original_position_loop.body
    try dsimp only
    split
    next hlt =>
      have hjlt : j.val < windows.val.length := by scalar_tac
      step as ⟨ t, ht ⟩
      obtain ⟨ bs, be, as_, ae ⟩ := t
      have hdrop : windows.val.drop j.val = (bs, be, as_, ae) :: windows.val.drop (j.val + 1) := by
        rw [List.drop_eq_getElem_cons hjlt, ← ht]
      rw [hdrop] at heq
      change (if position < as_ then do
          let i2 ← lift (core.num.Usize.saturating_sub position cur_pa)
          let before_end1 ← lift (core.num.Usize.saturating_add cur_pb i2)
          ok (ControlFlow.done before_end1)
        else if position = as_ then
          if is_end then
            if position <= ae then
              if position = ae then ok (ControlFlow.done be)
              else if is_end then ok (ControlFlow.done be) else ok (ControlFlow.done bs)
            else do let i2 ← j + 1#usize; ok (ControlFlow.cont (be, ae, i2))
          else do
            let i2 ← lift (core.num.Usize.saturating_sub position cur_pa)
            let before_end1 ← lift (core.num.Usize.saturating_add cur_pb i2)
            ok (ControlFlow.done before_end1)
        else if position <= ae then
          if position = ae then ok (ControlFlow.done be)
          else if is_end then ok (ControlFlow.done be) else ok (ControlFlow.done bs)
        else do let i2 ← j + 1#usize; ok (ControlFlow.cont (be, ae, i2))) ⦃ _ ⦄
      split
      next hplt =>
        simp only [lift, bind_ok, WP.spec_ok, saturating_add_val, saturating_sub_val]
        rw [← heq]
        have hcond : position.val < as_.val ∨ (position.val = as_.val ∧ is_end = false) :=
          Or.inl (by scalar_tac)
        simp only [originalPositionSpec, hcond, ↓reduceIte]
      next hpge =>
        split
        next hpeq =>
          cases is_end
          · simp only [Bool.false_eq_true, ↓reduceIte, lift, bind_ok, WP.spec_ok,
              saturating_add_val, saturating_sub_val]
            rw [← heq, originalPositionSpec]
            split_ifs <;> scalar_tac
          · simp only [↓reduceIte]
            split
            next hle_ae =>
              split
              next heq_ae =>
                simp only [WP.spec_ok]
                rw [← heq, originalPositionSpec]
                split_ifs <;> scalar_tac
              next hne_ae =>
                simp only [WP.spec_ok]
                rw [← heq, originalPositionSpec]
                split_ifs <;> scalar_tac
            next hgt_ae =>
              step as ⟨ j1, hj1 ⟩
              refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
              rw [← heq, hj1, originalPositionSpec]
              split_ifs <;> scalar_tac
        next hpne =>
          split
          next hle_ae =>
            split
            next heq_ae =>
              simp only [WP.spec_ok]
              rw [← heq, originalPositionSpec]
              split_ifs <;> scalar_tac
            next hne_ae =>
              cases is_end
              · simp only [Bool.false_eq_true, ↓reduceIte, WP.spec_ok]
                rw [← heq, originalPositionSpec]
                split_ifs <;> scalar_tac
              · simp only [↓reduceIte, WP.spec_ok]
                rw [← heq, originalPositionSpec]
                split_ifs <;> scalar_tac
          next hgt_ae =>
            step as ⟨ j1, hj1 ⟩
            refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
            rw [← heq, hj1, originalPositionSpec]
            split_ifs <;> scalar_tac
    next hge =>
      have hjeq : j.val = windows.val.length := by scalar_tac
      simp only [lift, bind_ok, WP.spec_ok, saturating_add_val, saturating_sub_val]
      rw [← heq, hjeq, List.drop_length]
      rfl
  · exact ⟨ hi, rfl ⟩

/-- `anchors.original_position` is total and implements `originalPositionSpec` (`POS-12`). -/
theorem original_position_spec (windows : Slice (Usize × Usize × Usize × Usize))
    (position : Usize) (is_end : Bool) :
    anchors.original_position windows position is_end ⦃ r =>
      r.val = originalPositionSpec 0 0 position.val is_end windows.val ⦄ := by
  unfold anchors.original_position
  have h := original_position_loop_spec windows position is_end 0#usize 0#usize 0#usize (by scalar_tac)
  simpa using h

private theorem originalPositionSpec_inverts_aux (prev_before prev_after orig : Nat)
    (is_end : Bool) (ws : List (Usize × Usize × Usize × Usize))
    (hgap : GapPreserving prev_before prev_after ws)
    (hout : OutsideBefore prev_before orig ws)
    (hfit : orig ≤ Usize.max) :
    originalPositionSpec prev_before prev_after (forwardOutside prev_before prev_after orig ws)
      is_end ws = orig := by
  induction ws generalizing prev_before prev_after with
  | nil =>
      simp only [OutsideBefore] at hout
      simp only [forwardOutside, originalPositionSpec]
      have : prev_before + (prev_after + (orig - prev_before) - prev_after) = orig := by omega
      rw [this, Nat.min_eq_left hfit]
  | cons w rest ih =>
      obtain ⟨ bs, be, as_, ae ⟩ := w
      obtain ⟨ hpb, hbs, hpa, hae, hgap_eq, hgap_rest ⟩ := hgap
      rcases hout with ⟨ hge_pb, hlt_bs ⟩ | ⟨ hgt_be, hout_rest ⟩
      · have hle_bs : orig ≤ bs.val := by omega
        have hlt_as : prev_after + (orig - prev_before) < as_.val := by omega
        simp only [forwardOutside, hle_bs, ↓reduceIte, originalPositionSpec, hlt_as, true_or]
        have : prev_before + (prev_after + (orig - prev_before) - prev_after) = orig := by omega
        rw [this, Nat.min_eq_left hfit]
      · have hnle_bs : ¬ orig ≤ bs.val := by omega
        simp only [forwardOutside, hnle_bs, ↓reduceIte]
        have hfwd_gt : ∀ pb pa (l : List (Usize × Usize × Usize × Usize)),
            GapPreserving pb pa l → pb < orig → OutsideBefore pb orig l →
            pa < forwardOutside pb pa orig l := by
          intro pb pa l
          induction l generalizing pb pa with
          | nil => intro _ hlt _; simp [forwardOutside]; omega
          | cons x xs ihl =>
              obtain ⟨ xbs, xbe, xas, xae ⟩ := x
              intro ⟨ _, _, xpa, xae', _, xrest ⟩ hlt xout
              unfold forwardOutside
              split_ifs with hle
              · omega
              · rcases xout with ⟨ _, hlt' ⟩ | ⟨ hgt', xr ⟩
                · omega
                · have := ihl xbe.val xae.val xrest hgt' xr
                  omega
        have hgt_ae : ae.val < forwardOutside be.val ae.val orig rest :=
          hfwd_gt be.val ae.val rest hgap_rest hgt_be hout_rest
        have hnot1 : ¬ (forwardOutside be.val ae.val orig rest < as_.val ∨
            (forwardOutside be.val ae.val orig rest = as_.val ∧ is_end = false)) := by
          intro h; rcases h with h1 | ⟨ h2, _ ⟩ <;> omega
        have hnot2 : ¬ forwardOutside be.val ae.val orig rest ≤ ae.val := by omega
        simp only [originalPositionSpec, hnot1, hnot2, ↓reduceIte]
        exact ih be.val ae.val hgap_rest hout_rest

/-- `POS-12` inversion: on any `GapPreserving` journal window list, calling
`anchors.original_position` on the forward image of an original byte offset
outside every `before` window recovers `orig` byte for byte. -/
theorem original_position_inverts_outside
    (windows : Slice (Usize × Usize × Usize × Usize))
    (orig : Nat) (pos : Usize) (is_end : Bool)
    (hgap : GapPreserving 0 0 windows.val)
    (hout : OutsideBefore 0 orig windows.val)
    (hfit : orig ≤ Usize.max)
    (hpos : pos.val = forwardOutside 0 0 orig windows.val) :
    anchors.original_position windows pos is_end ⦃ r => r.val = orig ⦄ := by
  apply WP.spec_mono (original_position_spec windows pos is_end)
  intro r hr
  rw [hr, hpos]
  exact originalPositionSpec_inverts_aux 0 0 orig is_end windows.val hgap hout hfit

end Strop.Kernel
