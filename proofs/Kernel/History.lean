import Extracted.StropKernel

/-!
# The undo tree's walk (#511)

Theorems over the Aeneas translation of `strop_kernel::history`: the depth of
a node, the path of a move between two nodes (`plan`) and the last-visited
pointers it leaves (`links`).

This first layer states what the production caller relies on before anything
else: `depth`, `plan` and `links` never fail on any input, a tree that is
broken (a node outside it, a cycle, arrays too short for the path) included,
and they write only inside the slices they are given, keeping their lengths.
The tree theorems (HIST-1, HIST-2, HIST-4, HIST-5: the path lands on the text
of the target revision, undo then redo is the identity, redo retraces the
path) follow in the proofs PR.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel.History

theorem sat_add_val (x y : Usize) :
    (core.num.Usize.saturating_add x y).val = min (x.val + y.val) Usize.max := by
  simp only [core.num.Usize.saturating_add, UScalar.saturating_add, UScalar.val,
    BitVec.toNat_ofNat, UScalar.max_USize_eq]
  have hmax : Usize.max < 2 ^ UScalarTy.Usize.numBits := by
    simp [Usize.max, Usize.numBits]
  rw [Nat.mod_eq_of_lt (by omega), Nat.min_comm]

theorem sat_sub_val (x y : Usize) :
    (core.num.Usize.saturating_sub x y).val = x.val - y.val := by
  simp only [core.num.Usize.saturating_sub, UScalar.saturating_sub, UScalar.val,
    BitVec.toNat_ofNat, Nat.zero_max]
  have := x.hBounds
  rw [Nat.mod_eq_of_lt (by simp only [UScalar.val] at this; omega)]

/-- The saturating operations, as steps. -/
@[step]
theorem lift_sat_add (x y : Usize) :
    lift (core.num.Usize.saturating_add x y) ⦃ r => r.val = min (x.val + y.val) Usize.max ⦄ := by
  simp only [lift, WP.spec_ok]; exact sat_add_val x y

@[step]
theorem lift_sat_sub (x y : Usize) :
    lift (core.num.Usize.saturating_sub x y) ⦃ r => r.val = x.val - y.val ⦄ := by
  simp only [lift, WP.spec_ok]; exact sat_sub_val x y

/-- `depth`'s loop never fails and counts at most `parent.len()` steps. -/
theorem depth_loop_total (parent : Slice Usize) (node steps : Usize)
    (hs : steps.val ≤ parent.val.length) :
    history.depth_loop parent node steps ⦃ r => r.val ≤ parent.val.length ⦄ := by
  unfold history.depth_loop
  apply loop.spec_decr_nat
    (fun s : Usize × Usize => parent.val.length - s.2.val)
    (fun s => s.2.val ≤ parent.val.length)
  · intro ⟨ n', s' ⟩ hs'
    simp only at hs'
    unfold history.depth_loop.body
    try dsimp only
    split
    next h0 =>
      split
      next h1 =>
        split
        next h2 =>
          have hn : n'.val < parent.val.length := by scalar_tac
          have hst : s'.val < parent.val.length := by scalar_tac
          step as ⟨ n1, hn1 ⟩
          step as ⟨ s1, hs1 ⟩
          refine ⟨ by scalar_tac, by scalar_tac ⟩
        next h2 => simp_all
      next h1 => simp_all
    next h0 => simp_all
  · exact hs

/-- `depth` never fails and is at most `parent.len()`. -/
@[step]
theorem depth_total (parent : Slice Usize) (at_ : Usize) :
    history.depth parent at_ ⦃ r => r.val ≤ parent.val.length ⦄ := by
  unfold history.depth
  exact depth_loop_total parent at_ 0#usize (by simp)

/-- `plan`'s loop never fails and keeps both output lengths. -/
theorem plan_loop_total (parent ups downs : Slice Usize)
    (left right fuel low high u d : Usize)
    (hf : u.val + d.val + fuel.val ≤ Usize.max) :
    history.plan_loop parent ups downs left right fuel low high u d ⦃ r =>
      r.1.val.length = ups.val.length ∧ r.2.1.val.length = downs.val.length ⦄ := by
  unfold history.plan_loop
  apply loop.spec_decr_nat
    (fun s : Slice Usize × Slice Usize × Usize × Usize × Usize × Usize × Usize × Usize × Usize =>
      s.2.2.2.2.1.val)
    (fun s => s.1.val.length = ups.val.length ∧ s.2.1.val.length = downs.val.length ∧
      s.2.2.2.2.2.2.2.1.val + s.2.2.2.2.2.2.2.2.val + s.2.2.2.2.1.val ≤ Usize.max)
  · rintro ⟨ ups', downs', left', right', fuel', low', high', u', d' ⟩ ⟨ hu, hd, hfuel ⟩
    simp only at hu hd hfuel
    unfold history.plan_loop.body
    try dsimp only
    split
    next h0 =>
      split
      next h1 =>
        split
        next h2 =>
          split
          next h3 =>
            have hp : fuel'.val > 0 := by scalar_tac
            split
            next h4 =>
              have hlow : low'.val < parent.val.length := by scalar_tac
              have hu1 : u'.val + 1 ≤ Usize.max := by omega
              split
              next hc =>
                have hc' : u'.val < ups'.val.length := by scalar_tac
                step as ⟨ ups2, hups2 ⟩
                step as ⟨ u2, hu2 ⟩
                step as ⟨ low2, hlow2 ⟩
                step as ⟨ left2, hleft2 ⟩
                step as ⟨ fuel1, hfuel1 ⟩
                refine ⟨ ?_, hd, ?_, ?_ ⟩
                · simp [hups2, hu]
                · omega
                · omega
              next hc =>
                step as ⟨ u2, hu2 ⟩
                step as ⟨ low2, hlow2 ⟩
                step as ⟨ left2, hleft2 ⟩
                step as ⟨ fuel1, hfuel1 ⟩
                refine ⟨ hu, hd, ?_, ?_ ⟩
                · omega
                · omega
            next h4 =>
              have hhigh : high'.val < parent.val.length := by scalar_tac
              have hd1 : d'.val + 1 ≤ Usize.max := by omega
              split
              next hc =>
                have hc' : d'.val < downs'.val.length := by scalar_tac
                step as ⟨ downs2, hdowns2 ⟩
                step as ⟨ d2, hd2 ⟩
                step as ⟨ high2, hhigh2 ⟩
                step as ⟨ right2, hright2 ⟩
                step as ⟨ fuel1, hfuel1 ⟩
                refine ⟨ hu, ?_, ?_, ?_ ⟩
                · simp [hdowns2, hd]
                · omega
                · omega
              next hc =>
                step as ⟨ d2, hd2 ⟩
                step as ⟨ high2, hhigh2 ⟩
                step as ⟨ right2, hright2 ⟩
                step as ⟨ fuel1, hfuel1 ⟩
                refine ⟨ hu, hd, ?_, ?_ ⟩
                · omega
                · omega
          next h3 => simp_all
        next h2 => simp_all
      next h1 => simp_all
    next h0 => simp_all
  · exact ⟨ rfl, rfl, hf ⟩

/-- `plan` never fails and keeps both output lengths. -/
theorem plan_total (parent : Slice Usize) (from_ to_ : Usize) (ups downs : Slice Usize) :
    history.plan parent from_ to_ ups downs ⦃ r =>
      r.2.1.val.length = ups.val.length ∧ r.2.2.val.length = downs.val.length ⦄ := by
  unfold history.plan
  step as ⟨ left, hl ⟩
  step as ⟨ right, hr ⟩
  step as ⟨ fuel, hfuel ⟩
  step with plan_loop_total as ⟨ r, hr1, hr2 ⟩
  all_goals scalar_tac

/-- `links`'s first loop never fails and keeps `out`'s length. -/
theorem links_loop0_total (parent ups : Slice Usize) (out : Slice (Usize × Usize))
    (n k fork : Usize) :
    history.links_loop0 parent ups out n k fork ⦃ r => r.1.val.length = out.val.length ⦄ := by
  unfold history.links_loop0
  apply loop.spec_decr_nat
    (fun s : Slice (Usize × Usize) × Usize × Usize × Usize => ups.val.length - s.2.2.1.val)
    (fun s => s.1.val.length = out.val.length)
  · rintro ⟨ out', n', k', fork' ⟩ hl
    simp only at hl
    unfold history.links_loop0.body
    try dsimp only
    split
    next hk =>
      have hkb : k'.val < ups.val.length := by scalar_tac
      step as ⟨ node, hnode ⟩
      split_ifs <;> step*
    next hk => simp_all
  · rfl

/-- `links`'s second loop never fails and keeps `out`'s length. -/
theorem links_loop1_total (downs : Slice Usize) (out : Slice (Usize × Usize))
    (n k above : Usize) (hk : k.val ≤ downs.val.length) :
    history.links_loop1 downs out n k above ⦃ r => r.2.val.length = out.val.length ⦄ := by
  unfold history.links_loop1
  apply loop.spec_decr_nat
    (fun s : Slice (Usize × Usize) × Usize × Usize × Usize => s.2.2.1.val)
    (fun s => s.2.2.1.val ≤ downs.val.length ∧ s.1.val.length = out.val.length)
  · rintro ⟨ out', n', k', above' ⟩ ⟨ hk', hl ⟩
    simp only at hk' hl
    unfold history.links_loop1.body
    try dsimp only
    split
    next hpos =>
      have hkp : k'.val > 0 := by scalar_tac
      split_ifs <;> step*
    next hpos => simp_all
  · exact ⟨ hk, rfl ⟩

/-- `links` never fails and keeps `out`'s length. -/
theorem links_total (parent : Slice Usize) (from_ : Usize) (ups downs : Slice Usize)
    (out : Slice (Usize × Usize)) :
    history.links parent from_ ups downs out ⦃ r => r.2.val.length = out.val.length ⦄ := by
  unfold history.links
  step with links_loop0_total as ⟨ r, hr1, hr2, hr3 ⟩
  step with links_loop1_total as ⟨ r2, hr4 ⟩
  all_goals scalar_tac

end Strop.Kernel.History
