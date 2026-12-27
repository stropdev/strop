//! Compilation is deterministic; native cancellation and program caches never
//! cross the recording boundary. Replay reconstructs the checked query itself.
use super::{CompiledQuery, QuerySpec};
use serde::{Deserialize, Serialize};

impl Serialize for CompiledQuery {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.checked.spec.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for CompiledQuery {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        QuerySpec::deserialize(deserializer)?
            .compile()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::value::{Error, MapDeserializer};

    #[test]
    fn a_record_without_a_valid_origin_never_falls_back_to_vim() {
        let source = ("source", "a.b");
        let missing = MapDeserializer::<_, Error>::new([source].into_iter());
        let malformed = MapDeserializer::<_, Error>::new([source, ("project", "a.b")].into_iter());
        assert!(CompiledQuery::deserialize(missing).is_err());
        assert!(CompiledQuery::deserialize(malformed).is_err());
    }
}
