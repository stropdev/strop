/-!
# WCAG contrast in integers

`linear` holds `⌊10^7 · f(c / 255)⌋` for the sRGB transfer function `f`; the
table is checked against the function's definition in integers alone
(`linear_table_exact`): for `c ≤ 10`, `f(x) = x / 12.92`; above,
`f(x) = ((x + 0.055) / 1.055) ^ 2.4`, and since `2.4 = 12 / 5`,
`t ≤ S · f(x)` is `t^5 · D^12 ≤ S^5 · N^12` with `N / D = (x + 0.055) / 1.055`.

`contrast` is a certified lower bound on 100 times the WCAG 2.1 ratio: the
lighter colour is rounded down and the darker rounded up by the whole
truncation of the table.

Constants stand on the left of each sum: `Nat.add` recurses on its right
argument, so the kernel never counts up to `flare` when calibration replays a
proof over unknown luminances.
-/

namespace Strop.Draw.Contrast

/-- The table's scale. -/
def scale : Nat := 10000000

def linearTable : List Nat := [
  0, 3035, 6070, 9105, 12141, 15176, 18211, 21246,
  24282, 27317, 30352, 33465, 36765, 40247, 43914, 47769,
  51815, 56053, 60488, 65120, 69954, 74990, 80231, 85681,
  91340, 97212, 103298, 109600, 116122, 122864, 129830, 137020,
  144438, 152085, 159962, 168073, 176419, 185002, 193823, 202885,
  212190, 221738, 231533, 241576, 251868, 262412, 273208, 284260,
  295568, 307134, 318960, 331047, 343398, 356013, 368894, 382043,
  395462, 409151, 423114, 437350, 451862, 466650, 481718, 497065,
  512694, 528606, 544802, 561284, 578054, 595112, 612460, 630100,
  648032, 666259, 684781, 703600, 722718, 742135, 761853, 781874,
  802198, 822827, 843762, 865004, 886555, 908417, 930589, 953074,
  975873, 998987, 1022417, 1046164, 1070231, 1094617, 1119324, 1144353,
  1169706, 1195384, 1221387, 1247718, 1274376, 1301364, 1328683, 1356333,
  1384316, 1412632, 1441284, 1470272, 1499597, 1529261, 1559264, 1589608,
  1620293, 1651321, 1682694, 1714411, 1746474, 1778884, 1811642, 1844749,
  1878207, 1912016, 1946178, 1980693, 2015562, 2050787, 2086368, 2122307,
  2158605, 2195261, 2232279, 2269658, 2307400, 2345505, 2383975, 2422811,
  2462013, 2501582, 2541520, 2581828, 2622506, 2663556, 2704977, 2746773,
  2788942, 2831487, 2874408, 2917706, 2961382, 3005437, 3049873, 3094689,
  3139887, 3185467, 3231432, 3277780, 3324515, 3371636, 3419144, 3467040,
  3515325, 3564001, 3613067, 3662525, 3712376, 3762621, 3813260, 3864294,
  3915724, 3967552, 4019777, 4072402, 4125426, 4178850, 4232676, 4286904,
  4341536, 4396571, 4452011, 4507857, 4564110, 4620769, 4677837, 4735314,
  4793201, 4851499, 4910208, 4969329, 5028864, 5088813, 5149176, 5209955,
  5271151, 5332764, 5394794, 5457244, 5520114, 5583403, 5647115, 5711248,
  5775804, 5840784, 5906188, 5972017, 6038273, 6104955, 6172065, 6239603,
  6307571, 6375968, 6444796, 6514056, 6583748, 6653872, 6724431, 6795424,
  6866853, 6938717, 7011018, 7083757, 7156935, 7230551, 7304607, 7379104,
  7454042, 7529422, 7605245, 7681511, 7758222, 7835377, 7912979, 7991027,
  8069522, 8148465, 8227857, 8307698, 8387990, 8468732, 8549926, 8631572,
  8713671, 8796223, 8879231, 8962693, 9046611, 9130986, 9215818, 9301108,
  9386857, 9473065, 9559733, 9646862, 9734452, 9822505, 9911020, 10000000
]

/-- `t = ⌊scale · f(c / 255)⌋`. -/
def exact (c t : Nat) : Bool :=
  if c ≤ 10 then
    decide (t * (255 * 1292) ≤ c * scale * 100 ∧ c * scale * 100 < (t + 1) * (255 * 1292))
  else
    let n := 1000 * c + 14025
    let d := 269025
    decide (t ^ 5 * d ^ 12 ≤ scale ^ 5 * n ^ 12 ∧ scale ^ 5 * n ^ 12 < (t + 1) ^ 5 * d ^ 12)

def exactFrom : Nat → List Nat → Bool
  | _, [] => true
  | c, t :: ts => exact c t && exactFrom (c + 1) ts

set_option maxRecDepth 10000 in
/-- Every entry of the table is the floor of the transfer function. -/
theorem linear_table_exact : linearTable.length = 256 ∧ exactFrom 0 linearTable = true := by
  decide

def linear (c : Nat) : Nat := linearTable.getD c 0

/-- A colour is `0xrrggbb`; its relative luminance times `scale · 10^4`. -/
def luminance (rgb : Nat) : Nat :=
  2126 * linear (rgb / 65536 % 256) + 7152 * linear (rgb / 256 % 256) + 722 * linear (rgb % 256)

/-- WCAG's 0.05 at the luminance's scale. -/
def flare : Nat := scale * 500

/-- What the table's floors can lose from one luminance. -/
def slack : Nat := 10000

/-- 100 times the contrast ratio, never above the true one. -/
def contrast (a b : Nat) : Nat :=
  100 * (flare + max (luminance a) (luminance b))
    / (flare + slack + min (luminance a) (luminance b))

/-- The ratio is at least `floor / 100`. -/
def Meets (floor a b : Nat) : Prop := floor ≤ contrast a b

instance (floor a b : Nat) : Decidable (Meets floor a b) := inferInstanceAs (Decidable (_ ≤ _))

/-- `Theme::readable`: the ink where it clears 4.5:1 on the plane, else the
primary text ink. -/
def readable (ink plane text : Nat) : Nat :=
  if 9 * (flare + min (luminance ink) (luminance plane))
      ≤ 2 * (flare + max (luminance ink) (luminance plane)) then ink
  else text

/-- The certified bound is never above the ratio of the floored luminances,
which `readable` compares. -/
theorem meets_clears (a b : Nat) (h : Meets 450 a b) :
    9 * (flare + min (luminance a) (luminance b))
      ≤ 2 * (flare + max (luminance a) (luminance b)) := by
  unfold Meets contrast at h
  generalize hlo : min (luminance a) (luminance b) = lo at h ⊢
  generalize max (luminance a) (luminance b) = hi at h ⊢
  have room : 0 < slack := by decide
  generalize flare = k at h ⊢
  have pos : 0 < k + slack + lo := by omega
  have := (Nat.le_div_iff_mul_le pos).mp h
  simp only [slack] at this
  omega

/-- Painting through `readable` never paints below 4.5:1 on a plane the text
ink clears: the ink is either certified above 4.5:1 to within the table's
floors or replaced by the text. -/
theorem readable_clears (ink plane text : Nat) (h : Meets 450 text plane) :
    let painted := readable ink plane text
    9 * (flare + min (luminance painted) (luminance plane))
      ≤ 2 * (flare + max (luminance painted) (luminance plane)) := by
  intro painted
  simp only [painted, readable]
  split
  · rename_i c; exact c
  · exact meets_clears _ _ h

end Strop.Draw.Contrast
