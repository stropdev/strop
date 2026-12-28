//! Sovel-DSL refinement types for bridge geometry and protocol bounds (#1187).

/// Valid non-zero bridge terminal width (`1..=4096` columns).
#[tauten::refined(value >= 1 && value <= 4096, serde)]
pub struct GridCols(u16);

impl GridCols {
    pub const DEFAULT: Self = Self::lit::<80>();
}

/// Valid non-zero bridge terminal height (`1..=2048` rows).
#[tauten::refined(value >= 1 && value <= 2048, serde)]
pub struct GridRows(u16);

impl GridRows {
    pub const DEFAULT: Self = Self::lit::<24>();
}

/// Bounded bridge protocol version (`1..=100`).
#[tauten::refined(value >= 1 && value <= 100, serde)]
pub struct ProtocolVersion(u32);

impl ProtocolVersion {
    pub const CURRENT: Self = Self::lit::<2>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_refined_bounds_validate_and_deserialize() {
        assert_eq!(GridCols::DEFAULT.get(), 80);
        assert_eq!(GridRows::DEFAULT.get(), 24);
        assert_eq!(ProtocolVersion::CURRENT.get(), crate::PROTOCOL);
        assert!(GridCols::try_new(0).is_none());
        assert!(GridCols::try_new(4097).is_none());
        assert!(GridRows::try_new(0).is_none());
        assert!(ProtocolVersion::try_new(0).is_none());
        assert!(serde_json::from_str::<GridCols>("0").is_err());
        assert_eq!(serde_json::from_str::<GridCols>("120").unwrap().get(), 120);
        assert!(!GridCols::PREDICATE_LEAN.is_empty());
    }
}
