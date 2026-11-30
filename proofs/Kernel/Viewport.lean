import Extracted.StropKernel
import Kernel.EditMap
import Kernel.Layout

/-!
# Viewport geometry (measured-performance RFC, 0.79 amendment)

Theorems over the Aeneas translation of `strop_kernel::viewport`. Frame
preparation admits analysis for the lines `rows` names and paint walks the
same window; a pane's top is kept by `clamp_top`; a picker's list window by
`follow`; every glyph, overlay and caret projects through `clip`.

- `rows_spec`: `rows top h n` is `window top h n = (min top n, min (top + h) n)`.
- `rows_crop`: the window is ordered, inside the document, at most `h` lines,
  holds a line exactly when it is a line of the document at or below `top`
  and above `top + h`, and painting it equals painting the whole document
  with the first `top` lines dropped and `h` kept.
- `clamp_top_spec`: the top is `min top (content - height)`, never moves
  down, and the pane then shows `min height content` content rows.
- `follow_spec`: the selection is on screen; an on-screen selection keeps
  its window.
- `clip_spec`: `none` exactly when the glyph's cells miss the window;
  otherwise the visible cells are the intersection, moved to the window's
  origin, and the glyph is complete exactly when it lies inside the window.
- `clip_crop`: over a row of glyph widths laid end to end, glyph `k`'s
  clipped cells are exactly the window columns whose row cell lies in glyph
  `k`; so the clipped glyphs are disjoint and in row order and together
  they are the row's cells inside the window. A glyph cut by an edge is
  never complete.
- `covers_spec`: `covers a b` exactly when every cell of `b` is a cell of
  `a`.

The pointer (mouse RFC) runs the painter backwards:

- `cell_at_clip`: no text cell in the gutter, and a click on any screen cell
  `clip` gave a glyph lands in that glyph.
- `glyph_at_spec`: over ascending glyph starts, a cell of glyph `i` picks
  `i`: both cells of a wide glyph pick it, never the glyph after.
- `glyph_at_bound`: the answer is a glyph, or the end of the line only past
  its end in Insert or Visual (or on an empty line).
- `glyph_at_monotone`: a cell further right never picks a glyph further
  left.
- `line_at_rows`: the line is one the window `rows` shows, and the row's own
  line when the document has it.
- `keep_spec`: the row is in the window and on the document; the selection
  itself when shown, else the nearest edge.
- `keep_follow`: after a scroll pulls the selection in with `keep`, the
  next frame's `follow` leaves the top where the scroll put it.
- `pick_spec`: the first rectangle that holds the cell, `none` exactly when
  none does.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel.Viewport

attribute [local scalar_tac_simps] saturating_add_val saturating_sub_val

/-- Walk straight-line code: take each branch, step each checked operation. -/
macro "walk" : tactic =>
  `(tactic| repeat' (first | simp only [bind_ok, WP.spec_ok] | split | step))

theorem least_spec (a b : Usize) :
    viewport.least a b ⦃ r => r.val = min a.val b.val ⦄ := by
  unfold viewport.least
  split_ifs with h
  · simp only [WP.spec_ok]; scalar_tac
  · simp only [WP.spec_ok]; scalar_tac

/-! ## The line window -/

/-- The lines `first..end` a pane of `h` rows shows from `top` over `n`. -/
def window (top h n : Nat) : Nat × Nat := (min top n, min (top + h) n)

/-- `rows` computes `window`, for every input. -/
theorem rows_spec (top h n : Usize) :
    viewport.rows top h n ⦃ r =>
      r.1.val = (window top.val h.val n.val).1 ∧ r.2.val = (window top.val h.val n.val).2 ⦄ := by
  unfold viewport.rows viewport.least
  simp only [lift, bind_ok]
  split_ifs with h1 h2 h2 <;> simp only [bind_ok, WP.spec_ok, window] <;> scalar_tac

theorem take_min_length {α : Type} (l : List α) (h : Nat) :
    l.take (min h l.length) = l.take h := by
  rw [← List.take_take, List.take_of_length_le (Nat.le_refl _)]

/-- The window is the document cropped to the pane. -/
theorem rows_crop {α : Type} (top h n : Usize) :
    viewport.rows top h n ⦃ r =>
      r.1.val ≤ r.2.val ∧ r.2.val ≤ n.val ∧ r.2.val - r.1.val ≤ h.val ∧
      (∀ l, (r.1.val ≤ l ∧ l < r.2.val) ↔ (top.val ≤ l ∧ l < top.val + h.val ∧ l < n.val)) ∧
      ∀ doc : List α, doc.length = n.val →
        (doc.drop r.1.val).take (r.2.val - r.1.val) = (doc.drop top.val).take h.val ⦄ := by
  apply WP.spec_mono (rows_spec top h n)
  rintro ⟨ f, e ⟩ ⟨ hf, he ⟩
  dsimp only [window] at hf he ⊢
  refine ⟨ by omega, by omega, by omega, fun l => by omega, ?_ ⟩
  intro doc hlen
  by_cases ht : top.val < n.val
  · have hlen' : (doc.drop top.val).length = n.val - top.val := by simp [hlen]
    rw [hf, he, show min top.val n.val = top.val by omega,
      show min (top.val + h.val) n.val - top.val = min h.val (doc.drop top.val).length by omega,
      take_min_length]
  · rw [hf, show min top.val n.val = n.val by omega]
    have h1 : doc.drop n.val = [] := List.drop_eq_nil_of_le (by omega)
    have h2 : doc.drop top.val = [] := List.drop_eq_nil_of_le (by omega)
    simp [h1, h2]

/-! ## A pane's top -/

/-- The top stays at or above the document's last full screen, never moves
down, and from it the pane shows as many content rows as it can. -/
theorem clamp_top_spec (top h c : Usize) :
    viewport.clamp_top top h c ⦃ r =>
      r.val = min top.val (c.val - h.val) ∧ r.val ≤ top.val ∧
      min (r.val + h.val) c.val - r.val = min h.val c.val ⦄ := by
  unfold viewport.clamp_top
  simp only [lift, bind_ok]
  have hs := saturating_sub_val c h
  apply WP.spec_mono (least_spec top _)
  intro r hr
  rw [hs] at hr
  omega

/-! ## The list window -/

/-- With room for a row, the selection of a list is on screen; a selection
already on screen keeps its window. -/
theorem follow_spec (top s v len : Usize) :
    viewport.follow top s v len ⦃ r =>
      (0 < v.val → s.val < len.val → r.val ≤ s.val ∧ s.val < r.val + v.val) ∧
      (top.val ≤ s.val → s.val < top.val + v.val → top.val < len.val → r.val = top.val) ⦄ := by
  unfold viewport.follow viewport.least
  simp only [lift, bind_ok]
  walk
  all_goals scalar_tac

/-! ## A glyph inside the window -/

/-- With `G = cell..cell + w` and `W = o..o + n` (neither past the platform
bound): `none` exactly when they do not meet; otherwise the visible cells
are `G ∩ W` moved left by `o`, the glyph is complete exactly when `G ⊆ W`,
and the visible cells stay inside the window. -/
theorem clip_spec (cell w o n : Usize) :
    viewport.clip cell w o n ⦃ r =>
      cell.val + w.val ≤ Usize.max → o.val + n.val ≤ Usize.max →
      (r = none ↔ min (cell.val + w.val) (o.val + n.val) ≤ max cell.val o.val) ∧
      ∀ c, r = some c →
        c.x.val = max cell.val o.val - o.val ∧
        c.width.val = min (cell.val + w.val) (o.val + n.val) - max cell.val o.val ∧
        (c.complete = true ↔ o.val ≤ cell.val ∧ cell.val + w.val ≤ o.val + n.val) ∧
        c.x.val + c.width.val ≤ n.val ⦄ := by
  unfold viewport.clip viewport.least
  simp only [lift, bind_ok]
  have he := saturating_add_val cell w
  have hw := saturating_add_val o n
  walk
  all_goals first
    | scalar_tac
    | (intro hc hwin
       have hE : (core.num.Usize.saturating_add cell w).val = cell.val + w.val := by rw [he]; omega
       have hR : (core.num.Usize.saturating_add o n).val = o.val + n.val := by rw [hw]; omega
       simp only [reduceCtorEq, Option.some.injEq, false_iff, true_iff, forall_eq',
         decide_eq_true_eq, UScalar.eq_equiv, decide_true, Bool.false_eq_true,
         not_and, not_le, and_true, IsEmpty.forall_iff, implies_true, hE, hR]
       clear he hw
       scalar_tac)

/-- The visible row is the whole row laid out and cropped: over glyph widths
`ws` laid end to end, glyph `k` (at cell `(ws.take k).sum`) shows exactly
the window columns whose row cell lies in it, and a glyph cut by either
edge of the window is never complete. -/
theorem clip_crop (ws : List Nat) (k : Nat) (hk : k < ws.length) (cell w o n : Usize)
    (hcell : cell.val = (ws.take k).sum) (hw : w.val = ws[k])
    (hrow : ws.sum ≤ Usize.max) (hwin : o.val + n.val ≤ Usize.max) :
    viewport.clip cell w o n ⦃ r =>
      (∀ col, (∃ c, r = some c ∧ c.x.val ≤ col ∧ col < c.x.val + c.width.val) ↔
        (col < n.val ∧ (ws.take k).sum ≤ o.val + col ∧ o.val + col < (ws.take (k + 1)).sum)) ∧
      (∀ c, r = some c → c.complete = true →
        o.val ≤ (ws.take k).sum ∧ (ws.take (k + 1)).sum ≤ o.val + n.val) ⦄ := by
  have hsucc : (ws.take (k + 1)).sum = (ws.take k).sum + ws[k] := by
    rw [List.sum_take_succ _ _ hk]
  have hle : (ws.take (k + 1)).sum ≤ ws.sum := by
    have := List.sum_append (l₁ := ws.take (k + 1)) (l₂ := ws.drop (k + 1))
    rw [List.take_append_drop] at this
    omega
  apply WP.spec_mono (clip_spec cell w o n)
  intro r hr
  obtain ⟨ hnone, hsome ⟩ := hr (by omega) hwin
  rw [hsucc, ← hcell, ← hw]
  refine ⟨ fun col => ?_, fun c hc hcomp => ?_ ⟩
  · cases r with
    | none =>
      have := hnone.mp rfl
      simp only [reduceCtorEq, false_and, exists_false, false_iff]
      omega
    | some c =>
      obtain ⟨ hx, hwd, _, _ ⟩ := hsome c rfl
      simp only [Option.some.injEq, exists_eq_left']
      omega
  · exact (hsome c hc).2.2.1.mp hcomp

/-! ## One rectangle over another -/

/-- `covers a b` exactly when every cell of `b` is a cell of `a`. -/
theorem covers_spec (a b : viewport.Rect) :
    viewport.covers a b ⦃ r =>
      r = true ↔ ∀ i j, b.x.val ≤ i → i < b.x.val + b.width.val →
        b.y.val ≤ j → j < b.y.val + b.height.val →
        a.x.val ≤ i ∧ i < a.x.val + a.width.val ∧ a.y.val ≤ j ∧ j < a.y.val + a.height.val ⦄ := by
  unfold viewport.covers
  walk
  all_goals
    try simp only [decide_eq_true_eq, Bool.false_eq_true, false_iff, true_iff]
    first
    | (intro i j _ _ _ _; scalar_tac)
    | (constructor
       · intro _ i j _ _ _ _; scalar_tac
       · intro hall
         have h1 := hall b.x.val b.y.val (by omega) (by scalar_tac) (by omega) (by scalar_tac)
         have h2 := hall (b.x.val + b.width.val - 1) (b.y.val + b.height.val - 1)
           (by scalar_tac) (by scalar_tac) (by scalar_tac) (by scalar_tac)
         scalar_tac)
    | (intro hall
       have h1 := hall b.x.val b.y.val (by omega) (by scalar_tac) (by omega) (by scalar_tac)
       have h2 := hall (b.x.val + b.width.val - 1) (b.y.val + b.height.val - 1)
         (by scalar_tac) (by scalar_tac) (by scalar_tac) (by scalar_tac)
       scalar_tac)

/-! ## The pointer -/

/-- A click on screen column `x`: no text cell in the gutter, and on any
column the painter gave a glyph through `clip` (shifted by the inset), a
cell of that glyph. -/
theorem cell_at_clip (x inset o : Usize) :
    viewport.cell_at x inset o ⦃ r =>
      (r = none ↔ x.val < inset.val) ∧
      ∀ (cell w n : Usize) (c : viewport.Clip), viewport.clip cell w o n = ok (some c) →
        cell.val + w.val ≤ Usize.max → o.val + n.val ≤ Usize.max →
        inset.val + c.x.val ≤ x.val → x.val < inset.val + c.x.val + c.width.val →
        ∃ k, r = some k ∧ cell.val ≤ k.val ∧ k.val < cell.val + w.val ⦄ := by
  unfold viewport.cell_at
  split
  · simp only [WP.spec_ok, reduceCtorEq, true_iff, false_and, exists_false]
    refine ⟨ by assumption, ?_ ⟩
    intro cell w n c _ _ _ hlo _
    scalar_tac
  · step as ⟨ d, hd ⟩
    simp only [lift, bind_ok, WP.spec_ok, reduceCtorEq, false_iff, Option.some.injEq,
      exists_eq_left']
    refine ⟨ by scalar_tac, ?_ ⟩
    intro cell w n c hc hcw hon hlo hhi
    have hs := clip_spec cell w o n
    rw [hc, WP.spec_ok] at hs
    obtain ⟨ _, hsome ⟩ := hs hcw hon
    obtain ⟨ hx, hwd, _, _ ⟩ := hsome c rfl
    have := saturating_add_val d o
    scalar_tac

/-- Glyph starts in order: an earlier glyph never starts after a later one. -/
def Ascending (l : List Usize) : Prop :=
  ∀ j k (hj : j < l.length) (hk : k < l.length), j ≤ k → l[j].val ≤ l[k].val

/-- The walk over glyph starts from `i` stops at the first glyph at or after
`i` that starts past `cell`, or at the end of the line. -/
theorem glyph_at_loop_spec (starts : Slice Usize) (cell n i : Usize)
    (hn : n.val = starts.val.length) (hin : i.val ≤ n.val) :
    viewport.glyph_at_loop starts cell n i ⦃ r =>
      i.val ≤ r.val ∧ r.val ≤ n.val ∧
      (∀ j (h : j < starts.val.length), i.val ≤ j → j < r.val → starts.val[j].val ≤ cell.val) ∧
      (∀ h : r.val < starts.val.length, cell.val < starts.val[r.val].val) ⦄ := by
  unfold viewport.glyph_at_loop
  apply loop.spec_decr_nat (fun k : Usize => n.val - k.val)
    (fun k : Usize => i.val ≤ k.val ∧ k.val ≤ n.val ∧
      ∀ j (h : j < starts.val.length), i.val ≤ j → j < k.val → starts.val[j].val ≤ cell.val)
  · intro k ⟨ hik, hkn, hbefore ⟩
    unfold viewport.glyph_at_loop.body
    split
    next hlt =>
      have hk : k.val < starts.val.length := by scalar_tac
      step as ⟨ s, hs ⟩
      split
      next hle =>
        step as ⟨ k1, hk1 ⟩
        refine ⟨ by scalar_tac, by scalar_tac, ?_, by scalar_tac ⟩
        intro j hj hij hjk
        by_cases hjlt : j < k.val
        · exact hbefore j hj hij hjlt
        · have : j = k.val := by scalar_tac
          subst this
          rw [← hs]; scalar_tac
      next hgt =>
        simp only [WP.spec_ok]
        refine ⟨ hik, hkn, hbefore, fun h => ?_ ⟩
        rw [← hs]; scalar_tac
    next hge =>
      simp only [WP.spec_ok]
      refine ⟨ hik, hkn, hbefore, fun h => ?_ ⟩
      scalar_tac
  · exact ⟨ Nat.le_refl _, hin, fun j _ h1 h2 => absurd h2 (by omega) ⟩

/-- Over ascending starts, a cell of glyph `i` (from its first cell up to the
next glyph's, or the end of the line for the last) picks glyph `i`. -/
theorem glyph_at_spec (starts : Slice Usize) (e cell : Usize) (p : Bool) (i : Nat)
    (hasc : Ascending starts.val) (hi : i < starts.val.length)
    (hlo : starts.val[i].val ≤ cell.val)
    (hhi : ∀ h : i + 1 < starts.val.length, cell.val < starts.val[i + 1].val)
    (hend : cell.val < e.val) :
    viewport.glyph_at starts e cell p ⦃ r => r.val = i ⦄ := by
  unfold viewport.glyph_at
  dsimp only
  split
  next h0 => scalar_tac
  next h0 =>
    split
    next hge => scalar_tac
    next hlt =>
      apply WP.spec_bind (glyph_at_loop_spec starts cell _ 1#usize (by simp) (by scalar_tac))
      intro r ⟨ h1r, hrn, hbefore, hafter ⟩
      step as ⟨ q, hq ⟩
      by_cases hri : r.val ≤ i
      · exfalso
        have hr : r.val < starts.val.length := by scalar_tac
        have := hafter hr
        have := hasc r.val i hr hi hri
        omega
      · by_cases hgt : i + 1 < r.val
        · exfalso
          have hi1 : i + 1 < starts.val.length := by scalar_tac
          have := hbefore (i + 1) hi1 (by scalar_tac) hgt
          have := hhi hi1
          omega
        · scalar_tac

/-- The answer is a glyph a cursor can sit on: below the glyph count, or the
end of the line only past its end with `past_end` (or on an empty line);
past the end it is the last glyph, or the end with `past_end`. -/
theorem glyph_at_bound (starts : Slice Usize) (e cell : Usize) (p : Bool) :
    viewport.glyph_at starts e cell p ⦃ r =>
      (r.val < starts.val.length ∨
        (r.val = starts.val.length ∧ (p = true ∨ starts.val.length = 0))) ∧
      (e.val ≤ cell.val → 0 < starts.val.length →
        r.val = if p then starts.val.length else starts.val.length - 1) ⦄ := by
  unfold viewport.glyph_at
  dsimp only
  split
  next h0 => simp only [WP.spec_ok]; scalar_tac
  next h0 =>
    split
    next hge =>
      split
      next hp => simp only [WP.spec_ok, hp]; scalar_tac
      next hp =>
        step as ⟨ q, hq ⟩
        simp only [Bool.not_eq_true] at hp
        simp only [hp]
        scalar_tac
    next hlt =>
      apply WP.spec_bind (glyph_at_loop_spec starts cell _ 1#usize (by simp) (by scalar_tac))
      intro r ⟨ h1r, hrn, _, _ ⟩
      step as ⟨ q, hq ⟩
      scalar_tac

/-- A cell further right never picks a glyph further left. -/
theorem glyph_at_monotone (starts : Slice Usize) (e c1 c2 : Usize) (p : Bool)
    (hc : c1.val ≤ c2.val) :
    viewport.glyph_at starts e c1 p ⦃ r1 =>
      viewport.glyph_at starts e c2 p ⦃ r2 => r1.val ≤ r2.val ⦄ ⦄ := by
  unfold viewport.glyph_at
  dsimp only
  split
  next h0 => simp only [WP.spec_ok]; scalar_tac
  next h0 =>
    split
    next hge1 =>
      have hge2 : c2 ≥ e := by scalar_tac
      try simp only [hge2, ↓reduceIte]
      walk
      all_goals scalar_tac
    next hlt1 =>
      apply WP.spec_bind (glyph_at_loop_spec starts c1 _ 1#usize (by simp) (by scalar_tac))
      intro r1 ⟨ h1r1, hr1n, hbefore1, hafter1 ⟩
      step as ⟨ q1, hq1 ⟩
      split
      next hge2 =>
        walk
        all_goals scalar_tac
      next hlt2 =>
        apply WP.spec_bind (glyph_at_loop_spec starts c2 _ 1#usize (by simp) (by scalar_tac))
        intro r2 ⟨ h1r2, hr2n, hbefore2, hafter2 ⟩
        step as ⟨ q2, hq2 ⟩
        by_cases hlt : r2.val < r1.val
        · exfalso
          have hr2 : r2.val < starts.val.length := by scalar_tac
          have := hafter2 hr2
          have := hbefore1 r2.val hr2 (by scalar_tac) hlt
          omega
        · scalar_tac

/-- The line a pane shows on a row is on the document, is the row's own line
when the document has it, and lies in the window `rows` names. -/
theorem line_at_rows (top row lines : Usize) :
    viewport.line_at top row lines ⦃ r =>
      (0 < lines.val → r.val < lines.val) ∧
      (top.val + row.val < lines.val → r.val = top.val + row.val) ∧
      ∀ h : Usize, row.val < h.val → top.val < lines.val →
        viewport.rows top h lines ⦃ w => w.1.val ≤ r.val ∧ r.val < w.2.val ⦄ ⦄ := by
  unfold viewport.line_at
  simp only [lift, bind_ok]
  have ha := saturating_add_val top row
  have hs := saturating_sub_val lines 1#usize
  apply WP.spec_mono (least_spec _ _)
  intro r hr
  rw [ha, hs] at hr
  refine ⟨ by scalar_tac, by scalar_tac, fun h hrow htop => ?_ ⟩
  apply WP.spec_mono (rows_spec top h lines)
  intro w ⟨ h1, h2 ⟩
  simp only [window] at h1 h2
  scalar_tac

/-- The row `keep` answers is on the document and in the window; it is the
selection when the window shows it, else the window's nearest edge. -/
theorem keep_spec (s top v len : Usize) :
    viewport.keep s top v len ⦃ r =>
      (0 < len.val → r.val < len.val) ∧
      (top.val < len.val → top.val ≤ r.val ∧ r.val < top.val + max v.val 1) ∧
      (top.val ≤ s.val → s.val < top.val + max v.val 1 → s.val < len.val → r.val = s.val) ∧
      (top.val < len.val → s.val < top.val → r.val = top.val) ∧
      (top.val < len.val → top.val + max v.val 1 ≤ s.val →
        r.val = min (top.val + max v.val 1 - 1) (len.val - 1)) ⦄ := by
  unfold viewport.keep viewport.least
  simp only [lift, bind_ok]
  have hs := saturating_sub_val len 1#usize
  walk
  all_goals
    try have := saturating_add_val top (core.num.Usize.saturating_sub len 1#usize)
    scalar_tac

/-- After a scroll moves a clamped top and pulls the selection in with
`keep`, the next frame's `follow` leaves the top where the scroll put it. -/
theorem keep_follow (s top v len : Usize) :
    viewport.keep s top v len ⦃ r =>
      ∀ t : Usize, viewport.clamp_top t v len = ok top → 0 < v.val → 0 < len.val →
        viewport.follow top r v len ⦃ f => f = top ⦄ ⦄ := by
  unfold viewport.keep viewport.least
  simp only [lift, bind_ok]
  have hs := saturating_sub_val len 1#usize
  walk
  all_goals
    intro t hc hv hl
    have hct := clamp_top_spec t v len
    rw [hc, WP.spec_ok] at hct
    apply WP.spec_mono (follow_spec top _ v len)
    intro f ⟨ _, hkeep ⟩
    apply UScalar.eq_of_val_eq
    apply hkeep <;> scalar_tac

/-- A rectangle holds the cell `(x, y)`. -/
def HoldsCell (r : viewport.Rect) (x y : Nat) : Prop :=
  r.x.val ≤ x ∧ x < r.x.val + r.width.val ∧ r.y.val ≤ y ∧ y < r.y.val + r.height.val

/-- What `pick` answers: the first rectangle holding the cell, or that none
does. -/
def Picked (l : List viewport.Rect) (x y : Nat) : Option Usize → Prop
  | none => ∀ j (h : j < l.length), ¬ HoldsCell l[j] x y
  | some i => ∃ h : i.val < l.length, HoldsCell l[i.val] x y ∧
      ∀ j (hj : j < i.val), ¬ HoldsCell (l[j]'(by omega)) x y

theorem pick_loop_spec (rects : Slice viewport.Rect) (x y k : Usize)
    (hk : k.val ≤ rects.val.length)
    (hbefore : ∀ j (h : j < rects.val.length), j < k.val → ¬ HoldsCell rects.val[j] x.val y.val) :
    viewport.pick_loop rects x y k ⦃ r => Picked rects.val x.val y.val r ⦄ := by
  unfold viewport.pick_loop
  apply loop.spec_decr_nat (fun k : Usize => rects.val.length - k.val)
    (fun k : Usize => k.val ≤ rects.val.length ∧
      ∀ j (h : j < rects.val.length), j < k.val → ¬ HoldsCell rects.val[j] x.val y.val)
  · intro k ⟨ hk, hbefore ⟩
    unfold viewport.pick_loop.body
    try dsimp only
    split
    next hlt =>
      have hlt' : k.val < rects.val.length := by scalar_tac
      step as ⟨ r, hr ⟩
      -- every miss steps to the next rectangle with the same invariant
      have miss : ¬ HoldsCell rects.val[k.val] x.val y.val →
          ∀ k1 : Usize, k1.val = k.val + 1 →
          k1.val ≤ rects.val.length ∧
            (∀ j (h : j < rects.val.length), j < k1.val → ¬ HoldsCell rects.val[j] x.val y.val) ∧
          rects.val.length - k1.val < rects.val.length - k.val := by
        intro hno k1 hk1
        refine ⟨ by omega, fun j hj hjk => ?_, by omega ⟩
        by_cases hjlt : j < k.val
        · exact hbefore j hj hjlt
        · have : j = k.val := by omega
          subst this; exact hno
      walk
      all_goals first
        | (simp only [Picked]
           refine ⟨ hlt', ?_, fun j hj => hbefore j (by omega) hj ⟩
           simp only [HoldsCell, ← hr]
           scalar_tac)
        | (apply miss
           · simp only [HoldsCell, ← hr]; scalar_tac
           · scalar_tac)
    next hge =>
      simp only [WP.spec_ok, Picked]
      intro j hj
      exact hbefore j hj (by scalar_tac)
  · exact ⟨ hk, hbefore ⟩

/-- `pick` answers the first rectangle that holds the cell, and `none`
exactly when none does. -/
theorem pick_spec (rects : Slice viewport.Rect) (x y : Usize) :
    viewport.pick rects x y ⦃ r => Picked rects.val x.val y.val r ⦄ := by
  unfold viewport.pick
  exact pick_loop_spec rects x y 0#usize (by simp) (fun j _ hj => by simp at hj)

end Strop.Kernel.Viewport
