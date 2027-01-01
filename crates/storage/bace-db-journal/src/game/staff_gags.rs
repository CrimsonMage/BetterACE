use super::{Error, Key as K, Transaction};
use bace_persistence::{OfflineStaffPlayer, OwnershipState, StaffGagOperation, StaffGagReceipt};
use bace_storage_codec::PlayerSaveV6;
use sha2::{Digest, Sha256};
impl Transaction<'_> {
    /// One indexed, bounded offline before-image. The write rechecks this lease.
    pub fn load_offline_staff_player(
        &mut self,
        character: u32,
    ) -> Result<OfflineStaffPlayer, Error> {
        self.stage(|tx| {
            if character == 0 {
                return Err(Error::Invalid("staff target identity"));
            }

            let lease = tx
                .character_lease(character)?
                .filter(|l| l.state == OwnershipState::Offline)
                .ok_or(Error::OwnershipConflict)?;
            Ok(OfflineStaffPlayer {
                lease,
                snapshot: tx.aggregate(character)?,
            })
        })
    }
    pub fn apply_staff_gag(
        &mut self,
        operation: &StaffGagOperation,
    ) -> Result<StaffGagReceipt, Error> {
        self.stage(|tx| {
            let digest = fingerprint(operation)?;

            let key = K::Gag(operation.operation_id);
            if let Some(saved) = tx.get::<[u8; 32]>(key.clone())? {
                if digest != saved {
                    return Err(Error::OperationMismatch);
                }
                return Ok(StaffGagReceipt {
                    operation_id: operation.operation_id,
                    acknowledgement: crate::validation::ack(&operation.snapshot),
                });
            }
            tx.check_lease(operation.lease)?;
            let candidate = PlayerSaveV6::decode(&operation.snapshot.bytes)
                .map_err(|_| Error::Invalid("staff gag player snapshot"))?;
            validate_properties(operation, &candidate)?;
            if operation.lease.state == OwnershipState::Offline {
                let bytes = tx.aggregate(operation.lease.character_id)?.bytes;
                let before = PlayerSaveV6::decode_or_migrate(&bytes)
                    .map_err(|_| Error::Invalid("staff prior player"))?;
                validate_offline_change(before, candidate)?;
            }

            let acknowledgement = tx
                .write_rows(std::slice::from_ref(&operation.snapshot))?
                .remove(0);
            tx.put(key, digest)?;
            Ok(StaffGagReceipt {
                operation_id: operation.operation_id,
                acknowledgement,
            })
        })
    }
}
fn fingerprint(op: &StaffGagOperation) -> Result<[u8; 32], Error> {
    if op.operation_id == [0; 16]
        || op.issuer_account == 0
        || op.issuer_account > i64::MAX as u64
        || op.lease.character_id == 0
        || op.lease.epoch < 0
        || !matches!(
            op.lease.state,
            OwnershipState::Offline | OwnershipState::Online
        )
        || op.snapshot.object_id != op.lease.character_id
        || !op.unix_seconds.is_finite()
        || op.unix_seconds < 0.
    {
        return Err(Error::Invalid("staff gag operation"));
    }
    super::saves::validate(std::slice::from_ref(&op.snapshot))?;
    let mut hash = Sha256::new();
    hash.update(b"BetterACE-staff-gag-v1");
    hash.update(op.issuer_account.to_le_bytes());
    hash.update(op.lease.character_id.to_le_bytes());
    hash.update(op.lease.epoch.to_le_bytes());
    hash.update(op.lease.state.as_str().as_bytes());
    hash.update([u8::from(op.enabled)]);
    hash.update(op.unix_seconds.to_bits().to_le_bytes());
    hash.update(op.snapshot.mutation_revision.to_le_bytes());
    hash.update(op.snapshot.expected_version.to_le_bytes());
    hash.update(&op.snapshot.bytes);
    Ok(hash.finalize().into())
}
fn validate_properties(op: &StaffGagOperation, player: &PlayerSaveV6) -> Result<(), Error> {
    let properties = &player.player.entity.state.properties;
    let active = properties
        .bools
        .iter()
        .find(|p| p.id == 111)
        .map(|p| p.value);
    let timestamp = properties
        .floats
        .iter()
        .find(|p| p.id == 112)
        .map(|p| p.value);
    let duration = properties
        .floats
        .iter()
        .find(|p| p.id == 161)
        .map(|p| p.value);
    if player.player.entity.mutation_revision != op.snapshot.mutation_revision
        || if op.enabled {
            active != Some(true) || timestamp != Some(op.unix_seconds) || duration != Some(300.)
        } else {
            active.is_some() || timestamp.is_some() || duration.is_some()
        }
    {
        return Err(Error::Invalid("staff gag property projection"));
    }
    Ok(())
}
fn validate_offline_change(mut before: PlayerSaveV6, mut after: PlayerSaveV6) -> Result<(), Error> {
    if before.player.entity.mutation_revision.checked_add(1)
        != Some(after.player.entity.mutation_revision)
    {
        return Err(Error::Invalid("staff offline revision"));
    }
    after.player.entity.mutation_revision = before.player.entity.mutation_revision;
    for player in [&mut before, &mut after] {
        player
            .player
            .entity
            .state
            .properties
            .bools
            .retain(|p| p.id != 111);
        player
            .player
            .entity
            .state
            .properties
            .floats
            .retain(|p| ![112, 161].contains(&p.id));
    }
    if before != after {
        return Err(Error::Invalid("staff offline mutation scope"));
    }
    Ok(())
}
