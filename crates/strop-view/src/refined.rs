//! Sovel-DSL refinement types for view layout bounds (#1187).

/// Bounded gutter width in cells (`1..=32`).
#[tauten::refined(value >= 1 && value <= 32, serde)]
pub struct GutterCols(u16);

impl GutterCols {
    pub const MIN: Self = Self::lit::<1>();
}

/// Bounded rendered pane width in cells (`1..=1024`).
#[tauten::refined(value >= 1 && value <= 1024, serde)]
pub struct PaneCols(u16);

/// Bounded rendered pane height in cells (`1..=512`).
#[tauten::refined(value >= 1 && value <= 512, serde)]
pub struct PaneRows(u16);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_refined_bounds_hold() {
        assert_eq!(GutterCols::MIN.get(), 1);
        assert!(GutterCols::try_new(0).is_none());
        assert!(GutterCols::try_new(33).is_none());
        assert_eq!(PaneCols::try_new(100).unwrap().get(), 100);
        assert!(PaneCols::try_new(0).is_none());
        assert_eq!(PaneRows::try_new(30).unwrap().get(), 30);
        assert!(PaneRows::try_new(513).is_none());
        assert!(!PaneCols::PREDICATE_LEAN.is_empty());
    }
}
