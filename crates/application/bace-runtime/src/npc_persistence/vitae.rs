//! NPC 48/90 commit one exact spell-666 edit jointly with the adopted source checkpoint.
use super::{NpcCheckpointBinding, PendingNpcStage, freeze_checkpoint, stage::stage_id};
use bace_gameplay_api::{NpcCompletion, NpcOperation, NpcRewardKind};
use bace_persistence::{
    CharacterLease, NpcStageOperation, NpcWorkflowUpdate, OwnershipState, PlacementOperation,
    SaveSnapshot,
};
use bace_simulation::{NpcEffect, NpcSourceCheckpoint, NpcVitaeTicket};
use bace_storage_codec::{PlayerSaveV6, SaveCodecError};
pub struct NpcVitaeStageInput<'a> {
    pub binding: NpcCheckpointBinding,
    pub world_epoch: u64,
    pub workflow_version: i64,
    pub ticket: &'a NpcVitaeTicket,
    pub committed_checkpoint: NpcSourceCheckpoint,
    pub player: &'a PlayerSaveV6,
    pub player_version: i64,
    pub lease: CharacterLease,
}
pub fn freeze_vitae_stage(
    input: NpcVitaeStageInput<'_>,
) -> Result<PendingNpcStage, SaveCodecError> {
    let invalid = || SaveCodecError::Invalid("NPC vitae stage binding");
    let ticket = input.ticket;
    let completion = NpcCompletion::Applied { post_delay: 0.0 };
    if input.binding.source != ticket.npc.context.source.0
        || input.world_epoch == 0
        || input.world_epoch > i64::MAX as u64
        || input.workflow_version < 0
        || input.workflow_version == i64::MAX
        || input.player_version < 1
        || input.player_version == i64::MAX
        || input.lease.character_id != ticket.actor.0
        || input.lease.epoch <= 0
        || input.lease.state != OwnershipState::Online
        || input.player.player.entity.object_id != ticket.actor.0
        || input.player.player.entity.mutation_revision != ticket.before_revision
        || ticket.npc.context.target != Some(ticket.actor)
        || !input
            .committed_checkpoint
            .pending
            .iter()
            .any(|p| p.proposal == ticket.npc && p.adopted && p.completion == completion)
    {
        return Err(invalid());
    }
    let mut player = input.player.clone();
    let state = crate::player_death_state::restore_player_death_state(&player)?;
    let patch = &ticket.registry;
    let prior = ticket
        .before_enchantments
        .iter()
        .map(crate::enchantment_saves::freeze_enchantment)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid())?;
    let changed = patch.before_revision() != patch.after_revision();
    let NpcEffect::Service(NpcOperation::Reward { kind, .. }) = ticket.npc.effect else {
        return Err(invalid());
    };
    if prior != player.enchantments
        || (state.death_level, state.vitae_pool) != (ticket.previous_level, ticket.previous_pool)
        || ticket.before_revision.checked_add(u64::from(changed)) != Some(ticket.after_revision)
        || patch.remove_after_seconds().is_some()
        || ticket
            .before_enchantments
            .iter()
            .filter(|e| e.spell != 666)
            .ne(patch.entries().iter().filter(|e| e.spell != 666))
    {
        return Err(invalid());
    }
    match (kind, ticket.penalty_level, patch.entry()) {
        (NpcRewardKind::Vitae, Some(level), Some(entry))
            if changed && entry.spell == 666 && (1..=275).contains(&level) =>
        {
            let ints = &mut player.player.entity.state.properties.ints;
            if ints.iter().find(|p| p.id == 25).map_or(1, |p| p.value) != level as i32 {
                return Err(invalid());
            }
            crate::game_inventory::set(ints, 139, level as i32);
            crate::game_inventory::set(ints, 129, 0);
        }
        (NpcRewardKind::RemoveVitae, None, None)
            if changed == ticket.before_enchantments.iter().any(|e| e.spell == 666) => {}
        _ => return Err(invalid()),
    }
    player.player.entity.mutation_revision = ticket.after_revision;
    player.enchantments = patch
        .entries()
        .iter()
        .map(crate::enchantment_saves::freeze_enchantment)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid())?;
    let checkpoint = freeze_checkpoint(
        input.binding,
        input.workflow_version as u64,
        input.committed_checkpoint,
    )?;
    let mut participants = vec![ticket.actor.0, ticket.npc.context.source.0];
    participants.sort_unstable();
    participants.dedup();
    Ok(PendingNpcStage::from_frozen_service(
        NpcStageOperation {
            inventory: PlacementOperation {
                operation_id: stage_id(input.binding, input.workflow_version as u64),
                snapshots: vec![SaveSnapshot {
                    object_id: ticket.actor.0,
                    mutation_revision: ticket.after_revision,
                    expected_version: input.player_version,
                    bytes: player.encode()?,
                }],
                participants,
                leases: vec![input.lease],
                changes: vec![],
                storage_views: vec![],
            },
            workflow: NpcWorkflowUpdate {
                invocation: input.binding.invocation,
                world_epoch: input.world_epoch,
                expected_version: input.workflow_version,
                checkpoint: checkpoint.encode()?,
            },
        },
        ticket.npc.clone(),
        completion,
    ))
}
