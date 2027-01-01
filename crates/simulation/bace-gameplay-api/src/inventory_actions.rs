use crate::{ActionContext, ActionResult};
use bace_types::EntityId;
/// Client proposals; simulation supplies ownership, views, geometry and IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InventoryRequest {
    Move {
        item: EntityId,
        container: EntityId,
        placement: i32,
    },
    Drop {
        item: EntityId,
    },
    Equip {
        item: EntityId,
        location: u32,
    },
    SplitToContainer {
        item: EntityId,
        container: EntityId,
        placement: i32,
        amount: i32,
    },
    SplitToWorld {
        item: EntityId,
        amount: i32,
    },
    SplitToWield {
        item: EntityId,
        location: u32,
        amount: i32,
    },
    Merge {
        source: EntityId,
        target: EntityId,
        amount: i32,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InventoryRejection {
    NotBound,
    OwnershipMismatch,
    StaleSequence,
    MissingItem,
    MissingContainer,
    Busy,
    OutOfRange,
    Obstructed,
    MissingGeometry,
    InvalidCount,
    InvalidPlacement,
    Attuned,
    TradeReserved,
    ActivePet,
    Capacity,
    Burden,
    AccessDenied,
    StaleView,
    InvalidEquip,
    Requirements,
    UniqueItem,
    Quest,
    /// A cold equipment calculation no longer matches the live player revision.
    StaleSnapshot,
    InvalidState,
    Overflow,
    DurabilityPending,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventoryChange {
    pub operation: u64,
    pub objects: Vec<EntityId>,
}
pub type InventoryOutcome = ActionResult<InventoryChange, InventoryRejection>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InventoryCorrelation {
    pub context: ActionContext,
    pub operation: u64,
}

/// An offered descendant and the exact containment edge approved by the
/// simulation. The parent keeps its identity when a loaded bag changes hands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExchangeMember {
    pub item: EntityId,
    pub revision: u64,
    pub stack: u32,
    pub parent: EntityId,
    pub slot: u32,
    pub pack_slot: bool,
}

/// Server-owned offer. One top-level object uses one trade window slot.
/// Descendants are ordered parent first, then by inventory lane and slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExchangeOffer {
    pub item: EntityId,
    pub revision: u64,
    pub amount: u32,
    pub descendants: Vec<ExchangeMember>,
}

impl ExchangeOffer {
    /// Both character leases must fit alongside item rows in the 1,024
    /// participants of a single atomic placement operation.
    pub const MAX_ITEMS: usize = 1024 - 2;

    pub fn item_ids(&self) -> impl Iterator<Item = EntityId> + '_ {
        std::iter::once(self.item).chain(self.descendants.iter().map(|child| child.item))
    }
}
