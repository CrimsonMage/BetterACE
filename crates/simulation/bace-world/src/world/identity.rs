//! Checked simulation-owner identities across transient object kinds.
use super::{Combatant, World, WorldError};
use bace_types::ObjectGuid;

impl World {
    /// Called once by production startup with the durable world execution epoch.
    /// Epoch zero is reserved for isolated in-memory harnesses.
    pub fn bind_transient_epoch(&mut self, epoch: u64) -> Result<(), WorldError> {
        if self.transient_epoch != 0
            || self.transient_serial != 0
            || !(1..=0x7fff_ffff).contains(&epoch)
        {
            return Err(WorldError::InvalidObjectGuid);
        }
        self.transient_epoch = epoch as u32;
        Ok(())
    }

    /// The admission owner calls this before its first irreversible mutation.
    pub fn can_admit_player_body(&self) -> bool {
        self.transient_serial < u32::MAX
    }

    pub(super) fn next_transient_guid(&mut self) -> Result<ObjectGuid, WorldError> {
        self.transient_serial = self
            .transient_serial
            .checked_add(1)
            .ok_or(WorldError::InvalidObjectGuid)?;
        Ok(ObjectGuid(
            1_u64 << 63 | u64::from(self.transient_epoch) << 32 | u64::from(self.transient_serial),
        ))
    }

    /// Preflight before inserting a body, committing a region or reserving a
    /// pet charge. Failed preparation can leave a gap, never a retried serial.
    pub fn stamp_nonplayer(&mut self, combatant: &mut Combatant) -> Result<(), WorldError> {
        if combatant.profile().player || combatant.incarnation() != 0 {
            return Err(WorldError::InvalidObjectGuid);
        }
        combatant
            .stamp_nonplayer(self.next_transient_guid()?)
            .map_err(|_| WorldError::InvalidObjectGuid)
    }
}
