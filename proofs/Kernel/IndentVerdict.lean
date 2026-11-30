import Kernel.Indent

/-!
# Indentation verdict (indent detection RFC, #331)

The verdict `strop_kernel::indent::verdict` reads from a sample's counts
(`Kernel/Indent.lean` has the counts and `tally_spec`): no evidence,
tabs alone, the widest witnessed width, a uniform file, and the two-to-one
majorities of a mixed file.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel.Indent

/-! ## The width -/

/-- Candidate `j` is witnessed by a step and four fifths of the space-led
lines sit on its grid. -/
def Fits (t : indent.Tally) (j : Nat) : Prop :=
  1 ≤ (t.steps.val[j]!).val ∧ 5 * (t.off.val[j]!).val ≤ t.space_led.val

/-- The width found is 0 or a candidate that fits. -/
theorem width_witnessed (t : indent.Tally) :
    indent.width t ⦃ w => w.val = 0 ∨ ∃ j < 4, w.val = W j ∧ Fits t j ⦄ := by
  unfold indent.width indent.width_loop
  apply loop.spec_decr_nat
    (fun s : U32 × Usize => 4 - s.2.val)
    (fun s => s.2.val ≤ 4 ∧ (s.1.val = 0 ∨ ∃ j < 4, s.1.val = W j ∧ Fits t j))
  · intro ⟨ found, k ⟩ ⟨ hk, hf ⟩
    simp only at hk hf
    unfold indent.width_loop.body
    try dsimp only
    split
    next hz =>
      split
      next hlt =>
        step as ⟨ st, hst ⟩
        split
        next h1 =>
          step as ⟨ of, hof ⟩
          simp only [lift, bind_ok]
          step as ⟨ five, hfive ⟩
          split
          next hle =>
            step as ⟨ w, hw ⟩
            step as ⟨ k1, hk1 ⟩
            have hwv := W_get w k (by scalar_tac) hw
            refine ⟨ by scalar_tac, Or.inr ⟨ k.val, by scalar_tac, hwv, ?_, ?_ ⟩, by scalar_tac ⟩
            · rw [getElem!_pos t.steps.val k.val (by simp; scalar_tac), ← hst]; scalar_tac
            · rw [getElem!_pos t.off.val k.val (by simp; scalar_tac), ← hof]; scalar_tac
          next hgt =>
            step as ⟨ k1, hk1 ⟩
            exact ⟨ by scalar_tac, hf, by scalar_tac ⟩
        next h0 =>
          step as ⟨ k1, hk1 ⟩
          exact ⟨ by scalar_tac, hf, by scalar_tac ⟩
      next hge => simpa using hf
    next hnz => simpa using hf
  · exact ⟨ by simp, Or.inl (by simp) ⟩

theorem W_strict (i j : Nat) (hi : i < j) (hj : j < 4) : W j < W i := by
  obtain ⟨ h0, h1, h2, h3 ⟩ := W_values
  rcases (by omega : j = 1 ∨ j = 2 ∨ j = 3) with rfl | rfl | rfl <;>
    rcases (by omega : i = 0 ∨ i = 1 ∨ i = 2) with rfl | rfl | rfl <;> omega

/-- The width found is at least as wide as every candidate that fits. -/
theorem width_widest (t : indent.Tally) :
    indent.width t ⦃ w => ∀ j < 4, Fits t j → ∃ i ≤ j, w.val = W i ⦄ := by
  unfold indent.width indent.width_loop
  apply loop.spec_decr_nat
    (fun s : U32 × Usize => 4 - s.2.val)
    (fun s => s.2.val ≤ 4 ∧ ((s.1.val = 0 ∧ ∀ j < s.2.val, ¬ Fits t j) ∨
      ∃ i < 4, s.1.val = W i ∧ ∀ j < i, ¬ Fits t j))
  · intro ⟨ found, k ⟩ ⟨ hk, hf ⟩
    simp only at hk hf
    unfold indent.width_loop.body
    try dsimp only
    split
    next hz =>
      have hz' : found.val = 0 := by scalar_tac
      have hnone : ∀ j < k.val, ¬ Fits t j := by
        rcases hf with ⟨ _, h ⟩ | ⟨ i, hi, hw, _ ⟩
        · exact h
        · have := W_pos i hi; omega
      split
      next hlt =>
        step as ⟨ st, hst ⟩
        have hsteps : (t.steps.val[k.val]!).val = st.val := by
          rw [getElem!_pos t.steps.val k.val (by simp; scalar_tac), ← hst]
        split
        next h1 =>
          step as ⟨ of, hof ⟩
          have hoff : (t.off.val[k.val]!).val = of.val := by
            rw [getElem!_pos t.off.val k.val (by simp; scalar_tac), ← hof]
          simp only [lift, bind_ok]
          step as ⟨ five, hfive ⟩
          split
          next hle =>
            step as ⟨ w, hw ⟩
            step as ⟨ k1, hk1 ⟩
            have hwv := W_get w k (by scalar_tac) hw
            exact ⟨ by scalar_tac, Or.inr ⟨ k.val, by scalar_tac, hwv, hnone ⟩, by scalar_tac ⟩
          next hgt =>
            step as ⟨ k1, hk1 ⟩
            refine ⟨ by scalar_tac, Or.inl ⟨ hz', fun j hj => ?_ ⟩, by scalar_tac ⟩
            by_cases hjk : j < k.val
            · exact hnone j hjk
            · have : j = k.val := by scalar_tac
              subst this
              intro ⟨ _, h5 ⟩
              rw [hoff] at h5
              scalar_tac
        next h0 =>
          step as ⟨ k1, hk1 ⟩
          refine ⟨ by scalar_tac, Or.inl ⟨ hz', fun j hj => ?_ ⟩, by scalar_tac ⟩
          by_cases hjk : j < k.val
          · exact hnone j hjk
          · have : j = k.val := by scalar_tac
            subst this
            intro ⟨ h1', _ ⟩
            rw [hsteps] at h1'
            scalar_tac
      next hge =>
        simp only [WP.spec_ok]
        intro j hj hfit
        exact absurd hfit (hnone j (by scalar_tac))
    next hnz =>
      simp only [WP.spec_ok]
      intro j hj hfit
      rcases hf with ⟨ h0, _ ⟩ | ⟨ i, hi, hw, hbefore ⟩
      · simp_all
      · refine ⟨ i, ?_, hw ⟩
        by_contra hlt
        exact hbefore j (by omega) hfit
  · exact ⟨ by simp, Or.inl ⟨ by simp, fun j hj => by simp at hj ⟩ ⟩


/-! ## The verdict over the counts -/

/-- Walk straight-line code: take each branch, step each checked operation. -/
macro "walk" : tactic =>
  `(tactic| repeat' (first | simp only [bind_ok, WP.spec_ok, lift] | dsimp only | split | step))

/-- A space width in the verdict is a nonzero width `width` found. -/
theorem verdict_from_width (t : indent.Tally) (P : U32 → Prop) (hw : indent.width t ⦃ P ⦄) :
    indent.verdict t ⦃ v => ∀ w, (v = .Spaces w ∨ v = .SpacesAndTabs w) → P w ∧ w.val ≠ 0 ⦄ := by
  unfold indent.verdict
  split
  · split <;> simp
  · apply WP.spec_bind hw
    intro w hP
    walk <;> simp_all

/-- `verdict` never fails. -/
theorem verdict_total (t : indent.Tally) : indent.verdict t ⦃ _ => True ⦄ :=
  WP.spec_mono (verdict_from_width t _ (width_witnessed t)) (fun _ _ => trivial)

/-- No tab-led and no space-led line: `Unknown`. -/
theorem verdict_no_evidence (t : indent.Tally) (htab : t.tab_led.val = 0)
    (hsp : t.space_led.val = 0) :
    indent.verdict t ⦃ v => v = .Unknown ⦄ := by
  unfold indent.verdict
  simp [show t.space_led = 0#u32 by scalar_tac, show t.tab_led = 0#u32 by scalar_tac]

/-- Tab-led lines and no space-led line: `Tabs`. -/
theorem verdict_tabs_only (t : indent.Tally) (htab : 0 < t.tab_led.val)
    (hsp : t.space_led.val = 0) :
    indent.verdict t ⦃ v => v = .Tabs ⦄ := by
  unfold indent.verdict
  simp [show t.space_led = 0#u32 by scalar_tac, show t.tab_led ≠ 0#u32 by scalar_tac]

/-- With both kinds present, tabs win only with twice the space-led lines,
spaces only with twice the tab-led lines. -/
theorem verdict_mixed_majority (t : indent.Tally) (htab : 0 < t.tab_led.val)
    (hsp : 0 < t.space_led.val) :
    indent.verdict t ⦃ v => (v = .Tabs → 2 * t.space_led.val ≤ t.tab_led.val) ∧
      (∀ w, v = .Spaces w → 2 * t.tab_led.val ≤ t.space_led.val) ⦄ := by
  unfold indent.verdict
  simp only [show ¬ t.space_led = 0#u32 by scalar_tac, ↓reduceIte]
  apply WP.spec_bind (width_witnessed t)
  intro w _
  simp only [show ¬ t.tab_led = 0#u32 by scalar_tac, ↓reduceIte]
  walk <;> simp_all


/-! ## The verdict over the lines -/

theorem mem_pairs {α : Type} (l : List α) (a b : α) :
    (a, b) ∈ pairs l ↔ ∃ i, ∃ h : i + 1 < l.length, l[i] = a ∧ l[i + 1] = b := by
  induction l with
  | nil => simp [pairs]
  | cons x r ih =>
    cases r with
    | nil => simp [pairs]
    | cons y r' =>
      simp only [pairs, List.mem_cons, Prod.mk.injEq] at ih ⊢
      rw [ih]
      constructor
      · rintro (⟨ rfl, rfl ⟩ | ⟨ i, h, h1, h2 ⟩)
        · exact ⟨ 0, by simp, rfl, rfl ⟩
        · exact ⟨ i + 1, by simp at h ⊢; omega, by simpa using h1, by simpa using h2 ⟩
      · rintro ⟨ i, h, h1, h2 ⟩
        cases i with
        | zero => left; simp at h1 h2; exact ⟨ h1.symm, h2.symm ⟩
        | succ i => right; exact ⟨ i, by simp at h ⊢; omega, by simpa using h1, by simpa using h2 ⟩

/-- Some line is exactly `w` spaces deeper than the line before it, neither
starting with a tab. -/
def Stepped (l : List indent.Lead) (w : Nat) : Prop :=
  ∃ i, ∃ h : i + 1 < l.length, l[i].tabs.val = 0 ∧ l[i + 1].tabs.val = 0 ∧
    l[i + 1].spaces.val = l[i].spaces.val + w

theorem rise_eq (a b : indent.Lead) (w : Nat) (hw : 0 < w) :
    riseModel a b = w ↔ a.tabs.val = 0 ∧ b.tabs.val = 0 ∧ b.spaces.val = a.spaces.val + w := by
  unfold riseModel
  split_ifs <;> omega

theorem stepped_iff (l : List indent.Lead) (w : Nat) (hw : 0 < w) :
    0 < stepCount w l ↔ Stepped l w := by
  unfold stepCount Stepped
  rw [List.countP_pos_iff]
  constructor
  · rintro ⟨ ⟨ a, b ⟩, hmem, hr ⟩
    obtain ⟨ i, h, rfl, rfl ⟩ := (mem_pairs l a b).mp hmem
    exact ⟨ i, h, (rise_eq _ _ w hw).mp (by simpa using hr) ⟩
  · rintro ⟨ i, h, hr ⟩
    exact ⟨ (l[i], l[i + 1]), (mem_pairs l _ _).mpr ⟨ i, h, rfl, rfl ⟩,
      by simpa using (rise_eq _ _ w hw).mpr hr ⟩

theorem grid_split (w : Nat) (l : List indent.Lead) : spaceLed l = onGrid w l + offGrid w l := by
  induction l with
  | nil => simp [spaceLed, onGrid, offGrid]
  | cons x r ih =>
    simp only [spaceLed, onGrid, offGrid] at ih ⊢
    rw [List.countP_cons, List.countP_cons, List.countP_cons, ih]
    by_cases h1 : x.tabs.val = 0 <;> by_cases h2 : 2 ≤ x.spaces.val <;>
      by_cases h3 : x.spaces.val % w = 0 <;> simp [h1, h2, h3] <;> omega

theorem W_mem (j : Nat) (hj : j < 4) : W j = 8 ∨ W j = 4 ∨ W j = 3 ∨ W j = 2 := by
  obtain ⟨ h0, h1, h2, h3 ⟩ := W_values
  rcases (by omega : j = 0 ∨ j = 1 ∨ j = 2 ∨ j = 3) with rfl | rfl | rfl | rfl <;> omega

/-- A space width the verdict gives is one of `WIDTHS`, some line steps
exactly that far past the line before it, and at least four fifths of the
space-led lines sit at a multiple of it. -/
theorem verdict_width_witnessed (lines : Slice indent.Lead) :
    (do let t ← indent.tally lines; indent.verdict t) ⦃ v => ∀ w,
      (v = .Spaces w ∨ v = .SpacesAndTabs w) →
        (w.val = 8 ∨ w.val = 4 ∨ w.val = 3 ∨ w.val = 2) ∧ Stepped lines.val w.val ∧
        4 * spaceLed lines.val ≤ 5 * onGrid w.val lines.val ⦄ := by
  apply WP.spec_bind (tally_counts lines)
  intro t ⟨ _, hsp, _, hj ⟩
  apply WP.spec_mono (verdict_from_width t _ (width_witnessed t))
  intro v hv w hw
  obtain ⟨ h0 | ⟨ j, hj4, hwj, hst, hoff ⟩, hne ⟩ := hv w hw
  · exact absurd h0 hne
  have hpos := W_pos j hj4
  obtain ⟨ hoffj, hstj ⟩ := hj j hj4
  refine ⟨ hwj ▸ W_mem j hj4, ?_, ?_ ⟩
  · rw [hwj, ← stepped_iff _ _ hpos]
    rw [hstj] at hst
    simp only [sat] at hst
    omega
  · have hsplit := grid_split (W j) lines.val
    rw [hoffj, hsp] at hoff
    simp only [sat] at hoff
    rw [hwj]
    have : U32.max = 4294967295 := U32.max_eq
    omega


/-- No candidate wider than the verdict's space width has both a step and
four fifths of the space-led lines on its grid (for a sample whose counts
fit a `u32`; the sampler reads at most 1,000 lines). -/
theorem verdict_widest (lines : Slice indent.Lead) (hlen : lines.val.length ≤ U32.max) :
    (do let t ← indent.tally lines; indent.verdict t) ⦃ v => ∀ w,
      (v = .Spaces w ∨ v = .SpacesAndTabs w) → ∀ j < 4, w.val < W j →
        ¬ (Stepped lines.val (W j) ∧ 4 * spaceLed lines.val ≤ 5 * onGrid (W j) lines.val) ⦄ := by
  apply WP.spec_bind (tally_counts lines)
  intro t ⟨ _, hsp, _, hj ⟩
  apply WP.spec_mono (verdict_from_width t _ (width_widest t))
  intro v hv w hw j hj4 hlt ⟨ hstep, hcov ⟩
  obtain ⟨ hoffj, hstj ⟩ := hj j hj4
  have hpos := W_pos j hj4
  have hsteps := (stepped_iff _ _ hpos).mpr hstep
  have hsplit := grid_split (W j) lines.val
  have hsl : spaceLed lines.val ≤ lines.val.length := List.countP_le_length
  have hfit : Fits t j := by
    refine ⟨ ?_, ?_ ⟩
    · rw [hstj]; simp only [sat]; have : U32.max = 4294967295 := U32.max_eq; omega
    · rw [hoffj, hsp]; simp only [sat]; omega
  obtain ⟨ i, hij, hwi ⟩ := (hv w hw).1 j hj4 hfit
  rcases Nat.lt_or_eq_of_le hij with h | h
  · have := W_strict i j h hj4; omega
  · subst h; omega


/-- In a sample with no tab whose every increase is `k`, every adjacent pair
rises by 0 or by `k`. -/
theorem uniform_rise (l : List indent.Lead) (k : Nat)
    (hnotab : ∀ x ∈ l, x.tabs.val = 0)
    (hrise : ∀ i (h : i + 1 < l.length), l[i].spaces.val < l[i + 1].spaces.val →
      l[i + 1].spaces.val = l[i].spaces.val + k) :
    ∀ p ∈ pairs l, riseModel p.1 p.2 = 0 ∨ riseModel p.1 p.2 = k := by
  rintro ⟨ a, b ⟩ hp
  obtain ⟨ i, h, rfl, rfl ⟩ := (mem_pairs l a b).mp hp
  have := hrise i h
  have ha := hnotab l[i] (List.getElem_mem _)
  have hb := hnotab l[i + 1] (List.getElem_mem _)
  unfold riseModel
  simp only [ha, hb, ne_eq, not_true_eq_false, or_self, ↓reduceIte]
  by_cases hlt : l[i].spaces.val < l[i + 1].spaces.val
  · right; have := this hlt; omega
  · left; omega

/-- A sample printed at one width `k` of `WIDTHS`, with no tab, at least one
line deeper than the line before it and every such increase exactly `k`,
detects as `Spaces k`. -/
theorem verdict_uniform (lines : Slice indent.Lead) (k : Nat) (hk : k = 8 ∨ k = 4 ∨ k = 3 ∨ k = 2)
    (hnotab : ∀ x ∈ lines.val, x.tabs.val = 0)
    (hgrid : ∀ x ∈ lines.val, x.spaces.val % k = 0)
    (hrise : ∀ i (h : i + 1 < lines.val.length),
      lines.val[i].spaces.val < lines.val[i + 1].spaces.val →
        lines.val[i + 1].spaces.val = lines.val[i].spaces.val + k)
    (hone : ∃ i, ∃ h : i + 1 < lines.val.length,
      lines.val[i].spaces.val < lines.val[i + 1].spaces.val) :
    (do let t ← indent.tally lines; indent.verdict t) ⦃ v => ∃ w, v = .Spaces w ∧ w.val = k ⦄ := by
  obtain ⟨ h0, h1, h2, h3 ⟩ := W_values
  obtain ⟨ jk, hjk4, hjk ⟩ : ∃ jk < 4, W jk = k := by
    rcases hk with rfl | rfl | rfl | rfl
    · exact ⟨ 0, by omega, h0 ⟩
    · exact ⟨ 1, by omega, h1 ⟩
    · exact ⟨ 2, by omega, h2 ⟩
    · exact ⟨ 3, by omega, h3 ⟩
  have hkpos : 2 ≤ k := by omega
  obtain ⟨ i, hi, hlt ⟩ := hone
  have hstepped : Stepped lines.val k :=
    ⟨ i, hi, hnotab _ (List.getElem_mem _), hnotab _ (List.getElem_mem _), hrise i hi hlt ⟩
  have htab0 : tabLed lines.val = 0 := by
    unfold tabLed; rw [List.countP_eq_zero]; intro x hx; simp [hnotab x hx]
  have hoff0 : offGrid k lines.val = 0 := by
    unfold offGrid; rw [List.countP_eq_zero]; intro x hx; simp [hgrid x hx]
  have hsp1 : 0 < spaceLed lines.val := by
    unfold spaceLed; rw [List.countP_pos_iff]
    refine ⟨ lines.val[i + 1], List.getElem_mem _, ?_ ⟩
    have := hrise i hi hlt
    simp [hnotab _ (List.getElem_mem hi)]; omega
  have hother : ∀ j < 4, W j ≠ k → stepCount (W j) lines.val = 0 := by
    intro j hj hne
    have hr := uniform_rise lines.val k hnotab hrise
    unfold stepCount; rw [List.countP_eq_zero]
    intro p hp
    have := W_pos j hj
    rcases hr p hp with h | h <;> simp [h] <;> omega
  apply WP.spec_bind (tally_counts lines)
  intro t ⟨ htab, hsp, _, hj ⟩
  have hsat : ∀ n, 0 < n → 0 < sat n := by
    intro n hn; simp only [sat]; have : U32.max = 4294967295 := U32.max_eq; omega
  unfold indent.verdict
  have hspv : 0 < t.space_led.val := by rw [hsp]; exact hsat _ hsp1
  simp only [show ¬ t.space_led = 0#u32 by scalar_tac, ↓reduceIte]
  apply WP.spec_bind (WP.spec_and (width_witnessed t) (width_widest t))
  intro w ⟨ hwit, hwid ⟩
  have htabv : t.tab_led = 0#u32 := by
    have : t.tab_led.val = 0 := by rw [htab, htab0]; rfl
    scalar_tac
  have hfit : Fits t jk := by
    obtain ⟨ hoffj, hstj ⟩ := hj jk hjk4
    refine ⟨ ?_, ?_ ⟩
    · rw [hstj, hjk]; exact hsat _ ((stepped_iff _ _ (by omega)).mpr hstepped)
    · rw [hoffj, hjk, hoff0]; simp [sat]
  obtain ⟨ i', _, hwi' ⟩ := hwid jk hjk4 hfit
  have hw0 : w.val ≠ 0 := by have := W_pos i' (by omega); omega
  have hwk : w.val = k := by
    rcases hwit with h | ⟨ j, hj4, hwj, hst, _ ⟩
    · exact absurd h hw0
    · by_contra hne
      have hz := hother j hj4 (by omega)
      rw [(hj j hj4).2, hz] at hst
      simp [sat] at hst
  simp only [htabv, ↓reduceIte, show ¬ w = 0#u32 by scalar_tac]
  simp only [WP.spec_ok]
  exact ⟨ w, rfl, hwk ⟩

end Strop.Kernel.Indent
