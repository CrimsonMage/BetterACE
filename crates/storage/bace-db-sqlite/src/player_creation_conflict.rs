//! Exact relational uniqueness conflicts for definite player-creation rollback.
use crate::StoreError;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerCreationConflict {
    Name,
    Slot,
}
impl StoreError {
    pub fn player_creation_conflict(&self) -> Option<PlayerCreationConflict> {
        if matches!(self, Self::NameConflict) {
            return Some(PlayerCreationConflict::Name);
        }
        if matches!(self, Self::CharacterSlotsFull) {
            return Some(PlayerCreationConflict::Slot);
        }
        let Self::Sql(error) = self else {
            return None;
        };
        let db = error.as_database_error()?;
        if !db.is_unique_violation() {
            return None;
        }
        match db.message() {
            "UNIQUE constraint failed: players.canonical_name" => {
                Some(PlayerCreationConflict::Name)
            }
            "UNIQUE constraint failed: players.account_id, players.slot" => {
                Some(PlayerCreationConflict::Slot)
            }
            _ => None,
        }
    }
}
