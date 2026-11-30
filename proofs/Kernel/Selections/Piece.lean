import Extracted.StropKernel

/-!
# A register's pieces at several cursors (many-selections RFC §4)

Theorems over the Aeneas translation of `strop_kernel::selections::piece`.

- `piece_total`: `piece` never fails.
- `piece_own`: a register holding one piece per cursor gives cursor `k` its
  own piece, the `k`-th.
- `piece_whole`: any other count gives no cursor a piece of its own: the
  whole text goes to each.
-/

open Aeneas Aeneas.Std Result
open strop_kernel

namespace Strop.Kernel

/-- `piece` never fails. -/
theorem piece_total (pieces cursors k : Usize) :
    selections.piece pieces cursors k ⦃ _ => True ⦄ := by
  unfold selections.piece
  split <;> (try split) <;> simp

/-- As many pieces as cursors: cursor `k` puts the `k`-th piece. -/
theorem piece_own (pieces cursors k : Usize) (hcount : pieces = cursors)
    (hk : k.val < cursors.val) :
    selections.piece pieces cursors k ⦃ r => r = some k ⦄ := by
  unfold selections.piece
  have hlt : k < cursors := hk
  simp [hcount, hlt]

/-- Any other count: no cursor puts a piece of its own. -/
theorem piece_whole (pieces cursors k : Usize) (hcount : pieces ≠ cursors) :
    selections.piece pieces cursors k ⦃ r => r = none ⦄ := by
  unfold selections.piece
  simp [hcount]

end Strop.Kernel
