//! Keep CreateObject description flags current for observers arriving after
//! the public PlayerKillerStatus update. Existing audiences retain their
//! immutable Create payloads until reliable admission.
use super::*;

impl VisibilityService {
    pub(crate) fn replace_player_pk_status(
        &mut self,
        actor: EntityId,
        incarnation: u64,
        status: u32,
    ) -> Result<(), VisibilityServiceError> {
        let old = &self
            .objects
            .get(&actor)
            .ok_or(VisibilityServiceError::Stale)?
            .blueprint;
        if old.incarnation != incarnation {
            return Err(VisibilityServiceError::Stale);
        }
        let mut description = (*old.description).clone();
        crate::player_entry::set_pk_flags(&mut description.game.description_flags, status);
        if description.game.description_flags == old.description.game.description_flags {
            return Ok(());
        }
        self.register_object(
            incarnation,
            old.revision
                .checked_add(1)
                .ok_or(VisibilityServiceError::Capacity)?,
            old.admitted_tick,
            Arc::new(description),
            old.children.clone(),
        )
    }
}
