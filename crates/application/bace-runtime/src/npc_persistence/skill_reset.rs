//! UntrainSkill and NPC skill awards reuse the frozen skill mutation codec and the NPC stage journal.
use super::{NpcCheckpointBinding, PendingNpcStage, freeze_checkpoint, stage::stage_id};
use bace_gameplay_api::{NpcCompletion, NpcOperation, NpcRewardKind, ProgressionTarget};
use bace_persistence::{
    CharacterLease, NpcStageOperation, NpcWorkflowUpdate, OwnershipState, PlacementOperation,
    SaveSnapshot,
};
use bace_simulation::{NpcEffect, NpcSkillResetTicket, NpcSourceCheckpoint};
use bace_storage_codec::{PlayerSaveV6, SaveCodecError};
pub struct NpcSkillResetStageInput<'a> {
    pub binding: NpcCheckpointBinding,
    pub world_epoch: u64,
    pub workflow_version: i64,
    pub ticket: &'a NpcSkillResetTicket,
    pub committed_checkpoint: NpcSourceCheckpoint,
    pub player: &'a PlayerSaveV6,
    pub player_version: i64,
    pub lease: CharacterLease,
}
pub fn freeze_skill_reset_stage(
    input: NpcSkillResetStageInput<'_>,
) -> Result<PendingNpcStage, SaveCodecError> {
    let invalid = || SaveCodecError::Invalid("NPC skill reset stage binding");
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
        || !matches!(ticket.npc.effect,NpcEffect::Service(NpcOperation::Reward{kind,stat:Some(skill),..})
            if ticket.change.before.target==ProgressionTarget::Skill(skill)
            && matches!((kind,ticket.earned.is_some()),(NpcRewardKind::UntrainSkill,false)|(NpcRewardKind::SkillExperience|NpcRewardKind::SkillPoints|NpcRewardKind::LevelSkillExperience,true)))
        || input.player.player.entity.mutation_revision != ticket.before_revision
        || !input
            .committed_checkpoint
            .pending
            .iter()
            .any(|p| p.proposal == ticket.npc && p.adopted && p.completion == completion)
    {
        return Err(invalid());
    }
    let mut player = if ticket.earned.as_ref().is_some_and(|e| e.credited == 0) {
        if ticket.change.before != ticket.change.after
            || ticket.change.revision != ticket.before_revision
        {
            return Err(invalid());
        }
        input.player.clone()
    } else {
        crate::progression_saves::freeze_skill_change(
            input.player,
            ticket.change,
            ticket.before_revision,
        )
        .map_err(|_| invalid())?
    };
    if let Some(e) = &ticket.earned {
        let p = &input.player.player.entity.state.properties;
        let held = p
            .int64s
            .iter()
            .find(|p| p.id == 2)
            .and_then(|p| u64::try_from(p.value).ok());
        let credits = p
            .ints
            .iter()
            .find(|p| p.id == 24)
            .and_then(|p| u32::try_from(p.value).ok());
        if crate::native_player::restore_services(input.player)? != e.services.before
            || e.services.before_revision != ticket.before_revision
            || e.services.after_revision != ticket.change.revision
            || e.experience.before_revision != ticket.before_revision
            || e.experience.after_revision != ticket.change.revision
            || e.experience.before_available != ticket.change.available_experience
            || held != Some(e.experience.before_available)
            || credits != e.before_skill_credits
            || e.after_skill_credits != Some(ticket.change.available_skill_credits)
            || u64::from(ticket.change.after.experience_spent)
                .checked_sub(u64::from(ticket.change.before.experience_spent))
                != Some(e.credited)
            || e.services
                .after
                .total_experience
                .checked_sub(e.services.before.total_experience)
                != Some(e.credited)
        {
            return Err(invalid());
        }
        let contracts = crate::native_player::restore_contracts(input.player)?;
        crate::native_player::freeze_services(&mut player, &e.services.after, &contracts)?;
    }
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
                    mutation_revision: ticket.change.revision,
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
