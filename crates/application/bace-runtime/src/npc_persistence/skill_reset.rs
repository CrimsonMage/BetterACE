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
        || ticket.npc.context.target != Some(ticket.actor)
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
    freeze_skill_effects(input.player, &mut player, ticket)?;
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

fn freeze_skill_effects(
    before: &PlayerSaveV6,
    player: &mut PlayerSaveV6,
    ticket: &NpcSkillResetTicket,
) -> Result<(), SaveCodecError> {
    use bace_entity::EntityVital::{Health, Mana, Stamina};
    let invalid = || SaveCodecError::Invalid("NPC skill reward effects");
    let award = ticket.earned.as_ref().filter(|e| e.credited > 0);
    if award.is_some_and(|e| e.services.after.level > e.services.before.level) {
        if ticket
            .vitals
            .iter()
            .map(|v| v.vital)
            .ne([Health, Stamina, Mana])
        {
            return Err(invalid());
        }
        for &vital in &ticket.vitals {
            if vital.before > vital.after || vital.after == 0 {
                return Err(invalid());
            }
            crate::portal_saves::apply_vital(player, vital)?;
        }
    } else if !ticket.vitals.is_empty() {
        return Err(invalid());
    }
    let Some(patch) = &ticket.vitae else {
        if award.is_some()
            && before
                .enchantments
                .iter()
                .any(|e| e.spell_id == 666 && e.stat_mod_value < 1.)
        {
            return Err(invalid());
        }
        return Ok(());
    };
    let earned = award.ok_or_else(invalid)?;
    let death = crate::player_death_state::restore_player_death_state(before)?;
    let mut expected = patch.before_enchantments.clone();
    let entry = expected
        .iter_mut()
        .find(|e| e.spell == 666 && e.spec.value < 1.)
        .ok_or_else(invalid)?;
    // Revalidate the immutable supplement against the exact credited amount.
    let delta = bace_character::vitae_experience(
        entry.spec.value,
        death.vitae_pool,
        death.death_level,
        earned.credited,
    )
    .map_err(|_| invalid())?;
    entry.spec.value = delta.after_value;
    let freeze = |entries: &[bace_magic::EnchantmentEntry]| {
        entries
            .iter()
            .map(crate::enchantment_saves::freeze_enchantment)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| invalid())
    };
    let mut after = death.clone();
    after.vitae_pool = delta.after_pool;
    if patch.actor != ticket.actor
        || patch.before != death
        || patch.after != after
        || before.enchantments != freeze(&patch.before_enchantments)?
        || patch.registry.entries() != expected
        || patch.registry.remove_after_seconds() != delta.remove_after_seconds
    {
        return Err(invalid());
    }
    crate::player_death_state::freeze_player_death_state(player, &after)?;
    player.enchantments = freeze(&expected)?;
    Ok(())
}
