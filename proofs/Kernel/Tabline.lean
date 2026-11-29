import Extracted.StropKernel
import Kernel.EditMap

/-!
# Tab line fit (plans/0113 §5, measured-performance RFC D9)

Theorems over the Aeneas translation of `strop_kernel::tabline`. The tab
line shows tab pages `first..end`, names cut to `cap`, and with `short` only
the current label keeps its name; `render/tabline.rs` paints exactly that.

- `named_spec`: a label keeps its name unless the row is short, and the
  current label always keeps it.
- `fit_spec`: `fit` never fails, and for a current tab page that exists and
  labels whose cells all together fit a `usize`: the current tab page is
  shown, the tab pages shown are a range of the real ones, and the row
  (`rowSpec`: the labels shown, plus one cell for `‹` and one for `›` where
  tab pages go on) is no wider than the screen unless the current label is
  shown alone (the paint clips it then).
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel.Tabline

attribute [local scalar_tac_simps] saturating_add_val

/-- Walk straight-line code: take each branch, step each checked operation. -/
macro "walk" : tactic =>
  `(tactic| repeat' (first | simp only [bind_ok, WP.spec_ok] | dsimp only | split | step))

/-- A label keeps its name unless the row is short; the current label
always keeps it. -/
theorem named_spec (f : tabline.Fit) (i c : Usize) :
    tabline.named f i c ⦃ r =>
      r = (!f.short || decide (i.val = c.val)) ∧ (i.val = c.val → r = true) ⦄ := by
  unfold tabline.named
  split <;> simp_all [UScalar.eq_equiv]

/-! ## The row's cells -/

/-- One label's cells, named with its name cut to `cap`, or unnamed. -/
def labelSpec (l : tabline.Label) (cap : Nat) (named : Bool) : Nat :=
  if named then l.base.val + 1 + min l.name.val cap else l.base.val

/-- The cells of labels `k..stop`. -/
def rowFrom (ls : List tabline.Label) (current cap : Nat) (short : Bool) (k stop : Nat) : Nat :=
  if h : k < stop ∧ k < ls.length then
    labelSpec ls[k] cap (!short || decide (k = current)) + rowFrom ls current cap short (k + 1) stop
  else 0
termination_by ls.length - k

/-- The row showing tab pages `first..stop`, `‹` and `›` included. -/
def rowSpec (ls : List tabline.Label) (current first stop cap : Nat) (short : Bool) : Nat :=
  rowFrom ls current cap short first stop + (if 0 < first then 1 else 0) +
    (if stop < ls.length then 1 else 0)

/-- Every label whole from `k` on. -/
def fullFrom (ls : List tabline.Label) (k : Nat) : Nat :=
  if h : k < ls.length then ls[k].base.val + 1 + ls[k].name.val + fullFrom ls (k + 1) else 0
termination_by ls.length - k

/-- Every label whole, with both arrows, fits a `usize`. -/
def Fits (ls : List tabline.Label) : Prop := fullFrom ls 0 + 2 ≤ Usize.max

theorem labelSpec_le (l : tabline.Label) (cap : Nat) (named : Bool) :
    labelSpec l cap named ≤ l.base.val + 1 + l.name.val := by
  unfold labelSpec; split <;> omega

theorem rowFrom_le (ls : List tabline.Label) (current cap : Nat) (short : Bool) (k stop : Nat) :
    rowFrom ls current cap short k stop ≤ fullFrom ls k := by
  fun_induction rowFrom ls current cap short k stop with
  | case1 k h ih =>
    conv => rhs; rw [fullFrom]
    simp only [h.2, ↓reduceDIte]
    have := labelSpec_le ls[k] cap (!short || decide (k = current))
    omega
  | case2 k h => exact Nat.zero_le _

theorem label_cells_spec (l : tabline.Label) (cap : Usize) (named : Bool) :
    tabline.label_cells l cap named ⦃ r => r.val = min (labelSpec l cap.val named) Usize.max ⦄ := by
  unfold tabline.label_cells labelSpec
  simp only [lift, bind_ok]
  split <;> (try split) <;> simp only [WP.spec_ok, bind_ok] <;> scalar_tac

/-- The loop over the labels shown adds their cells, saturating. -/
theorem cells_loop_spec (labels : Slice tabline.Label) (current first stop cap : Usize)
    (short : Bool) (total k : Usize) :
    tabline.cells_loop labels current first stop cap short total k ⦃ r =>
      r.val = min (total.val + rowFrom labels.val current.val cap.val short k.val stop.val)
        Usize.max ⦄ := by
  unfold tabline.cells_loop
  apply loop.spec_decr_nat
    (fun s : Usize × Usize => labels.val.length - s.2.val)
    (fun s => min (s.1.val + rowFrom labels.val current.val cap.val short s.2.val stop.val)
        Usize.max =
      min (total.val + rowFrom labels.val current.val cap.val short k.val stop.val) Usize.max)
  · intro ⟨ acc, j ⟩ hinv
    simp only at hinv
    unfold tabline.cells_loop.body
    try dsimp only
    split
    next hlt =>
      split
      next hlt' =>
        have hj : j.val < labels.val.length := by scalar_tac
        rw [rowFrom, dite_eq_left_of_eq_true (eq_true (show j.val < stop.val ∧ j.val < labels.val.length from
          ⟨ by scalar_tac, hj ⟩))] at hinv
        step as ⟨ l, hl ⟩
        apply WP.spec_bind (named_spec _ j current)
        intro b ⟨ hb, _ ⟩
        apply WP.spec_bind (label_cells_spec l cap b)
        intro c hc
        simp only [lift, bind_ok]
        step as ⟨ j1, hj1 ⟩
        refine ⟨ ?_, by scalar_tac ⟩
        rw [← hinv, hj1, saturating_add_val, hc, hb, hl]
        simp only [UScalar.val]
        omega
      next hge =>
        simp only [WP.spec_ok]
        have hz : rowFrom labels.val current.val cap.val short j.val stop.val = 0 := by
          rw [rowFrom, dite_eq_right_iff.mpr (fun h => absurd h (by scalar_tac))]
        have : acc.val ≤ Usize.max := by scalar_tac
        omega
    next hge =>
      simp only [WP.spec_ok]
      have hz : rowFrom labels.val current.val cap.val short j.val stop.val = 0 := by
        rw [rowFrom, dite_eq_right_iff.mpr (fun h => absurd h (by scalar_tac))]
      have : acc.val ≤ Usize.max := by scalar_tac
      omega
  · rfl

theorem fullFrom_succ_le (ls : List tabline.Label) (k : Nat) :
    fullFrom ls (k + 1) ≤ fullFrom ls k := by
  conv => rhs; rw [fullFrom]
  split
  · omega
  · rw [fullFrom]
    simp only [show ¬ (k + 1 < ls.length) by omega, ↓reduceDIte, Nat.le_refl]

theorem fullFrom_le_zero (ls : List tabline.Label) : ∀ k, fullFrom ls k ≤ fullFrom ls 0
  | 0 => Nat.le_refl _
  | k + 1 => Nat.le_trans (fullFrom_succ_le ls k) (fullFrom_le_zero ls k)

/-- A row of labels that all together fit a `usize` fits one too. -/
theorem rowSpec_le (ls : List tabline.Label) (hfits : Fits ls) (current first stop cap : Nat)
    (short : Bool) : rowSpec ls current first stop cap short ≤ Usize.max := by
  have h1 := rowFrom_le ls current cap short first stop
  have h2 := fullFrom_le_zero ls first
  unfold rowSpec
  unfold Fits at hfits
  split <;> (try split) <;> omega

@[step]
theorem cells_spec (labels : Slice tabline.Label) (current : Usize) (f : tabline.Fit) :
    tabline.cells labels current f ⦃ r =>
      r.val = min (rowSpec labels.val current.val f.first.val f.«end».val f.cap.val f.short)
        Usize.max ⦄ := by
  unfold tabline.cells
  apply WP.spec_bind (cells_loop_spec labels current f.first f.«end» f.cap f.short 0#usize f.first)
  intro t ht
  unfold rowSpec
  walk
  all_goals scalar_tac

/-! ## The whole-row candidates -/

/-- Candidate `t` drops the other names from the twentieth on. -/
def candShort (t : Nat) : Bool := decide (20 ≤ t)

/-- Candidate `t`'s cap: names whole, then 24 down to 6, twice. -/
def candCap (t : Nat) : Nat :=
  if (if 20 ≤ t then t - 20 else t) = 0 then Usize.max else 25 - (if 20 ≤ t then t - 20 else t)

theorem candidate_spec (len t : Usize) (ht : t.val < 40) :
    tabline.candidate len t ⦃ r =>
      r.first.val = 0 ∧ r.«end» = len ∧ r.cap.val = candCap t.val ∧ r.short = candShort t.val ⦄ := by
  unfold tabline.candidate
  simp only [tabline.CAPS, tabline.LONGEST]
  walk
  all_goals (try simp only [candCap, candShort])
  all_goals (try split_ifs)
  all_goals simp_all

/-- The first loop stops at the first whole-row candidate that fits. -/
theorem fit_loop0_spec (labels : Slice tabline.Label) (current columns t : Usize)
    (ht : t.val ≤ 40) :
    tabline.fit_loop0 labels current columns t ⦃ r =>
      r.val ≤ 40 ∧ (r.val < 40 →
        min (rowSpec labels.val current.val 0 labels.val.length (candCap r.val) (candShort r.val))
          Usize.max ≤ columns.val) ⦄ := by
  unfold tabline.fit_loop0
  apply loop.spec_decr_nat (fun s : Usize => 40 - s.val) (fun s => s.val ≤ 40)
  · intro k hk
    unfold tabline.fit_loop0.body
    simp only [tabline.CAPS]
    step as ⟨ n, hn ⟩
    split
    next hlt =>
      apply WP.spec_bind (candidate_spec _ k (by scalar_tac))
      intro f ⟨ hf, he, hc, hs ⟩
      apply WP.spec_bind (cells_spec labels current f)
      intro c hcv
      split
      next hgt =>
        step as ⟨ k1, hk1 ⟩
        scalar_tac
      next hle =>
        simp only [WP.spec_ok]
        refine ⟨ by scalar_tac, fun _ => ?_ ⟩
        rw [hf, he, hc, hs, Slice.len_val] at hcv
        scalar_tac
    next hge =>
      simp only [WP.spec_ok]
      exact ⟨ by scalar_tac, fun h => absurd h (by scalar_tac) ⟩
  · exact ht

/-! ## The run around the current label -/

@[step]
theorem run_spec (first stop : Usize) :
    tabline.run first stop ⦃ r => r = { first, «end» := stop, cap := 6#usize, short := true } ⦄ := by
  unfold tabline.run
  simp [tabline.SHORTEST]

/-- What the growing loop keeps: for a current tab page that exists, it is
shown, the run is a range of the tab pages, and the run fits the row or is
the current label alone. -/
def Inv (ls : List tabline.Label) (current columns first stop : Nat) : Prop :=
  current < ls.length → first ≤ current ∧ current < stop ∧ stop ≤ ls.length ∧
    (min (rowSpec ls current first stop 6 true) Usize.max ≤ columns ∨
      (first = current ∧ stop = current + 1))

theorem fit_loop1_spec (labels : Slice tabline.Label) (current columns first stop : Usize)
    (grew : Bool) (hinv : Inv labels.val current.val columns.val first.val stop.val) :
    tabline.fit_loop1 labels current columns first stop grew ⦃ r =>
      Inv labels.val current.val columns.val r.1.val r.2.val ⦄ := by
  unfold tabline.fit_loop1
  apply loop.spec_decr_nat
    (fun s : Usize × Usize × Bool =>
      2 * ((labels.val.length - s.2.1.val) + s.1.val) + (if s.2.2 then 1 else 0))
    (fun s => Inv labels.val current.val columns.val s.1.val s.2.1.val)
  · intro ⟨ f, e, g ⟩ hI
    simp only at hI
    unfold tabline.fit_loop1.body
    try dsimp only
    have hlen := Slice.length_ineq labels
    walk
    all_goals subst_vars
    all_goals (try simp only [] at *)
    all_goals first
      | (refine ⟨ fun hcur => ?_, by scalar_tac ⟩
         obtain ⟨ h1, h2, h3, h4 ⟩ := hI hcur
         refine ⟨ by scalar_tac, by scalar_tac, by scalar_tac, ?_ ⟩
         rcases h4 with h4 | h4 <;> first | (left; scalar_tac) | (right; scalar_tac))
      | exact hI
      | scalar_tac
  · exact hinv

/-! ## What fits -/

/-- `fit` never fails, and for a current tab page that exists and labels
that all together fit a `usize`: the current tab page is shown, the pages
shown are a range of the real ones, and the row is no wider than the screen
unless the current label is shown alone. -/
theorem fit_spec (labels : Slice tabline.Label) (current columns : Usize) :
    tabline.fit labels current columns ⦃ r =>
      current.val < labels.val.length → Fits labels.val →
        r.first.val ≤ current.val ∧ current.val < r.«end».val ∧
        r.«end».val ≤ labels.val.length ∧
        (rowSpec labels.val current.val r.first.val r.«end».val r.cap.val r.short ≤ columns.val ∨
          (r.first.val = current.val ∧ r.«end».val = current.val + 1)) ⦄ := by
  unfold tabline.fit
  apply WP.spec_bind (fit_loop0_spec labels current columns 0#usize (by simp))
  intro t ⟨ ht, hfit ⟩
  simp only [tabline.CAPS]
  step as ⟨ n, hn ⟩
  split
  · apply WP.spec_mono (candidate_spec _ t (by scalar_tac))
    intro f ⟨ hf, he, hc, hs ⟩ hcur hfits
    have hfit' := hfit (by scalar_tac)
    have hrow := rowSpec_le labels.val hfits current.val 0 labels.val.length (candCap t.val)
      (candShort t.val)
    rw [hf, he, hc, hs, Slice.len_val]
    simp only [Slice.length] at hfit' hrow ⊢
    refine ⟨ by omega, by omega, Nat.le_refl _, Or.inl (by omega) ⟩
  · simp only [lift, bind_ok]
    apply WP.spec_bind (fit_loop1_spec labels current columns current _ true ?_)
    · rintro ⟨ first, stop ⟩ hI
      simp only at hI
      apply WP.spec_mono (run_spec first stop)
      intro r hr hcur hfits
      subst hr
      have h6 : (6#usize : Usize).val = 6 := by simp
      simp only [h6]
      obtain ⟨ h1, h2, h3, h4 ⟩ := hI hcur
      have hrow := rowSpec_le labels.val hfits current.val first.val stop.val 6 true
      refine ⟨ h1, h2, h3, ?_ ⟩
      rcases h4 with h | h
      · left; omega
      · right; exact h
    · intro hcur
      have := saturating_add_val current 1#usize
      refine ⟨ Nat.le_refl _, by scalar_tac, by scalar_tac, Or.inr ⟨ rfl, by scalar_tac ⟩ ⟩

end Strop.Kernel.Tabline
