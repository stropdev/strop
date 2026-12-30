import Draw.Contrast

/-!
# The four palettes' contrast obligations

The colours are those of `crates/strop-core/src/theme/`; the vectors replay
compares every one with the shipped `ThemeId::palette`. `syntaxInks` lists the
sixteen `Syntax` fields in declaration order.
-/

namespace Strop.Draw.Palette

open Strop.Draw.Contrast

structure Palette where
  name : String
  base : Nat
  surface : Nat
  raised : Nat
  cursorline : Nat
  selection : Nat
  preview : Nat
  flash : Nat
  pair : Nat
  diffAdd : Nat
  diffDel : Nat
  diffAddStrong : Nat
  diffDelStrong : Nat
  text : Nat
  secondary : Nat
  muted : Nat
  accent : Nat
  comment : Nat
  syntaxInks : List Nat

def copper : Palette where
  name := "copper"
  base := 0x201e1c
  surface := 0x2a2826
  raised := 0x35322f
  cursorline := 0x262422
  selection := 0x2f4149
  preview := 0x43332a
  flash := 0x685329
  pair := 0x2a3e3a
  diffAdd := 0x243530
  diffDel := 0x3f2a24
  diffAddStrong := 0x2f4f45
  diffDelStrong := 0x663527
  text := 0xefebe3
  secondary := 0xd0cabf
  muted := 0x968f85
  accent := 0xe8985f
  comment := 0x968f85
  syntaxInks := [0xa9c3cf, 0xefebe3, 0xb5decc, 0xb9cf9b, 0xb9cf9b, 0xb9cf9b, 0xd0cabf, 0xd0cabf,
    0xd0cabf, 0x968f85, 0xefebe3, 0xefebe3, 0xd0cabf, 0xefebe3, 0xa9c3cf, 0xb9cf9b]

def copperLight : Palette where
  name := "copper-light"
  base := 0xf7f4ed
  surface := 0xefebe1
  raised := 0xe2ddd1
  cursorline := 0xf1ede4
  selection := 0xe3c993
  preview := 0xf5e5d5
  flash := 0xe9be6c
  pair := 0xcfe0dc
  diffAdd := 0xe0ebdf
  diffDel := 0xf4dfda
  diffAddStrong := 0xbbd8c4
  diffDelStrong := 0xeebcb4
  text := 0x1d2320
  secondary := 0x424943
  muted := 0x4e5448
  accent := 0x8d3f16
  comment := 0x4e5448
  syntaxInks := [0x064f6e, 0x1d2320, 0x0d5c74, 0x3d5626, 0x3d5626, 0x3d5626, 0x424943, 0x424943,
    0x424943, 0x4e5448, 0x1d2320, 0x1d2320, 0x424943, 0x1d2320, 0x064f6e, 0x3d5626]

def alder : Palette where
  name := "alder"
  base := 0x1a2019
  surface := 0x232b21
  raised := 0x2f382c
  cursorline := 0x20271e
  selection := 0x34423b
  preview := 0x3d3320
  flash := 0x5f4a22
  pair := 0x2c3f37
  diffAdd := 0x213527
  diffDel := 0x3d2a24
  diffAddStrong := 0x2f5238
  diffDelStrong := 0x66382a
  text := 0xece9dc
  secondary := 0xc9cbba
  muted := 0xb2b6a3
  accent := 0xe29a52
  comment := 0xb2b6a3
  syntaxInks := [0xdcab9f, 0xece9dc, 0xbce4e5, 0xb4cf86, 0xb4cf86, 0xb4cf86, 0xc9cbba, 0xc9cbba,
    0xc9cbba, 0xb2b6a3, 0xece9dc, 0xece9dc, 0xc9cbba, 0xece9dc, 0xbce4e5, 0xb4cf86]

def carbide : Palette where
  name := "carbide"
  base := 0x0b0c0f
  surface := 0x14161b
  raised := 0x1d2027
  cursorline := 0x111318
  selection := 0x2f4a6e
  preview := 0x5a3d0c
  flash := 0x8a5e14
  pair := 0x3b4a63
  diffAdd := 0x143d1f
  diffDel := 0x4a1a22
  diffAddStrong := 0x1e5a2e
  diffDelStrong := 0x6a2630
  text := 0xf4f2ec
  secondary := 0xcfd3da
  muted := 0xa3a9b4
  accent := 0xffb74a
  comment := 0x9aa1ad
  syntaxInks := [0xdcb0ff, 0x8fc8ff, 0x8fe3cf, 0xc3e088, 0xffa98c, 0xf0c060, 0xf0c060, 0xd8dbe2,
    0xaeb4bf, 0x9aa1ad, 0xf4f2ec, 0xe3dfd3, 0x8fe3cf, 0xf0c060, 0x8fc8ff, 0xc3e088]

/-- In the order of `ThemeId::ALL`. -/
def palettes : List Palette := [copper, copperLight, alder, carbide]

/-- The planes raw muted and comment inks are held to 3:1 on. -/
def Palette.readingPlanes (p : Palette) : List Nat :=
  [p.base, p.surface, p.raised, p.cursorline, p.selection, p.preview, p.pair, p.diffAdd,
    p.diffDel, p.diffDelStrong]

/-- The two brightest tints, where raw muted and comment inks may fall below
3:1 and only `readable` keeps them legible. -/
def Palette.tints (p : Palette) : List Nat := [p.flash, p.diffAddStrong]

def Palette.planes (p : Palette) : List Nat := p.readingPlanes ++ p.tints

def everyOn (floor : Nat) (inks planes : List Nat) : Bool :=
  inks.all fun ink => planes.all fun plane => decide (Meets floor ink plane)

def Palette.textClears (p : Palette) : Bool := everyOn 450 [p.text] p.planes

def Palette.sourceClears (p : Palette) : Bool :=
  everyOn 450 (p.secondary :: p.syntaxInks) [p.base, p.surface]

def Palette.quietClears (p : Palette) : Bool := everyOn 300 [p.muted, p.comment] p.readingPlanes

def Palette.syntaxApart (p : Palette) : Bool :=
  p.syntaxInks.length == 16 && p.syntaxInks.all (· != p.accent)

set_option maxRecDepth 20000 in
/-- Primary text is at least 4.5:1 on all twelve planes of every palette. -/
theorem text_clears_every_plane : palettes.all Palette.textClears = true := by decide

set_option maxRecDepth 20000 in
/-- Secondary and every syntax ink are at least 4.5:1 on the base and the
surface of every palette. -/
theorem source_inks_clear_base_and_surface : palettes.all Palette.sourceClears = true := by decide

set_option maxRecDepth 20000 in
/-- Muted and comment inks are at least 3:1 on every plane but the two tints. -/
theorem quiet_inks_clear_reading_planes : palettes.all Palette.quietClears = true := by decide

set_option maxRecDepth 20000 in
/-- The exception is real: these palettes' raw muted ink is 2.29:1 and 2.40:1
on the flash plane, so the law above cannot include it. -/
theorem muted_below_three_on_flash :
    contrast copper.muted copper.flash = 229 ∧ contrast carbide.muted carbide.flash = 240 := by
  decide

/-- No syntax ink of any palette is its accent. -/
theorem syntax_is_never_the_accent : palettes.all Palette.syntaxApart = true := by decide

set_option maxRecDepth 20000 in
/-- So on every plane of every palette, whatever ink is painted through
`readable` is legible. -/
theorem painted_ink_clears_every_plane (p : Palette) (hp : p ∈ palettes) (ink plane : Nat)
    (hq : plane ∈ p.planes) :
    let painted := readable ink plane p.text
    9 * (flare + min (luminance painted) (luminance plane))
      ≤ 2 * (flare + max (luminance painted) (luminance plane)) := by
  have h := List.all_eq_true.mp text_clears_every_plane p hp
  simp only [Palette.textClears, everyOn, List.all_cons, List.all_nil, Bool.and_true,
    List.all_eq_true, decide_eq_true_eq] at h
  exact readable_clears _ _ _ (h plane hq)

end Strop.Draw.Palette
