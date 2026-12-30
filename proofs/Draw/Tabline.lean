/-!
# The tab line's fit (`crates/strop-engine/src/view/tabline_fit.rs`)

`fit` follows `fit_algo::fit`: forty whole-row candidates, then a run around
the current tab grown right and left in turn. `cap = none` is `usize::MAX`.
The Rust sums saturate; these do not, so the model covers rows whose cells
fit a `usize`.
-/

namespace Strop.Draw.Tabline

structure Label where
  base : Nat
  name : Nat

structure Fit where
  first : Nat
  stop : Nat
  cap : Option Nat
  short : Bool
deriving DecidableEq

def longest : Nat := 24
def shortest : Nat := 6
def caps : Nat := 20

def named (f : Fit) (index current : Nat) : Bool := !f.short || index == current

def labelCells (l : Label) (cap : Option Nat) (isNamed : Bool) : Nat :=
  if isNamed then
    l.base + 1 + (match cap with | none => l.name | some c => min l.name c)
  else l.base

/-- The labels from index `k` on that lie inside the window. -/
def sum (current : Nat) (f : Fit) : Nat → List Label → Nat
  | _, [] => 0
  | k, l :: ls =>
    (if f.first ≤ k ∧ k < f.stop then labelCells l f.cap (named f k current) else 0)
      + sum current f (k + 1) ls

def cells (labels : List Label) (current : Nat) (f : Fit) : Nat :=
  sum current f 0 labels + (if 0 < f.first then 1 else 0)
    + (if f.stop < labels.length then 1 else 0)

def candidate (len t : Nat) : Fit :=
  let short := decide (caps ≤ t)
  let r := if caps ≤ t then t - caps else t
  ⟨0, len, if r = 0 then none else some (longest + 1 - r), short⟩

def run (first stop : Nat) : Fit := ⟨first, stop, some shortest, true⟩

/-- Every tab with its whole name. -/
def wholeRow (len : Nat) : Fit := ⟨0, len, none, false⟩

/-- The first candidate from `t` on that fits, among the forty. -/
def whole (labels : List Label) (current columns : Nat) : Nat → Nat → Option Fit
  | _, 0 => none
  | t, n + 1 =>
    if cells labels current (candidate labels.length t) ≤ columns then
      some (candidate labels.length t)
    else whole labels current columns (t + 1) n

/-- The window one round of growing leaves: the right neighbour first, then
the left one, each only if the row still fits. -/
def step (labels : List Label) (current columns first stop : Nat) : Nat × Nat :=
  let stop' :=
    if stop < labels.length ∧ cells labels current (run first (stop + 1)) ≤ columns then stop + 1
    else stop
  let first' :=
    if 0 < first ∧ cells labels current (run (first - 1) stop') ≤ columns then first - 1
    else first
  (first', stop')

theorem step_measure (labels current columns first stop)
    (h : step labels current columns first stop ≠ (first, stop)) :
    (labels.length - (step labels current columns first stop).2)
        + (step labels current columns first stop).1 < (labels.length - stop) + first := by
  revert h
  unfold step
  simp only [ne_eq, Prod.mk.injEq]
  intro h
  repeat' split at h
  all_goals repeat' split
  all_goals omega

def grow (labels : List Label) (current columns first stop : Nat) : Fit :=
  if _h : step labels current columns first stop = (first, stop) then run first stop
  else
    grow labels current columns (step labels current columns first stop).1
      (step labels current columns first stop).2
termination_by (labels.length - stop) + first
decreasing_by exact step_measure _ _ _ _ _ _h

def fit (labels : List Label) (current columns : Nat) : Fit :=
  match whole labels current columns 0 (2 * caps) with
  | some f => f
  | none => grow labels current columns current (current + 1)

/-! ## Laws -/

/-- What every run keeps: the current tab inside a window of the tab list. -/
def Window (labels : List Label) (current first stop : Nat) : Prop :=
  first ≤ current ∧ current < stop ∧ stop ≤ labels.length

theorem step_window (labels current columns first stop) (h : Window labels current first stop) :
    Window labels current (step labels current columns first stop).1
      (step labels current columns first stop).2 := by
  unfold step Window at *
  simp only
  repeat' split
  all_goals omega

/-- The window fits, or it is the current label alone. -/
def Fits (labels : List Label) (current columns first stop : Nat) : Prop :=
  cells labels current (run first stop) ≤ columns ∨ (first = current ∧ stop = current + 1)

theorem step_fits (labels current columns first stop) (_w : Window labels current first stop)
    (h : Fits labels current columns first stop) :
    Fits labels current columns (step labels current columns first stop).1
      (step labels current columns first stop).2 := by
  unfold step
  simp only
  generalize hs : (if stop < labels.length ∧ cells labels current (run first (stop + 1)) ≤ columns
    then stop + 1 else stop) = stop'
  have right : Fits labels current columns first stop' := by
    subst hs; split
    · rename_i c; exact .inl c.2
    · exact h
  split
  · rename_i c; exact .inl c.2
  · exact right

theorem grow_spec (labels current columns first stop) (w : Window labels current first stop)
    (h : Fits labels current columns first stop) :
    ∃ a b, grow labels current columns first stop = run a b ∧ Window labels current a b ∧
      Fits labels current columns a b ∧ step labels current columns a b = (a, b) := by
  induction first, stop using grow.induct labels current columns with
  | case1 first stop fixed =>
    exact ⟨first, stop, by rw [grow, dite_eq_left fixed], w, h, fixed⟩
  | case2 first stop moved ih =>
    rw [grow, dite_eq_right moved]
    exact ih (step_window _ _ _ _ _ w) (step_fits _ _ _ _ _ w h)

theorem whole_some (labels current columns t n f) (h : whole labels current columns t n = some f) :
    f.first = 0 ∧ f.stop = labels.length ∧ cells labels current f ≤ columns := by
  induction n generalizing t with
  | zero => simp [whole] at h
  | succ n ih =>
    simp only [whole] at h
    split at h
    · rename_i c; injection h with h; subst h; exact ⟨rfl, rfl, c⟩
    · exact ih _ h

/-- The current tab is shown and named, in a window of the list: the tabs
hidden on the left, the tabs shown and the tabs hidden on the right add up to
all of them. -/
theorem fit_shows_current (labels current columns) (h : current < labels.length) :
    let f := fit labels current columns
    f.first ≤ current ∧ current < f.stop ∧ f.stop ≤ labels.length ∧
      named f current current = true ∧
      f.first + (f.stop - f.first) + (labels.length - f.stop) = labels.length := by
  intro f
  have w : f.first ≤ current ∧ current < f.stop ∧ f.stop ≤ labels.length := by
    simp only [f, fit]
    split
    · rename_i g hg
      obtain ⟨a, b, _⟩ := whole_some _ _ _ _ _ _ hg
      omega
    · obtain ⟨a, b, e, w, _⟩ := grow_spec labels current columns current (current + 1)
        ⟨Nat.le_refl _, by omega, h⟩ (.inr ⟨rfl, rfl⟩)
      rw [e]; exact w
  exact ⟨w.1, w.2.1, w.2.2, by simp [named], by omega⟩

/-- The row fits its columns unless the current label stands alone. -/
theorem fit_within_columns (labels current columns) (h : current < labels.length) :
    let f := fit labels current columns
    cells labels current f ≤ columns ∨
      (f.first = current ∧ f.stop = current + 1 ∧ f.short = true ∧ f.cap = some 6) := by
  intro f
  simp only [f, fit]
  split
  · rename_i g hg
    exact .inl (whole_some _ _ _ _ _ _ hg).2.2
  · obtain ⟨a, b, e, _, fits, _⟩ := grow_spec labels current columns current (current + 1)
      ⟨Nat.le_refl _, by omega, h⟩ (.inr ⟨rfl, rfl⟩)
    rw [e]
    rcases fits with fits | ⟨one, two⟩
    · exact .inl fits
    · exact .inr (by rw [one, two]; exact ⟨rfl, rfl, rfl, rfl⟩)

/-- Whole labels whenever they all fit. -/
theorem fit_whole_when_it_fits (labels current columns)
    (h : cells labels current (wholeRow labels.length) ≤ columns) :
    fit labels current columns = wholeRow labels.length := by
  have c : candidate labels.length 0 = wholeRow labels.length := by
    simp [candidate, wholeRow, caps]
  unfold fit
  rw [show 2 * caps = 39 + 1 from rfl]
  simp only [whole, c, ite_eq_left h]

/-- A run that leaves tabs out cannot take one more on either side. -/
theorem fit_run_is_maximal (labels current columns) (h : current < labels.length) :
    let f := fit labels current columns
    f.first ≠ 0 ∨ f.stop ≠ labels.length →
      (f.stop < labels.length → columns < cells labels current (run f.first (f.stop + 1))) ∧
      (0 < f.first → columns < cells labels current (run (f.first - 1) f.stop)) := by
  intro f
  simp only [f, fit]
  split
  · rename_i g hg
    obtain ⟨a, b, _⟩ := whole_some _ _ _ _ _ _ hg
    omega
  · obtain ⟨a, b, e, _, _, fixed⟩ := grow_spec labels current columns current (current + 1)
      ⟨Nat.le_refl _, by omega, h⟩ (.inr ⟨rfl, rfl⟩)
    rw [e]
    intro _
    simp only [run]
    unfold step at fixed
    simp only [Prod.mk.injEq] at fixed
    obtain ⟨left, right⟩ := fixed
    have keep : (if b < labels.length ∧ cells labels current (run a (b + 1)) ≤ columns
        then b + 1 else b) = b := right
    rw [keep] at left
    constructor
    · intro hb
      split at right
      · omega
      · rename_i c
        exact Nat.lt_of_not_le fun le => c ⟨hb, le⟩
    · intro ha
      split at left
      · omega
      · rename_i c
        exact Nat.lt_of_not_le fun le => c ⟨ha, le⟩

end Strop.Draw.Tabline
