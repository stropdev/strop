/-!
# Window dividers and line-anchored cards

`underLine` follows `view::geometry::under_line`
(`crates/strop-engine/src/view/geometry/under_line.rs`), which places the
completion, hover and hunk cards. `place` follows `Layout::place`
(`crates/strop-engine/src/world/panes.rs`); its `tile` follows
`strop_kernel::layout::tile`, whose own laws are proved over the translation
in `proofs/Kernel/Layout.lean`.
-/

namespace Strop.Draw.Layout

structure Rect where
  x : Nat
  y : Nat
  width : Nat
  height : Nat

/-- No cell is in both. -/
def Disjoint (a b : Rect) : Prop :=
  a.width = 0 ∨ b.width = 0 ∨ a.height = 0 ∨ b.height = 0 ∨
    a.x + a.width ≤ b.x ∨ b.x + b.width ≤ a.x ∨
    a.y + a.height ≤ b.y ∨ b.y + b.height ≤ a.y

def Inside (a frame : Rect) : Prop :=
  frame.x ≤ a.x ∧ a.x + a.width ≤ frame.x + frame.width ∧
    frame.y ≤ a.y ∧ a.y + a.height ≤ frame.y + frame.height

/-! ## Cards against their line -/

def u16Max : Nat := 65535

/-- `u16::saturating_add`. -/
def add16 (a b : Nat) : Nat := min (a + b) u16Max

def underLine (line column columns rows : Nat) (pane : Rect) : Rect :=
  let bottom := add16 pane.y pane.height
  let right := add16 pane.x pane.width
  let x := max pane.x (min column right)
  let width := min columns (right - x)
  if ¬(pane.y ≤ line ∧ line < bottom) ∨ width = 0 then ⟨x, pane.y, 0, 0⟩
  else
    let above := line - pane.y
    let below := bottom - add16 line 1
    let wanted := min rows (pane.height / 2)
    if 4 ≤ below ∨ above = 0 then ⟨x, add16 line 1, width, min wanted below⟩
    else
      let height := min wanted above
      ⟨x, line - height, width, height⟩

/-- A card stays inside its pane, takes no more than it asked for or than half
the pane's height, and never covers its own line. The pane is a `u16` rect. -/
theorem under_line_placement (line column columns rows : Nat) (pane : Rect)
    (hx : pane.x ≤ u16Max) :
    let card := underLine line column columns rows pane
    Inside card pane ∧ card.width ≤ columns ∧ card.height ≤ rows ∧
      card.height ≤ pane.height / 2 ∧
      (card.height = 0 ∨ card.y + card.height ≤ line ∨ line < card.y) := by
  intro card
  have h1 : add16 pane.y pane.height ≤ pane.y + pane.height := Nat.min_le_left ..
  have h2 : add16 pane.x pane.width ≤ pane.x + pane.width := Nat.min_le_left ..
  have h3 : pane.x ≤ add16 pane.x pane.width := by unfold add16; omega
  have h4 : line < add16 pane.y pane.height → add16 line 1 = line + 1 := by unfold add16; omega
  revert card
  unfold underLine Inside
  generalize add16 pane.y pane.height = bottom at h1 h4 ⊢
  generalize add16 pane.x pane.width = right at h2 h3 ⊢
  generalize add16 line 1 = next at h4 ⊢
  intro card
  by_cases off : ¬(pane.y ≤ line ∧ line < bottom) ∨
      min columns (right - max pane.x (min column right)) = 0
  · have e : card = ⟨max pane.x (min column right), pane.y, 0, 0⟩ := ite_eq_left off
    rw [e]; dsimp only; omega
  · have on : pane.y ≤ line ∧ line < bottom :=
      Decidable.byContradiction fun n => off (.inl n)
    have next_is := h4 on.2
    by_cases under : 4 ≤ bottom - next ∨ line - pane.y = 0
    · have e : card = ⟨max pane.x (min column right), next,
          min columns (right - max pane.x (min column right)),
          min (min rows (pane.height / 2)) (bottom - next)⟩ :=
        (ite_eq_right off).trans (ite_eq_left under)
      rw [e]; dsimp only; omega
    · have e : card = ⟨max pane.x (min column right),
          line - min (min rows (pane.height / 2)) (line - pane.y),
          min columns (right - max pane.x (min column right)),
          min (min rows (pane.height / 2)) (line - pane.y)⟩ :=
        (ite_eq_right off).trans (ite_eq_right under)
      rw [e]; dsimp only; omega

/-! ## Panes and dividers -/

inductive Tree where
  | leaf
  | split (row : Bool) (children : List Tree)

mutual
/-- Windows across along an axis. -/
def tracks (row : Bool) : Tree → Nat
  | .leaf => 1
  | .split own children =>
    if own = row then tracksSum row children
    else if children.isEmpty then 1 else tracksMax row children

def tracksSum (row : Bool) : List Tree → Nat
  | [] => 0
  | c :: cs => tracks row c + tracksSum row cs

def tracksMax (row : Bool) : List Tree → Nat
  | [] => 0
  | c :: cs => max (tracks row c) (tracksMax row cs)
end

def minimum (tracks unit gap : Nat) : Nat :=
  if tracks = 0 then 0 else tracks * unit + (tracks - 1) * gap

/-- A side-by-side child needs a column and a divider; a stacked one a title
and a text row. -/
def unit (row : Bool) : Nat := if row then 1 else 2
def gap (row : Bool) : Nat := if row then 1 else 0

def childFrame (row : Bool) (frame : Rect) (start len : Nat) : Rect :=
  if row then ⟨frame.x + start, frame.y, len, frame.height⟩
  else ⟨frame.x, frame.y + start, frame.width, len⟩

def extent (row : Bool) (frame : Rect) : Nat := if row then frame.width else frame.height

/-- A window's text rect: its frame without the title row. -/
def text (frame : Rect) : Rect :=
  if 0 < frame.width ∧ 0 < frame.height then
    ⟨frame.x, frame.y + 1, frame.width, frame.height - 1⟩
  else frame

structure Placement where
  panes : List Rect
  dividers : List Rect

def Placement.add (a b : Placement) : Placement :=
  ⟨a.panes ++ b.panes, a.dividers ++ b.dividers⟩

/-- The length of the child in front of `rest`: the last takes what is left,
the others their minimum and their share of the spare cells. -/
def childLen (row : Bool) (cells weight room start count : Nat) (last : Bool) : Nat :=
  if last then cells - start
  else min (minimum count (unit row) (gap row)
    + (if weight = 0 then 0 else count * room / weight)) (cells - start)

def divider (row : Bool) (frame : Rect) (stop : Nat) (last : Bool) : List Rect :=
  if row = true ∧ last = false ∧ stop < frame.width then
    [⟨frame.x + stop, frame.y, 1, frame.height⟩]
  else []

mutual
def placeFrame : Tree → Rect → Placement
  | .leaf, frame => ⟨[text frame], []⟩
  | .split row children, frame =>
    let weight := tracksSum row children
    placeChildren row frame weight
      (extent row frame - minimum weight (unit row) (gap row)) 0 children

def placeChildren (row : Bool) (frame : Rect) (weight room start : Nat) : List Tree → Placement
  | [] => ⟨[], []⟩
  | c :: cs =>
    let count := tracks row c
    let len := childLen row (extent row frame) weight room start count cs.isEmpty
    let share := if weight = 0 then 0 else count * room / weight
    let child := placeFrame c (childFrame row frame start len)
    let own := divider row frame (start + len) cs.isEmpty
    (Placement.add ⟨child.panes, child.dividers ++ own⟩
      (placeChildren row frame (weight - count) (room - share)
        (min (start + len + gap row) (extent row frame)) cs))
end

/-- `Layout::place`: the last row of the area is the modeline. -/
def place (tree : Tree) (area : Rect) : Placement :=
  let canvas : Rect := ⟨area.x, area.y, area.width, area.height - 1⟩
  match tree with
  | .leaf => ⟨[canvas], []⟩
  | .split .. => placeFrame tree canvas

/-- Everything lies inside `frame`, and no divider shares a cell with a pane. -/
def Sound (frame : Rect) (p : Placement) : Prop :=
  (∀ a ∈ p.panes, Inside a frame) ∧ (∀ d ∈ p.dividers, Inside d frame) ∧
    (∀ d ∈ p.dividers, ∀ a ∈ p.panes, Disjoint d a) ∧ p.panes.Pairwise Disjoint

theorem text_inside (frame : Rect) : Inside (text frame) frame := by
  unfold text Inside; split <;> (try dsimp only) <;> omega

theorem inside_trans {a b c : Rect} (h : Inside a b) (k : Inside b c) : Inside a c := by
  unfold Inside at *; omega

/-- The part of `frame` from `start` on. -/
def rest (row : Bool) (frame : Rect) (start : Nat) : Rect :=
  childFrame row frame start (extent row frame - start)

theorem child_inside_rest (row frame start len) (h : len ≤ extent row frame - start) :
    Inside (childFrame row frame start len) (rest row frame start) := by
  cases row <;> simp only [rest, childFrame, Inside, extent, Bool.false_eq_true, ite_true,
    ite_false] at * <;> omega

theorem rest_mono (row frame start later) (h : start ≤ later) (k : later ≤ extent row frame) :
    Inside (rest row frame later) (rest row frame start) := by
  cases row <;> simp only [rest, childFrame, Inside, extent, Bool.false_eq_true, ite_true,
    ite_false] at * <;> omega

theorem childLen_le (row cells weight room start count last) :
    childLen row cells weight room start count last ≤ cells - start := by
  unfold childLen; split
  · omega
  · exact Nat.min_le_right ..

/-- Disjoint when one lies in a child's frame and the other past it. -/
theorem child_apart (row frame start len later) (a b : Rect)
    (ha : Inside a (childFrame row frame start len))
    (hb : Inside b (rest row frame later))
    (h : start + len + gap row ≤ later ∨ later = extent row frame) :
    Disjoint a b := by
  cases row <;> simp only [rest, childFrame, Inside, Disjoint, extent, gap, Bool.false_eq_true,
    ite_true, ite_false] at * <;> omega

theorem divider_apart (frame start len later) (a b d : Rect)
    (ha : Inside a (childFrame true frame start len))
    (hd : d ∈ divider true frame (start + len) false)
    (hb : Inside b (rest true frame later))
    (h : min (start + len + 1) frame.width ≤ later) :
    Disjoint d a ∧ Disjoint d b ∧ Inside d (rest true frame start) := by
  unfold divider at hd
  split at hd
  · rename_i c
    rw [List.mem_singleton] at hd
    subst hd
    simp only [rest, childFrame, Inside, Disjoint, extent, ite_true] at *
    omega
  · contradiction

mutual
theorem placeFrame_sound : ∀ (tree : Tree) (frame : Rect), Sound frame (placeFrame tree frame)
  | .leaf, frame => by
    refine ⟨?_, by simp [placeFrame], by simp [placeFrame], by simp [placeFrame]⟩
    intro a ha
    simp only [placeFrame, List.mem_singleton] at ha
    subst ha; exact text_inside frame
  | .split row children, frame => by
    have h := placeChildren_sound row frame (tracksSum row children)
      (extent row frame - minimum (tracksSum row children) (unit row) (gap row)) 0 (Nat.zero_le _)
      children
    have whole : rest row frame 0 = frame := by
      cases row <;> simp [rest, childFrame, extent]
    rw [whole] at h
    simp only [placeFrame]
    exact h

theorem placeChildren_sound (row : Bool) (frame : Rect) (weight room start : Nat)
    (within : start ≤ extent row frame) :
    ∀ children : List Tree,
      Sound (rest row frame start) (placeChildren row frame weight room start children)
  | [] => by simp [placeChildren, Sound]
  | c :: cs => by
    simp only [placeChildren, Placement.add]
    generalize hlen : childLen row (extent row frame) weight room start (tracks row c)
      cs.isEmpty = len
    have len_le : len ≤ extent row frame - start := hlen ▸ childLen_le ..
    generalize hlater : min (start + len + gap row) (extent row frame) = later
    have hc := placeFrame_sound c (childFrame row frame start len)
    have ht := placeChildren_sound row frame (weight - tracks row c)
      (room - (if weight = 0 then 0 else tracks row c * room / weight)) later (by omega) cs
    obtain ⟨cp, cd, ccross, cpairs⟩ := hc
    obtain ⟨tp, td, tcross, tpairs⟩ := ht
    have inner := child_inside_rest row frame start len len_le
    have apart : start + len + gap row ≤ later ∨ later = extent row frame := by omega
    have tail_inside : ∀ a, Inside a (rest row frame later) → Inside a (rest row frame start) := by
      intro a ha
      exact inside_trans ha (rest_mono row frame start later (by omega) (by omega))
    have own : ∀ d ∈ divider row frame (start + len) cs.isEmpty,
        Inside d (rest row frame start) ∧
          (∀ a, Inside a (childFrame row frame start len) → Disjoint d a) ∧
          (∀ b, Inside b (rest row frame later) → Disjoint d b) := by
      intro d hd
      have shape : row = true ∧ cs.isEmpty = false := by
        unfold divider at hd
        split at hd
        · rename_i c; exact ⟨c.1, c.2.1⟩
        · contradiction
      obtain ⟨r, l⟩ := shape
      subst r
      rw [l] at hd
      have le : min (start + len + 1) frame.width ≤ later := by
        simp only [gap, extent, ite_true] at hlater; omega
      have nothing : Inside (childFrame true frame start len) (childFrame true frame start len) := by
        simp [Inside]
      have self : Inside (rest true frame later) (rest true frame later) := by
        simp [Inside]
      refine ⟨(divider_apart frame start len later _ _ d nothing hd self le).2.2, ?_, ?_⟩
      · intro a ha
        exact (divider_apart frame start len later a _ d ha hd self le).1
      · intro b hb
        exact (divider_apart frame start len later _ b d nothing hd hb le).2.1
    refine ⟨?_, ?_, ?_, ?_⟩
    · intro a ha
      cases List.mem_append.mp ha with
      | inl h => exact inside_trans (cp a h) inner
      | inr h => exact tail_inside a (tp a h)
    · intro d hd
      cases List.mem_append.mp hd with
      | inl h =>
        cases List.mem_append.mp h with
        | inl h => exact inside_trans (cd d h) inner
        | inr h => exact (own d h).1
      | inr h => exact tail_inside d (td d h)
    · intro d hd a ha
      cases List.mem_append.mp hd with
      | inl h =>
        cases List.mem_append.mp h with
        | inl h =>
          cases List.mem_append.mp ha with
          | inl k => exact ccross d h a k
          | inr k => exact child_apart row frame start len later d a (cd d h) (tp a k) apart
        | inr h =>
          cases List.mem_append.mp ha with
          | inl k => exact (own d h).2.1 a (cp a k)
          | inr k => exact (own d h).2.2 a (tp a k)
      | inr h =>
        cases List.mem_append.mp ha with
        | inl k =>
          have := child_apart row frame start len later a d (cp a k) (td d h) apart
          unfold Disjoint at *; omega
        | inr k => exact tcross d h a k
    · rw [List.pairwise_append]
      exact ⟨cpairs, tpairs, fun a ha b hb =>
        child_apart row frame start len later a b (cp a ha) (tp b hb) apart⟩
end

/-- At every size, for every window tree: panes and dividers stay above the
modeline, inside the area; no two panes overlap; no divider covers a pane. -/
theorem place_dividers_and_panes (tree : Tree) (area : Rect) :
    Sound ⟨area.x, area.y, area.width, area.height - 1⟩ (place tree area) := by
  unfold place
  simp only
  split
  · refine ⟨?_, by simp, by simp, by simp⟩
    intro a ha
    rw [List.mem_singleton] at ha
    subst ha; simp [Inside]
  · exact placeFrame_sound _ _

end Strop.Draw.Layout
