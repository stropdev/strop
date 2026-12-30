/-!
# The key row's fit (`crates/strop-engine/src/view/keyrow.rs`)

Widths stand for strings: a piece carries the cells of its text, and a hint
piece the index of its hint and whether the short form is shown. `fit` and
`fitNotice` follow `fit`, `fit_notice`, `fit_line`, `Fitting::append` and
`Fitting::shed`; `proofs/Draw/Vectors.lean` locks them to the shipped code.
-/

namespace Strop.Draw.Keyrow

structure Hint where
  key : Nat
  label : Nat
  short : Option (Nat × Nat)
  rank : Nat

structure Row where
  hints : List Hint
  context : Option (Nat × Nat)
  pending : Option Nat
  right : Option Nat
  position : Option Nat
  recording : Bool

inductive Piece where
  | chip (cells : Nat)
  | gap (cells : Nat)
  | name (cells : Nat)
  | detail (cells : Nat)
  | keys (hint : Nat) (short : Bool) (cells : Nat)
  | label (hint : Nat) (short : Bool) (cells : Nat)
  | pending (cells : Nat)
  | right (cells : Nat)
  | position (cells : Nat)
  | recording

def Piece.cells : Piece → Nat
  | .chip n | .gap n | .name n | .detail n | .pending n | .right n | .position n => n
  | .keys _ _ n | .label _ _ n => n
  | .recording => 3

def cells : List Piece → Nat
  | [] => 0
  | p :: ps => p.cells + cells ps

theorem cells_append (a b : List Piece) : cells (a ++ b) = cells a + cells b := by
  induction a with
  | nil => simp [cells]
  | cons p ps ih => simp only [List.cons_append, cells, ih]; omega

/-- The key and label cells a hint shows, and whether they are the short ones. -/
def Hint.form (h : Hint) (short : Bool) : Bool × Nat × Nat :=
  match short, h.short with
  | true, some (k, l) => (true, k, l)
  | _, _ => (false, h.key, h.label)

/-- One whole chord after its leading gap. -/
def chord (short : Bool) (lead : Nat) (x : Nat × Hint) : List Piece :=
  [.gap lead,
   .keys x.1 (x.2.form short).1 (x.2.form short).2.1,
   .gap 1,
   .label x.1 (x.2.form short).1 (x.2.form short).2.2]

def chords (short : Bool) : Nat → List (Nat × Hint) → List Piece
  | _, [] => []
  | lead, x :: xs => chord short lead x ++ chords short 3 xs

structure State where
  short : Bool
  rank : Nat
  context : Option (Nat × Nat)
  pending : Option Nat
  right : Option Nat
  position : Option Nat
  recording : Bool

def number : Nat → List Hint → List (Nat × Hint)
  | _, [] => []
  | i, h :: hs => (i, h) :: number (i + 1) hs

def shown (hints : List Hint) (rank : Nat) : List (Nat × Hint) :=
  (number 0 hints).filter fun x => decide (x.2.rank ≤ rank)

def highest : List (Nat × Hint) → Nat
  | [] => 0
  | x :: xs => max x.2.rank (highest xs)

def contextPieces : Option (Nat × Nat) → List Piece
  | none => []
  | some (n, d) => [.gap 1, .name n] ++ (if d = 0 then [] else [.gap 1, .detail d])

def opt (make : Nat → Piece) : Option Nat → List Piece
  | none => []
  | some n => [.gap 2, make n]

/-- The right-hand tail. -/
def tail (s : State) : List Piece :=
  opt .pending s.pending
    ++ (if s.recording then [.gap 2, .recording] else [])
    ++ opt .right s.right
    ++ opt .position s.position

def body (hints : List Hint) (s : State) : List Piece :=
  contextPieces s.context ++ chords s.short 2 (shown hints s.rank)

/-- The blank that closes a tail on the bottom row (not on a notice). -/
def closing (chip : List Piece) (t : List Piece) : List Piece :=
  if chip.isEmpty || t.isEmpty then [] else [.gap 1]

def layout (chip : List Piece) (hints : List Hint) (s : State) : List Piece :=
  chip ++ body hints s ++ tail s ++ closing chip (tail s)

/-- Give up the next least important thing. -/
def shed (s : State) (highest : Nat) : Option State :=
  if s.short = false ∧ 0 < highest then some { s with short := true }
  else if 0 < highest then some { s with rank := highest - 1 }
  else if s.context.isSome then some { s with context := none }
  else if s.short = false then some { s with short := true }
  else if s.right.isSome then some { s with right := none }
  else if s.position.isSome then some { s with position := none }
  else if s.recording then some { s with recording := false }
  else if s.pending.isSome then some { s with pending := none }
  else none

def State.measure (s : State) : Nat :=
  s.rank + (if s.short then 0 else 1) + (if s.context.isSome then 1 else 0)
    + (if s.right.isSome then 1 else 0) + (if s.position.isSome then 1 else 0)
    + (if s.recording then 1 else 0) + (if s.pending.isSome then 1 else 0)

theorem highest_le (l : List (Nat × Hint)) (rank : Nat) (h : ∀ x ∈ l, x.2.rank ≤ rank) :
    highest l ≤ rank := by
  induction l with
  | nil => simp [highest]
  | cons x xs ih =>
    have hx := h x (List.mem_cons_self ..)
    have := ih fun y hy => h y (List.mem_cons_of_mem _ hy)
    simp only [highest]; omega

theorem highest_shown_le (hints : List Hint) (rank : Nat) : highest (shown hints rank) ≤ rank :=
  highest_le _ _ fun x hx => by simpa using (List.mem_filter.mp hx).2

theorem shed_measure (s t : State) (high : Nat) (hle : high ≤ s.rank)
    (h : shed s high = some t) : t.measure < s.measure := by
  unfold shed at h
  repeat' split at h
  all_goals first
    | contradiction
    | (injection h with h; subst h; simp_all [State.measure] <;> omega)

/-- Drop whole groups of four pieces until the row fits. -/
def truncate (columns : Nat) (p : List Piece) : List Piece :=
  if columns < cells p ∧ 0 < p.length then truncate columns (p.take (p.length - 4)) else p
termination_by p.length
decreasing_by simp only [List.length_take]; omega

/-- The flexible gap goes before the tail on the bottom row, in front on a notice. -/
def place (chip : List Piece) (hints : List Hint) (s : State) (columns : Nat) : List Piece :=
  let p := layout chip hints s
  let gap := Piece.gap (columns - cells p)
  if chip.isEmpty then gap :: p
  else chip ++ body hints s ++ [gap] ++ tail s ++ closing chip (tail s)

def stranded (chip : List Piece) (p : List Piece) (columns : Nat) : List Piece :=
  let t := truncate columns p
  if chip.isEmpty then .gap (columns - cells t) :: t else t

def fitLine (chip : List Piece) (hints : List Hint) (columns : Nat) (s : State) : List Piece :=
  if cells (layout chip hints s) ≤ columns then place chip hints s columns
  else
    match _h : shed s (highest (shown hints s.rank)) with
    | some t => fitLine chip hints columns t
    | none => stranded chip (layout chip hints s) columns
termination_by s.measure
decreasing_by exact shed_measure _ _ _ (highest_shown_le _ _) _h

/-- The highest rank a `u8` holds: the first pass shows every hint. -/
def allRanks : Nat := 255

def start (row : Row) : State :=
  ⟨false, allRanks, row.context, row.pending, row.right, row.position, row.recording⟩

def chipCells : Nat := 10

def fit (row : Row) (columns : Nat) : List Piece :=
  fitLine [.chip (min columns chipCells)] row.hints columns (start row)

def fitNotice (hints : List Hint) (right : Option Nat) (cells : Nat) : List Piece :=
  if hints.isEmpty && right.isNone then []
  else fitLine [] hints (cells - 1) ⟨false, allRanks, none, none, right, none, false⟩

/-! ## The row never runs past its columns -/

theorem truncate_fits (columns : Nat) (p : List Piece) : cells (truncate columns p) ≤ columns := by
  induction p using truncate.induct columns with
  | case1 p h ih => unfold truncate; rw [ite_eq_left h]; exact ih
  | case2 p h =>
    unfold truncate; rw [ite_eq_right h]
    by_cases hc : columns < cells p
    · have : p.length = 0 := by omega
      rw [List.length_eq_zero_iff.mp this]; simp [cells]
    · omega

theorem place_fits (chip hints s columns) (h : cells (layout chip hints s) ≤ columns) :
    cells (place chip hints s columns) ≤ columns := by
  unfold place
  simp only
  split
  · simp only [cells, Piece.cells]; omega
  · generalize hg : columns - cells (layout chip hints s) = g
    simp only [layout, cells_append, cells, Piece.cells] at h hg ⊢
    omega

theorem stranded_fits (chip p columns) : cells (stranded chip p columns) ≤ columns := by
  unfold stranded
  simp only
  have := truncate_fits columns p
  split
  · simp only [cells, Piece.cells]; omega
  · exact this

theorem fitLine_fits (chip hints columns s) : cells (fitLine chip hints columns s) ≤ columns := by
  induction s using fitLine.induct chip hints columns with
  | case1 s h => unfold fitLine; rw [ite_eq_left h]; exact place_fits _ _ _ _ h
  | case2 s h t ht ih =>
    unfold fitLine; rw [ite_eq_right h]; split
    · rename_i u hu; rw [ht] at hu; injection hu with hu; subst hu; exact ih
    · rename_i hu; rw [ht] at hu; contradiction
  | case3 s h ht =>
    unfold fitLine; rw [ite_eq_right h]; split
    · rename_i u hu; rw [ht] at hu; contradiction
    · exact stranded_fits _ _ _

/-- The bottom row fits the terminal at every width, whatever it holds. -/
theorem fit_within_columns (row : Row) (columns : Nat) : cells (fit row columns) ≤ columns :=
  fitLine_fits ..

/-- A notice's hints leave one blank cell at the edge. -/
theorem notice_within_cells (hints right n) : cells (fitNotice hints right n) ≤ n - 1 := by
  unfold fitNotice
  split
  · simp [cells]
  · exact fitLine_fits ..

/-! ## Only whole chords -/

def Piece.plain : Piece → Prop
  | .keys .. | .label .. => False
  | _ => True

/-- A row made of pieces that are no part of a hint, and of whole chords: a
hint's key, one blank and its label, both in the same form. -/
inductive Whole (hints : List (Nat × Hint)) : List Piece → Prop where
  | nil : Whole hints []
  | plain {p rest} : p.plain → Whole hints rest → Whole hints (p :: rest)
  | chord {x rest} (short : Bool) : x ∈ hints → Whole hints rest →
      Whole hints (.keys x.1 (x.2.form short).1 (x.2.form short).2.1 :: .gap 1 ::
        .label x.1 (x.2.form short).1 (x.2.form short).2.2 :: rest)

theorem Whole.append {hints a b} (ha : Whole hints a) (hb : Whole hints b) : Whole hints (a ++ b) := by
  induction ha with
  | nil => exact hb
  | plain h _ ih => exact .plain h ih
  | chord s h _ ih => exact .chord s h ih

theorem whole_chords (hints l short lead) (h : ∀ x ∈ l, x ∈ hints) :
    Whole hints (chords short lead l) := by
  induction l generalizing lead with
  | nil => exact .nil
  | cons x xs ih =>
    have rest := ih 3 fun y hy => h y (List.mem_cons_of_mem _ hy)
    exact .plain (by trivial) (.chord short (h x (List.mem_cons_self ..)) rest)

theorem whole_context (hints c) : Whole hints (contextPieces c) := by
  cases c with
  | none => exact .nil
  | some c =>
    obtain ⟨n, d⟩ := c
    refine .plain (by trivial) (.plain (by trivial) ?_)
    split
    · exact .nil
    · exact .plain (by trivial) (.plain (by trivial) .nil)

theorem whole_opt (hints) (make : Nat → Piece) (hm : ∀ n, (make n).plain) (o) :
    Whole hints (opt make o) := by
  cases o with
  | none => exact .nil
  | some n => exact .plain (by trivial) (.plain (hm n) .nil)

theorem whole_tail (hints s) : Whole hints (tail s) := by
  refine ((Whole.append (whole_opt _ _ (fun _ => by trivial) _) ?_).append
    (whole_opt _ _ (fun _ => by trivial) _)).append (whole_opt _ _ (fun _ => by trivial) _)
  split
  · exact .plain (by trivial) (.plain (by trivial) .nil)
  · exact .nil

theorem whole_closing (hints chip t) : Whole hints (closing chip t) := by
  unfold closing; split
  · exact .nil
  · exact .plain (by trivial) .nil

theorem whole_body (hints s) : Whole (number 0 hints) (body hints s) :=
  (whole_context _ _).append (whole_chords _ _ _ _ fun _ hx => (List.mem_filter.mp hx).1)

/-- A state with nothing left to shed shows only mandatory chords. -/
theorem final_layout (chip hints s) (h : shed s (highest (shown hints s.rank)) = none) :
    s.short = true ∧ highest (shown hints s.rank) = 0 ∧
      layout chip hints s = chip ++ chords true 2 (shown hints s.rank) := by
  have high : highest (shown hints s.rank) = 0 := by
    unfold shed at h
    repeat' split at h
    all_goals try contradiction
    all_goals omega
  obtain ⟨short, rank, context, pending, right, position, recording⟩ := s
  unfold shed at h
  rw [high] at h
  simp only [Nat.lt_irrefl, and_false, ite_false] at h
  cases context <;> cases short <;> cases right <;> cases position <;> cases recording <;>
    cases pending <;> first
      | (simp at h; done)
      | exact ⟨rfl, high, by simp [layout, body, tail, closing, contextPieces, opt]⟩

theorem take_chords (short) (l : List (Nat × Hint)) (lead k : Nat) :
    (chords short lead l).take (4 * k) = chords short lead (l.take k) := by
  induction l generalizing lead k with
  | nil => simp [chords]
  | cons x xs ih =>
    cases k with
    | zero => simp [chords]
    | succ k =>
      have : 4 * (k + 1) = 4 * k + 1 + 1 + 1 + 1 := by omega
      simp only [chords, chord, this, List.cons_append, List.nil_append, List.take_succ_cons, ih]

theorem length_chords (short lead) (l : List (Nat × Hint)) :
    (chords short lead l).length = 4 * l.length := by
  induction l generalizing lead with
  | nil => rfl
  | cons x xs ih => simp only [chords, chord, List.length_append, ih, List.length_cons,
      List.length_nil]; omega

/-- Truncation removes whole chords from the end and never the chip. -/
theorem truncate_chords (columns) (chip : List Piece) (hchip : cells chip ≤ columns)
    (short lead) (l : List (Nat × Hint)) :
    ∃ k, truncate columns (chip ++ chords short lead l) = chip ++ chords short lead (l.take k) := by
  generalize hn : l.length = n
  induction n using Nat.strongRecOn generalizing l with
  | ind n ih =>
    by_cases h : columns < cells (chip ++ chords short lead l)
        ∧ 0 < (chip ++ chords short lead l).length
    · have hl : 0 < l.length := by
        cases l with
        | nil => simp only [chords, List.append_nil] at h; omega
        | cons => simp
      have step : (chip ++ chords short lead l).take ((chip ++ chords short lead l).length - 4)
          = chip ++ chords short lead (l.take (l.length - 1)) := by
        rw [List.length_append, length_chords,
          show chip.length + 4 * l.length - 4 = chip.length + 4 * (l.length - 1) by omega,
          List.take_length_add_append, take_chords]
      obtain ⟨k, hk⟩ := ih (l.take (l.length - 1)).length (by simp; omega) _ rfl
      refine ⟨min k (l.length - 1), ?_⟩
      rw [truncate, ite_eq_left h, step, hk, List.take_take]
    · refine ⟨l.length, ?_⟩
      rw [truncate, ite_eq_right h, List.take_length]

theorem whole_fitLine (chip hints columns s) (hchip : Whole (number 0 hints) chip)
    (hfit : cells chip ≤ columns) :
    Whole (number 0 hints) (fitLine chip hints columns s) := by
  induction s using fitLine.induct chip hints columns with
  | case1 s h =>
    unfold fitLine; rw [ite_eq_left h]; unfold place; simp only
    split
    · exact .plain (by trivial) (((hchip.append (whole_body ..)).append (whole_tail ..)).append
        (whole_closing ..))
    · exact ((((hchip.append (whole_body ..)).append (.plain (by trivial) .nil)).append
        (whole_tail ..)).append (whole_closing ..))
  | case2 s h t ht ih =>
    unfold fitLine; rw [ite_eq_right h]; split
    · rename_i u hu; rw [ht] at hu; injection hu with hu; subst hu; exact ih
    · rename_i hu; rw [ht] at hu; contradiction
  | case3 s h ht =>
    unfold fitLine; rw [ite_eq_right h]; split
    · rename_i u hu; rw [ht] at hu; contradiction
    · obtain ⟨_, _, hl⟩ := final_layout chip hints s ht
      obtain ⟨k, hk⟩ := truncate_chords columns chip hfit true 2 (shown hints s.rank)
      have : Whole (number 0 hints) (truncate columns (layout chip hints s)) := by
        rw [hl, hk]
        exact hchip.append (whole_chords _ _ _ _ fun _ hx =>
          (List.mem_filter.mp (List.mem_of_mem_take hx)).1)
      unfold stranded; simp only; split
      · exact .plain (by trivial) this
      · exact this

/-- No row ever shows half a chord: every key is followed by its own label. -/
theorem fit_whole_chords (row : Row) (columns : Nat) :
    Whole (number 0 row.hints) (fit row columns) :=
  whole_fitLine _ _ _ _ (.plain (by trivial) .nil) (by
    simp only [cells, Piece.cells]; omega)

theorem notice_whole_chords (hints right n) : Whole (number 0 hints) (fitNotice hints right n) := by
  unfold fitNotice
  split
  · exact .nil
  · exact whole_fitLine _ _ _ _ .nil (by simp [cells])

/-! ## Rank zero -/

/-- The chip and every rank-zero chord in its short form. -/
def mandatory (row : Row) (columns : Nat) : List Piece :=
  .chip (min columns chipCells) :: chords true 2 (shown row.hints 0)

/-- Every rank-zero hint has its key on the row. -/
def ShowsRankZero (hints : List Hint) (p : List Piece) : Prop :=
  ∀ x ∈ number 0 hints, x.2.rank = 0 → ∃ short n, Piece.keys x.1 short n ∈ p

theorem chords_show (short lead) (l : List (Nat × Hint)) (x) (hx : x ∈ l) :
    ∃ s n, Piece.keys x.1 s n ∈ chords short lead l := by
  induction l generalizing lead with
  | nil => contradiction
  | cons y ys ih =>
    cases List.mem_cons.mp hx with
    | inl h =>
      subst h
      exact ⟨(x.2.form short).1, (x.2.form short).2.1, by simp [chords, chord]⟩
    | inr h =>
      obtain ⟨s, n, hn⟩ := ih 3 h
      exact ⟨s, n, List.mem_append_right _ hn⟩

theorem place_shows (chip hints s columns) :
    ShowsRankZero hints (place chip hints s columns) := by
  intro x hx h0
  have hs : x ∈ shown hints s.rank := List.mem_filter.mpr ⟨hx, by simp [h0]⟩
  obtain ⟨short, n, hn⟩ := chords_show s.short 2 _ x hs
  refine ⟨short, n, ?_⟩
  unfold place layout body
  simp only
  split <;> simp [hn]

theorem filter_zero (hints rank) (h : highest (shown hints rank) = 0) :
    shown hints rank = shown hints 0 := by
  have every : ∀ x ∈ shown hints rank, x.2.rank = 0 := by
    generalize shown hints rank = l at h
    induction l with
    | nil => intro x hx; contradiction
    | cons y ys ih =>
      intro x hx
      simp only [highest] at h
      cases List.mem_cons.mp hx with
      | inl e => subst e; omega
      | inr e => exact ih (by omega) x e
  unfold shown at every ⊢
  apply List.filter_congr
  intro x hx
  by_cases h0 : x.2.rank = 0
  · simp [h0]
  · by_cases hr : x.2.rank ≤ rank
    · exact absurd (every x (List.mem_filter.mpr ⟨hx, by simpa using hr⟩)) h0
    · simp [hr, h0]

/-- The row is either laid out whole, with every rank-zero hint, or it is the
mandatory chords alone, cut, because they do not fit. -/
theorem fit_cases (row : Row) (columns : Nat) :
    ShowsRankZero row.hints (fit row columns) ∨
      (columns < cells (mandatory row columns) ∧
        ∃ k, fit row columns =
          .chip (min columns chipCells) :: chords true 2 ((shown row.hints 0).take k)) := by
  unfold fit
  generalize start row = s
  induction s using fitLine.induct [.chip (min columns chipCells)] row.hints columns with
  | case1 s h => unfold fitLine; rw [ite_eq_left h]; exact .inl (place_shows _ _ _ _)
  | case2 s h t ht ih =>
    unfold fitLine; rw [ite_eq_right h]; split
    · rename_i u hu; rw [ht] at hu; injection hu with hu; subst hu; exact ih
    · rename_i hu; rw [ht] at hu; contradiction
  | case3 s h ht =>
    unfold fitLine; rw [ite_eq_right h]; split
    · rename_i u hu; rw [ht] at hu; contradiction
    · obtain ⟨_, high, hl⟩ := final_layout [.chip (min columns chipCells)] row.hints s ht
      rw [filter_zero _ _ high] at hl
      obtain ⟨k, hk⟩ := truncate_chords columns [.chip (min columns chipCells)]
        (by simp only [cells, Piece.cells]; omega) true 2 (shown row.hints 0)
      refine .inr ⟨?_, k, ?_⟩
      · rw [hl] at h; simp only [mandatory, List.singleton_append] at h ⊢; omega
      · simp only [stranded, List.isEmpty_cons, Bool.false_eq_true, ite_false]
        rw [hl, hk]; rfl

/-- Rank zero survives whenever the chip and the short rank-zero chords fit. -/
theorem fit_keeps_rank_zero (row : Row) (columns : Nat)
    (h : cells (mandatory row columns) ≤ columns) : ShowsRankZero row.hints (fit row columns) := by
  cases fit_cases row columns with
  | inl shows_ => exact shows_
  | inr cut => omega

/-- Nothing optional outlives a mandatory hint: once a rank-zero hint is
missing, the row holds the chip and rank-zero chords only, in order. -/
theorem fit_sheds_optional_first (row : Row) (columns : Nat)
    (h : ¬ShowsRankZero row.hints (fit row columns)) :
    ∃ k, fit row columns =
      .chip (min columns chipCells) :: chords true 2 ((shown row.hints 0).take k) := by
  cases fit_cases row columns with
  | inl shows_ => exact absurd shows_ h
  | inr cut => exact cut.2

end Strop.Draw.Keyrow
