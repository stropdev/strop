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

end Strop.Kernel.Viewport
