import Kernel.IndentVerdict

/-!
# Indentation resolution and columns (indent detection RFC, #331)

`strop_kernel::indent::resolve` takes each property of a buffer's indent
from the strongest source naming it; `reach` and `layout` are the column
arithmetic of `>>`, `<<`, `:>` and `:<`.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel.Indent

/-! ## Resolution -/

/-- Property `get` of the sources: `v` is what the first source naming it
says, at index `f`, or the fallback `fb` at `f = l.length` when none does. -/
def First {β : Type} (get : indent.Say → Option β) (l : List indent.Say) (fb v : β) (f : Nat) : Prop :=
  (∀ j < f, (l[j]?).bind get = none) ∧
    ((f < l.length ∧ (l[f]?).bind get = some v) ∨ (f = l.length ∧ v = fb))

/-- The same over the sources before `i`. -/
def Taken {β : Type} (get : indent.Say → Option β) (l : List indent.Say) (fb v : β) (f i : Nat) : Prop :=
  (f = l.length ∧ v = fb ∧ ∀ j < i, (l[j]?).bind get = none) ∨
    (f < i ∧ (l[f]?).bind get = some v ∧ ∀ j < f, (l[j]?).bind get = none)

theorem taken_first {β : Type} (get : indent.Say → Option β) (l : List indent.Say) (fb v : β) (f : Nat)
    (h : Taken get l fb v f l.length) : First get l fb v f := by
  rcases h with ⟨ hf, hv, hnone ⟩ | ⟨ hf, hv, hnone ⟩
  · exact ⟨ fun j hj => hnone j (by omega), Or.inr ⟨ hf, hv ⟩ ⟩
  · exact ⟨ hnone, Or.inl ⟨ hf, hv ⟩ ⟩

/-- One source more: `first` keeps an earlier source's word, else takes this
one's. -/
theorem first_taken {β : Type} (get : indent.Say → Option β) (l : List indent.Say) (fb v : β)
    (f i n : Usize) (hn : n.val = l.length) (hi : i.val < l.length)
    (h : Taken get l fb v f.val i.val) :
    indent.first (get l[i.val]) v f i n ⦃ r => Taken get l fb r.1 r.2.val (i.val + 1) ⦄ := by
  unfold indent.first
  have hget : (l[i.val]?).bind get = get l[i.val] := by simp [List.getElem?_eq_getElem hi]
  split
  next hfn =>
    have hf : f.val = l.length := by rw [← hn]; scalar_tac
    have ⟨ _, hv, hnone ⟩ : f.val = l.length ∧ v = fb ∧ ∀ j < i.val, (l[j]?).bind get = none := by
      rcases h with h | ⟨ hf', _ ⟩
      · exact h
      · omega
    split
    next hnone' =>
      simp only [WP.spec_ok]
      refine Or.inl ⟨ hf, hv, fun j hj => ?_ ⟩
      rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hj) with h | h
      · exact hnone j h
      · subst h; rwa [hget]
    next x hsome =>
      simp only [WP.spec_ok]
      exact Or.inr ⟨ by omega, by rwa [hget], hnone ⟩
  next hfn =>
    simp only [WP.spec_ok]
    rcases h with ⟨ hf, _, _ ⟩ | ⟨ hf, hv, hnone ⟩
    · exact absurd (by scalar_tac) hfn
    · exact Or.inr ⟨ by omega, hv, hnone ⟩

/-- The loop over the sources takes each property from the first source
naming it. -/
theorem resolve_loop_first (sources : Slice indent.Say) (fs : indent.Style) (fw : U32) :
    indent.resolve_loop sources (Slice.len sources) fs fw fw (Slice.len sources) (Slice.len sources)
      (Slice.len sources) 0#usize ⦃ r =>
      Taken (·.style) sources.val fs r.1 r.2.2.2.1.val sources.val.length ∧
      Taken (·.width) sources.val fw r.2.1 r.2.2.2.2.1.val sources.val.length ∧
      Taken (·.tab) sources.val fw r.2.2.1 r.2.2.2.2.2.val sources.val.length ⦄ := by
  unfold indent.resolve_loop
  apply loop.spec_decr_nat
    (fun s : indent.Style × U32 × U32 × Usize × Usize × Usize × Usize =>
      sources.val.length - s.2.2.2.2.2.2.val)
    (fun s => s.2.2.2.2.2.2.val ≤ sources.val.length ∧
      Taken (·.style) sources.val fs s.1 s.2.2.2.1.val s.2.2.2.2.2.2.val ∧
      Taken (·.width) sources.val fw s.2.1 s.2.2.2.2.1.val s.2.2.2.2.2.2.val ∧
      Taken (·.tab) sources.val fw s.2.2.1 s.2.2.2.2.2.1.val s.2.2.2.2.2.2.val)
  · intro ⟨ st, wd, tb, sf, wf, tf, i ⟩ ⟨ hi, hs, hw, ht ⟩
    simp only at hi hs hw ht
    unfold indent.resolve_loop.body
    try dsimp only
    split
    next hlt =>
      have hil : i.val < sources.val.length := by scalar_tac
      have hn : (Slice.len sources).val = sources.val.length := by simp
      step as ⟨ say, hsay ⟩
      subst hsay
      apply WP.spec_bind (first_taken (·.style) sources.val fs st sf i _ hn hil hs)
      rintro ⟨ st1, sf1 ⟩ hs1
      apply WP.spec_bind (first_taken (·.width) sources.val fw wd wf i _ hn hil hw)
      rintro ⟨ wd1, wf1 ⟩ hw1
      apply WP.spec_bind (first_taken (·.tab) sources.val fw tb tf i _ hn hil ht)
      rintro ⟨ tb1, tf1 ⟩ ht1
      step as ⟨ i1, hi1 ⟩
      simp only at hs1 hw1 ht1
      rw [← hi1] at hs1 hw1 ht1
      exact ⟨ by scalar_tac, hs1, hw1, ht1, by scalar_tac ⟩
    next hge =>
      simp only [WP.spec_ok]
      have : i.val = sources.val.length := by scalar_tac
      rw [this] at hs hw ht
      exact ⟨ hs, hw, ht ⟩
  · refine ⟨ by simp, ?_, ?_, ?_ ⟩ <;> exact Or.inl ⟨ by simp, rfl, fun j hj => by simp at hj ⟩

/-- A width held to 1–16 columns. -/
def clampN (v : Nat) : Nat := if v < 1 then 1 else if 16 < v then 16 else v

theorem clamp_spec (w : U32) : indent.clamp w ⦃ r => r.val = clampN w.val ⦄ := by
  unfold indent.clamp clampN
  split_ifs <;> simp_all

/-- `finish` keeps the style and its source and the clamped tab width and
its source, and under a space style the clamped indent width and its
source. -/
theorem finish_keeps (st : indent.Style) (sf : Usize) (wd : U32) (wf : Usize) (tb : U32) (tf : Usize) :
    indent.finish st sf wd wf tb tf ⦃ r =>
      r.style = st ∧ r.from.val[0]! = sf ∧ r.from.val[2]! = tf ∧ r.tab.val = clampN tb.val ∧
      (st = .Spaces → r.from.val[1]! = wf ∧ r.width.val = clampN wd.val) ⦄ := by
  unfold indent.finish
  cases st <;> simp only [bind_ok] <;>
    apply WP.spec_bind (clamp_spec _) <;> intro cw hcw <;>
    apply WP.spec_bind (clamp_spec _) <;> intro ct hct <;>
    simp [WP.spec_ok, Array.make, hcw, hct]

/-- Under a tab style the indent width is the tab width, from the same
source. -/
theorem finish_tabs_one_width (st : indent.Style) (sf : Usize) (wd : U32) (wf : Usize) (tb : U32)
    (tf : Usize) :
    indent.finish st sf wd wf tb tf ⦃ r =>
      r.style = .Tabs → r.width = r.tab ∧ r.from.val[1]! = r.from.val[2]! ⦄ := by
  unfold indent.finish
  cases st
  · simp only [bind_ok]
    apply WP.spec_bind (clamp_spec _); intro cw _
    apply WP.spec_bind (clamp_spec _); intro ct _
    simp
  · simp only [bind_ok]
    apply WP.spec_bind (clamp_spec _); intro cw hcw
    apply WP.spec_bind (clamp_spec _); intro ct hct
    simp only [WP.spec_ok, Array.make]
    intro _
    exact ⟨ UScalar.eq_of_val_eq (by rw [hcw, hct]), by simp ⟩

/-- Both widths `finish` returns are 1 to 16 columns. -/
theorem finish_bounds (st : indent.Style) (sf : Usize) (wd : U32) (wf : Usize) (tb : U32) (tf : Usize) :
    indent.finish st sf wd wf tb tf ⦃ r =>
      1 ≤ r.width.val ∧ r.width.val ≤ 16 ∧ 1 ≤ r.tab.val ∧ r.tab.val ≤ 16 ⦄ := by
  have hc : ∀ w, indent.clamp w ⦃ r => 1 ≤ r.val ∧ r.val ≤ 16 ⦄ := by
    intro w
    unfold indent.clamp
    split_ifs <;> simp only [WP.spec_ok] <;> scalar_tac
  unfold indent.finish
  cases st <;> simp only [bind_ok] <;>
    apply WP.spec_bind (hc _) <;> intro cw hcw <;>
    apply WP.spec_bind (hc _) <;> intro ct hct <;>
    simp only [WP.spec_ok] <;> omega

/-- Each property is the first source's that names it, else the fallback,
and `from` is that source's index (`sources.len()` for the fallback); the
widths are then held to 1–16. A tab style's indent width is its tab width
(`resolve_tabs_one_width`), so the indent width is the first named only
under a space style. -/
theorem resolve_first_say (sources : Slice indent.Say) (fs : indent.Style) (fw : U32) :
    indent.resolve sources fs fw ⦃ r =>
      First (·.style) sources.val fs r.style (r.from.val[0]!).val ∧
      (∃ tb, First (·.tab) sources.val fw tb (r.from.val[2]!).val ∧ r.tab.val = clampN tb.val) ∧
      (r.style = .Spaces →
        ∃ wd, First (·.width) sources.val fw wd (r.from.val[1]!).val ∧ r.width.val = clampN wd.val) ⦄ := by
  unfold indent.resolve
  apply WP.spec_bind (resolve_loop_first sources fs fw)
  rintro ⟨ st, wd, tb, sf, wf, tf ⟩ ⟨ hs, hw, ht ⟩
  apply WP.spec_mono (finish_keeps st sf wd wf tb tf)
  rintro r ⟨ hst, h0, h2, htb, hsp ⟩
  refine ⟨ by rw [hst, h0]; exact taken_first _ _ _ _ _ hs,
    ⟨ tb, by rw [h2]; exact taken_first _ _ _ _ _ ht, htb ⟩, fun hs' => ?_ ⟩
  obtain ⟨ h1, hwd ⟩ := hsp (hst ▸ hs')
  exact ⟨ wd, by rw [h1]; exact taken_first _ _ _ _ _ hw, hwd ⟩

/-- A resolved tab style has one width: the indent width is the tab width,
and both come from the same source. -/
theorem resolve_tabs_one_width (sources : Slice indent.Say) (fs : indent.Style) (fw : U32) :
    indent.resolve sources fs fw ⦃ r =>
      r.style = .Tabs → r.width = r.tab ∧ r.from.val[1]! = r.from.val[2]! ⦄ := by
  unfold indent.resolve
  apply WP.spec_bind (resolve_loop_first sources fs fw)
  rintro ⟨ st, wd, tb, sf, wf, tf ⟩ _
  exact finish_tabs_one_width st sf wd wf tb tf

/-- Both widths are 1 to 16 columns, whatever the sources say. -/
theorem resolve_bounds (sources : Slice indent.Say) (fs : indent.Style) (fw : U32) :
    indent.resolve sources fs fw ⦃ r =>
      1 ≤ r.width.val ∧ r.width.val ≤ 16 ∧ 1 ≤ r.tab.val ∧ r.tab.val ≤ 16 ⦄ := by
  unfold indent.resolve
  apply WP.spec_bind (resolve_loop_first sources fs fw)
  rintro ⟨ st, wd, tb, sf, wf, tf ⟩ _
  exact finish_bounds st sf wd wf tb tf


/-! ## Columns: what whitespace reaches, and the whitespace for a column -/

/-- One blank byte's step from column `c`: a tab to the next multiple of
`tab`, a space one column, held at `u32::MAX`. -/
def advance (tab c : Nat) (b : U8) : Nat :=
  if b.val = 9 then min (c + (tab - c % tab)) U32.max else min (c + 1) U32.max

/-- The column the leading blanks of `l` reach from column `c`. -/
def reachFrom (tab : Nat) : Nat → List U8 → Nat
  | c, [] => c
  | c, b :: rest => if b.val = 32 ∨ b.val = 9 then reachFrom tab (advance tab c b) rest else c

theorem stop_spec (tab : U32) : indent.stop tab ⦃ r => r.val = max tab.val 1 ⦄ := by
  unfold indent.stop
  split
  · simp_all
  · have : tab.val ≠ 0 := by intro h; simp_all
    simp only [WP.spec_ok]
    omega

/-- `reach` is the column the leading blanks reach, a tab advancing to the
next multiple of the tab width (a zero width counting as one). -/
theorem reach_spec (line : Slice U8) (tab : U32) :
    indent.reach line tab ⦃ r => r.val = reachFrom (max tab.val 1) 0 line.val ⦄ := by
  unfold indent.reach
  apply WP.spec_bind (stop_spec tab)
  intro t ht
  rw [← ht]
  unfold indent.reach_loop
  apply loop.spec_decr_nat
    (fun s : U32 × Usize => line.val.length - s.2.val)
    (fun s => s.2.val ≤ line.val.length ∧
      reachFrom t.val s.1.val (line.val.drop s.2.val) = reachFrom t.val 0 line.val)
  · intro ⟨ column, i ⟩ ⟨ hi, hinv ⟩
    simp only at hi hinv
    have htpos : 0 < t.val := by rw [ht]; omega
    unfold indent.reach_loop.body
    try dsimp only
    split
    next hlt =>
      have hil : i.val < line.val.length := by scalar_tac
      rw [List.drop_eq_getElem_cons hil] at hinv
      step as ⟨ b, hb ⟩
      rw [← hb] at hinv
      split
      next h32 =>
        have hb32 : b.val = 32 := by rw [h32]; rfl
        split
        next h9 => rw [h9] at h32; cases h32
        next _ =>
          simp only [bind_ok]
          step as ⟨ i1, hi1 ⟩
          refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
          rw [← hinv, hi1, reachFrom]
          simp [hb32, advance, u32_saturating_add_val]
      next hn32 =>
        have hb32 : b.val ≠ 32 := by intro h; exact hn32 (UScalar.eq_of_val_eq h)
        split
        next h9 =>
          have hb9 : b.val = 9 := by rw [h9]; rfl
          step as ⟨ r, hr ⟩
          step as ⟨ d, hd ⟩
          step as ⟨ i1, hi1 ⟩
          refine ⟨ by scalar_tac, ?_, by scalar_tac ⟩
          rw [← hinv, hi1, reachFrom]
          simp [hb9, advance, u32_saturating_add_val, hd, hr]
        next hn9 =>
          have hb9 : b.val ≠ 9 := by intro h; exact hn9 (UScalar.eq_of_val_eq h)
          simp only [WP.spec_ok]
          rw [← hinv, reachFrom]
          simp [hb32, hb9]
    next hge =>
      simp only [WP.spec_ok]
      have : i.val = line.val.length := by scalar_tac
      rw [this, List.drop_length] at hinv
      simpa [reachFrom] using hinv
  · exact ⟨ by simp, rfl ⟩

theorem reach_spaces (tab c n : Nat) (rest : List U8) (h : c + n ≤ U32.max) :
    reachFrom tab c (List.replicate n 32#u8 ++ rest) = reachFrom tab (c + n) rest := by
  induction n generalizing c with
  | zero => simp
  | succ n ih =>
    rw [List.replicate_succ, List.cons_append, reachFrom]
    simp only [show (32#u8 : U8).val = 32 from rfl, true_or, ↓reduceIte]
    have hstep : advance tab c 32#u8 = c + 1 := by
      simp only [advance, show ¬ (32#u8 : U8).val = 9 from by decide, ↓reduceIte]
      omega
    rw [hstep, ih (c + 1) (by omega)]
    rw [Nat.add_assoc, Nat.add_comm 1 n]

theorem reach_tabs (tab k n : Nat) (rest : List U8)
    (h : (k + n) * tab ≤ U32.max) :
    reachFrom tab (k * tab) (List.replicate n 9#u8 ++ rest) = reachFrom tab ((k + n) * tab) rest := by
  induction n generalizing k with
  | zero => simp
  | succ n ih =>
    rw [List.replicate_succ, List.cons_append, reachFrom]
    simp only [show (9#u8 : U8).val = 9 from rfl, or_true, ↓reduceIte]
    have hstep : advance tab (k * tab) 9#u8 = (k + 1) * tab := by
      have h2 : (k + 1) * tab ≤ U32.max := le_trans (Nat.mul_le_mul_right tab (by omega)) h
      rw [Nat.add_mul, Nat.one_mul] at h2 ⊢
      simp only [advance, show (9#u8 : U8).val = 9 from rfl, ↓reduceIte, Nat.mul_mod_left,
        Nat.sub_zero]
      omega
    rw [hstep, ih (k + 1) (by rw [show k + 1 + n = k + (n + 1) by omega]; exact h)]
    rw [show k + 1 + n = k + (n + 1) by omega]

/-- The whitespace `layout` writes for a column reaches exactly that
column, and a space style writes no tab. -/
theorem layout_reach (columns tab : U32) (style : indent.Style) :
    indent.layout columns tab style ⦃ l =>
      (style = .Spaces → l.tabs.val = 0) ∧
      reachFrom (max tab.val 1) 0
        (List.replicate l.tabs.val 9#u8 ++ List.replicate l.spaces.val 32#u8) = columns.val ⦄ := by
  unfold indent.layout
  apply WP.spec_bind (stop_spec tab)
  intro t ht
  rw [← ht]
  have htpos : 0 < t.val := by rw [ht]; omega
  have hmax : columns.val ≤ U32.max := by scalar_tac
  cases style
  · dsimp only
    simp only [WP.spec_ok]
    refine ⟨ fun _ => rfl, ?_ ⟩
    rw [show (0#u32 : U32).val = 0 from rfl, List.replicate_zero, List.nil_append]
    have := reach_spaces t.val 0 columns.val [] (by omega)
    simpa [reachFrom] using this
  · dsimp only
    step as ⟨ q, hq ⟩
    step as ⟨ m, hm ⟩
    refine ⟨ fun h => indent.Style.noConfusion h, ?_ ⟩
    have hdiv : columns.val / t.val * t.val + columns.val % t.val = columns.val :=
      Nat.div_add_mod' columns.val t.val
    have h1 := reach_tabs t.val 0 q.val (List.replicate m.val 32#u8)
      (by rw [hq]; simp only [Nat.zero_add]; have := Nat.div_mul_le_self columns.val t.val; omega)
    simp only [Nat.zero_mul, Nat.zero_add] at h1
    have h2 := reach_spaces t.val (q.val * t.val) m.val [] (by rw [hq, hm]; omega)
    rw [List.append_nil] at h2
    rw [h1, h2]
    simp only [reachFrom]
    rw [hq, hm]
    omega

end Strop.Kernel.Indent
