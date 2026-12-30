import Draw.Keyrow
import Draw.Tabline
import Draw.Layout
import Draw.Palette

/-!
# What the models answer, for Rust to check

`main` prints one record a line: seeded random inputs and the models' answers.
The output is committed as `crates/strop-engine/tests/draw-vectors.txt`, the
proofs gate refuses a committed file that differs, and
`crates/strop-engine/tests/lean_draw.rs` replays every record through the
shipped functions.
-/

namespace Strop.Draw.Vectors

/-- A 64-bit linear congruential generator. -/
abbrev Gen := StateM Nat

/-- A number below `n`. -/
def below (n : Nat) : Gen Nat := do
  let next := ((← get) * 6364136223846793005 + 1442695040888963407) % 18446744073709551616
  set next
  pure ((next / 8589934592) % n)

def between (lo hi : Nat) : Gen Nat := do pure (lo + (← below (hi - lo + 1)))
def oneIn (n : Nat) : Gen Bool := do pure ((← below n) == 0)

def maybe {α} (n : Nat) (g : Gen α) : Gen (Option α) := do
  if ← oneIn n then pure none else pure (some (← g))

def listOf {α} (n : Nat) (g : Gen α) : Gen (List α) := (List.range n).mapM fun _ => g

def join (sep : String) (l : List String) : String := sep.intercalate l

def optional {α} (f : α → String) : Option α → String
  | none => "-"
  | some a => f a

/-! ## Key rows -/

open Keyrow in
def hint : Gen Hint := do
  let key ← between 1 10
  let label ← between 1 14
  let short ← maybe 2 (do pure ((← between 1 6), (← between 1 16)))
  let rank ← if ← oneIn 8 then pure 255 else below 5
  pure ⟨key, label, short, if ← oneIn 3 then 0 else rank⟩

def hintField (h : Keyrow.Hint) : String :=
  let short := match h.short with | none => "-" | some (k, l) => s!"{k}/{l}"
  s!"{h.key},{h.label},{short},{h.rank}"

def hintsField (l : List Keyrow.Hint) : String :=
  if l.isEmpty then "-" else join ";" (l.map hintField)

def keyRow : Gen Keyrow.Row := do
  let hints ← listOf (← below 8) hint
  let context ← maybe 2 (do pure ((← between 1 12), (← below 12)))
  let pending ← maybe 3 (between 1 6)
  let right ← maybe 2 (between 1 12)
  let position ← maybe 2 (between 1 9)
  let recording ← oneIn 4
  pure ⟨hints, context, pending, right, position, recording⟩

/-- Each text is one repeated letter, so a piece says what it is. -/
def letter (short : Bool) (hint : Nat) : String :=
  let letters := if short then "stuvwxyz" else "abcdefgh"
  String.singleton (letters.toList.getD hint '?')

def pieceField : Keyrow.Piece → String
  | .chip n => s!"C{n}"
  | .gap n => s!"_{n}"
  | .name n => s!"N{n}"
  | .detail n => s!"D{n}"
  | .keys i s n => s!"{letter s i}{n}"
  | .label i s n => s!"{letter s i}{n}"
  | .pending n => s!"G{n}"
  | .right n => s!"R{n}"
  | .position n => s!"P{n}"
  | .recording => "!"

def piecesField (p : List Keyrow.Piece) : String := join " " (p.map pieceField)

def keyRowRecord : Gen String := do
  let row ← keyRow
  let columns ← if ← oneIn 4 then below 200 else below 90
  let context := optional (fun c : Nat × Nat => s!"{c.1}/{c.2}") row.context
  pure s!"keyrow {columns} {hintsField row.hints} {context} {optional toString row.pending} {optional toString row.right} {optional toString row.position} {row.recording} = {piecesField (Keyrow.fit row columns)}"

def noticeRecord : Gen String := do
  let hints ← listOf (← below 5) hint
  let right ← maybe 2 (between 1 12)
  let cells ← below 70
  pure s!"notice {cells} {hintsField hints} {optional toString right} = {piecesField (Keyrow.fitNotice hints right cells)}"

/-! ## Tab lines -/

def tablineRecord : Gen String := do
  let count ← between 1 12
  let labels ← listOf count (do
    let base ← between 2 9
    let name ← below 40
    pure (Tabline.Label.mk base name))
  let current ← below count
  let columns ← if ← oneIn 3 then below 40 else below 300
  let f := Tabline.fit labels current columns
  let field := join ";" (labels.map fun l => s!"{l.base},{l.name}")
  pure s!"tabline {current} {columns} {field} = {f.first} {f.stop} {optional toString f.cap} {f.short}"

/-! ## Cards -/

def rectField (r : Layout.Rect) : String := s!"{r.x},{r.y},{r.width},{r.height}"

/-- Mostly screen sizes, sometimes the top of `u16`. -/
def edge (small : Nat) : Gen Nat := do
  if ← oneIn 10 then pure (65535 - (← below 4)) else below small

def cardRecord : Gen String := do
  let pane : Layout.Rect := ⟨← edge 20, ← edge 20, ← edge 100, ← edge 40⟩
  let line ← if ← oneIn 6 then edge 70 else do pure (min 65535 (pane.y + (← below (pane.height + 2))))
  let column ← edge 140
  let columns ← edge 90
  let rows ← edge 25
  pure s!"card {line} {column} {columns} {rows} {rectField pane} = {rectField (Layout.underLine line column columns rows pane)}"

/-! ## Window trees -/

/-- A tree no deeper than `depth`; a split's axis is not its parent's. -/
def tree : Nat → Bool → Gen Layout.Tree
  | 0, _ => pure .leaf
  | depth + 1, row => do
    if ← oneIn 3 then pure .leaf
    else
      let count ← between 2 4
      let children ← listOf count (tree depth (!row))
      pure (.split row children)

mutual
/-- `L` a window, `R(..)` side by side, `C(..)` stacked. -/
def treeField : Layout.Tree → String
  | .leaf => "L"
  | .split row children => (if row then "R(" else "C(") ++ treeFields children ++ ")"

def treeFields : List Layout.Tree → String
  | [] => ""
  | c :: cs => treeField c ++ treeFields cs
end

def rectsField (l : List Layout.Rect) : String :=
  if l.isEmpty then "-" else join ";" (l.map rectField)

def layoutRecord : Gen String := do
  let row ← oneIn 2
  let t ← tree 3 row
  let area : Layout.Rect := ⟨← below 5, ← below 3, ← below 120, ← below 40⟩
  let p := Layout.place t area
  pure s!"layout {treeField t} {rectField area} = {rectsField p.panes} {rectsField p.dividers}"

/-! ## Colours -/

def paletteRecord (p : Palette.Palette) : String :=
  let inks := [p.base, p.surface, p.raised, p.cursorline, p.selection, p.preview, p.flash, p.pair,
    p.diffAdd, p.diffDel, p.diffAddStrong, p.diffDelStrong, p.text, p.secondary, p.muted,
    p.accent, p.comment] ++ p.syntaxInks
  s!"palette {p.name} {join " " (inks.map toString)}"

def readableRecordOf (ink plane text : Nat) : String :=
  s!"readable {ink} {plane} {text} = {Contrast.readable ink plane text}"

def grey (v : Nat) : Nat := v * 65793

/-- Half are greys, whose ratios crowd the threshold. -/
def readableRecord : Gen String := do
  if ← oneIn 2 then
    let plane ← below 256
    let ink ← below 256
    pure (readableRecordOf (grey ink) (grey plane) 16777215)
  else
    pure (readableRecordOf (← below 16777216) (← below 16777216) (← below 16777216))

def records : Gen (List String) := do
  let mut out := Palette.palettes.map paletteRecord
  out := out ++ (← listOf 500 keyRowRecord)
  out := out ++ (← listOf 150 noticeRecord)
  out := out ++ (← listOf 300 tablineRecord)
  out := out ++ (← listOf 300 cardRecord)
  out := out ++ (← listOf 200 layoutRecord)
  out := out ++ (← listOf 300 readableRecord)
  pure out

def seed : Nat := 1200

end Strop.Draw.Vectors

open Strop.Draw.Vectors in
def main : IO Unit := do
  IO.println "# Generated by proofs/Draw/Vectors.lean; refresh with `sh proofs/refresh.sh`."
  for line in (records.run seed).1 do
    IO.println line
