use serde::{Deserialize, Serialize};

macro_rules! identifier {
    ($name:ident, $width:ty) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub $width);
    };
}

identifier!(EntityId, u32);
identifier!(WeenieId, u32);
identifier!(CellId, u32);
identifier!(AccountId, u64);

/// Server-only identity. Never serialize this as an ACE object reference or
/// recover an alias by truncating the low word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectGuid(pub u64);

impl ObjectGuid {
    pub const fn is_transient(self) -> bool {
        self.0 > i64::MAX as u64 && self.0 as u32 != 0
    }

    /// Positive SQLite keys above the entire retail alias namespace.
    pub const fn is_durable(self) -> bool {
        self.0 > u32::MAX as u64 && self.0 <= i64::MAX as u64
    }
}

/// A pinned translation. Callers must validate both fields against the
/// authoritative owner before accepting work from an earlier observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectIdentity {
    pub guid: ObjectGuid,
    pub alias: EntityId,
}
