//! Keep CreateObject description flags current for observers arriving after
//! public PK and house barrier updates. Existing audiences retain their
//! immutable Create payloads until reliable admission.
use super::*;

// ACE WorldObject_Networking.cs:873, ObjectDescriptionFlag.ImmuneCellRestrictions.
const IMMUNE_CELL_RESTRICTIONS: u32 = 0x0040_0000;
impl VisibilityService {
    pub(crate) fn ignores_house_barriers(&self, actor: EntityId, incarnation: u64) -> bool {
        self.objects.get(&actor).is_some_and(|object| {
            object.blueprint.incarnation == incarnation
                && object.blueprint.description.game.description_flags & IMMUNE_CELL_RESTRICTIONS
                    != 0
        })
    }
    pub(crate) fn replace_house_barriers(
        &mut self,
        actor: EntityId,
        incarnation: u64,
        enabled: bool,
    ) -> Result<(), VisibilityServiceError> {
        self.replace_player_flags(actor, incarnation, |flags| {
            if enabled {
                *flags |= IMMUNE_CELL_RESTRICTIONS;
            } else {
                *flags &= !IMMUNE_CELL_RESTRICTIONS;
            }
        })
    }

    pub(crate) fn replace_player_pk_status(
        &mut self,
        actor: EntityId,
        incarnation: u64,
        status: u32,
    ) -> Result<(), VisibilityServiceError> {
        self.replace_player_flags(actor, incarnation, |flags| {
            crate::player_entry::set_pk_flags(flags, status)
        })
    }
    fn replace_player_flags(
        &mut self,
        actor: EntityId,
        incarnation: u64,
        update: impl FnOnce(&mut u32),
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
        update(&mut description.game.description_flags);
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
