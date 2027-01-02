use crate::ActionResult;
use bace_types::EntityId;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HousingRequest {
    Buy {
        slumlord: EntityId,
        payments: Vec<EntityId>,
    },
    Rent {
        slumlord: EntityId,
        payments: Vec<EntityId>,
    },
    Abandon,
    Query,
    SetOpen(bool),
    SetStorageOpen(bool),
    SetHooksVisible(bool),
    /// Only the bound owner's live allegiance can supply the monarch.
    SetAllegianceGuest(bool),
    SetAllegianceStorage(bool),
    /// Restricted to the current monarch or Castellan on the monarch's own
    /// villa or mansion. This never delegates personal house access commands.
    AllegianceHouse {
        house: EntityId,
        storage: bool,
        enabled: bool,
    },
    SetGuest {
        guest: EntityId,
        storage: bool,
    },
    RemoveGuest(EntityId),
    ClearGuests,
    ClearStorageGuests,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HousingRejection {
    NotBound,
    OwnershipMismatch,
    StaleSequence,
    MissingHouse,
    NotOwner,
    AlreadyOwned,
    Requirements,
    OutOfRange,
    AccessDenied,
    Olthoi,
    InvalidPayment,
    InsufficientPayment,
    StaleView,
    Capacity,
    Overflow,
    DurabilityPending,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HousingChange {
    Changed {
        house: EntityId,
        generation: u64,
        operation: u64,
    },
    Unchanged,
}
pub type HousingOutcome = ActionResult<HousingChange, HousingRejection>;
