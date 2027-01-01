use crate::ActionResult;
use bace_types::EntityId;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UseDoor {
    pub door: EntityId,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorChange {
    Motion {
        door: EntityId,
        open: bool,
        /// Front-side direct opening. Only this recipient may see Door.OnTalk.
        direct_front_open: bool,
        generation: u64,
        server_control: u16,
        animation_sequence: u16,
    },
    /// Private ViewContents or CloseContainer. The public motion is separate.
    ChestView {
        chest: EntityId,
        open: bool,
        close_only: bool,
        /// A successful open changed the player's quest registry.
        quest_stamped: bool,
    },
    ChestInUse,
    ChestQuestWait {
        seconds: u32,
    },
    ChestQuestLimit,
    Busy,
    /// The authoritative locked door, including a switch's linked target.
    Locked {
        door: EntityId,
    },
    Unchanged,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorRejection {
    NotBound,
    OwnershipMismatch,
    MissingActor,
    StaleSequence,
    MissingDoor,
    OutOfRange,
    Obstructed,
    MissingGeometry,
    Capacity,
    InvalidState,
}
pub type DoorOutcome = ActionResult<DoorChange, DoorRejection>;
