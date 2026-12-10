//! Ranges with vim shape (0014): charwise ops carry the motion
//! inclusivity (dfx vs dtx differ by it); linewise is line-shaped.

use crate::id;

/// How vim thinks about a range (0014): charwise ops carry the motion's
/// inclusivity (dfx vs dtx differ by it); linewise is line-shaped.
/// Blockwise lands with visual block — the enum is the extension point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MotionShape {
    Characterwise { inclusive: bool },
    Linewise,
}

/// A half-open byte range `[start, end)` plus its vim shape. Fields are
/// ByteOffset — the storage coordinate is typed end to end (0014).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Range {
    pub start: id::ByteOffset,
    pub end: id::ByteOffset,
    pub shape: MotionShape,
}

impl Range {
    pub fn charwise(start: impl Into<id::ByteOffset>, end: impl Into<id::ByteOffset>) -> Self {
        let (start, end) = (start.into(), end.into());
        debug_assert!(start <= end);
        Self {
            start,
            end,
            shape: MotionShape::Characterwise { inclusive: false },
        }
    }
    pub fn linewise(start: impl Into<id::ByteOffset>, end: impl Into<id::ByteOffset>) -> Self {
        let (start, end) = (start.into(), end.into());
        debug_assert!(start <= end);
        Self {
            start,
            end,
            shape: MotionShape::Linewise,
        }
    }
    pub fn is_linewise(&self) -> bool {
        matches!(self.shape, MotionShape::Linewise)
    }
    /// The resolver's inclusive flag folds into the shape (0014).
    pub fn with_inclusive(mut self, inclusive: bool) -> Self {
        if let MotionShape::Characterwise { inclusive: i } = &mut self.shape {
            *i = inclusive;
        }
        self
    }
    pub fn inclusive(&self) -> bool {
        matches!(self.shape, MotionShape::Characterwise { inclusive: true })
    }
    /// Length in bytes.
    pub fn len(&self) -> usize {
        self.end - self.start
    }
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_knows_its_shape_and_extent() {
        let c = Range::charwise(2, 5);
        assert!(!c.is_linewise() && !c.inclusive());
        assert_eq!((c.len(), c.is_empty()), (3, false));
        let l = Range::linewise(4, 4);
        assert!(l.is_linewise() && !l.inclusive());
        assert_eq!((l.len(), l.is_empty()), (0, true));
        assert_eq!(Range::charwise(0, 1).len(), 1);
    }

    #[test]
    fn inclusivity_folds_into_charwise_shapes_only() {
        let inclusive = Range::charwise(0, 2).with_inclusive(true);
        assert!(inclusive.inclusive());
        assert!(!inclusive.with_inclusive(false).inclusive());
        assert!(!Range::linewise(0, 2).with_inclusive(true).inclusive());
        assert!(Range::linewise(0, 2).with_inclusive(true).is_linewise());
    }
}
