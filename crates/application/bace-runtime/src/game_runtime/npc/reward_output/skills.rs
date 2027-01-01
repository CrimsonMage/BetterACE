//! ACE GrantXP (Emote, ShareType.None) precedes HandleActionRaiseSkill.
//! Stage counters until the entire private batch and public effects fit.
use super::*;
use bace_gameplay_api::{
    ProgressionChange,
    experience::{ExperienceEvent, ExperienceState},
};
use bace_replication::{
    LoginProjectionLimits,
    experience::{ExperienceBatch, project_experience},
};
use bace_simulation::NpcSkillResetTicket;
use bace_wire::PropertyValue as V;

pub(super) fn has_observers(ticket: &NpcSkillResetTicket) -> bool {
    ticket
        .earned
        .as_ref()
        .is_some_and(|e| e.services.after.level > e.services.before.level)
        || ticket.rank_effect.is_some_and(|r| r.reached_maximum)
}

pub(super) fn project(
    ticket: &NpcSkillResetTicket,
    replica: &mut crate::player_service::SessionReplication,
    limits: LoginProjectionLimits,
) -> Result<ExperienceBatch, String> {
    let e = ticket.earned.as_ref().ok_or("missing skill award XP")?;
    let bace_gameplay_api::ProgressionTarget::Skill(id) = ticket.change.after.target else {
        return Err("invalid skill reward".into());
    };
    let binding = replica.binding;
    if (ticket.change.before.ranks != ticket.change.after.ranks) != ticket.rank_effect.is_some() {
        return Err("missing authoritative skill rank projection".into());
    }
    let xp = ExperienceEvent {
        actor: ticket.actor,
        update_properties: true,
        before: ExperienceState {
            total: e.services.before.total_experience,
            available: e.experience.before_available,
            level: e.services.before.level,
            available_skill_credits: e.before_skill_credits.unwrap_or(0),
        },
        after: ExperienceState {
            total: e.services.after.total_experience,
            available: e.experience.after_available,
            level: e.services.after.level,
            available_skill_credits: e.after_skill_credits.unwrap_or(0),
        },
        maximum_level: ticket.maximum_level,
        next_credit_level: ticket.next_credit_level,
        available_luminance: None,
        quest_amount: None,
        vitals: ticket
            .vitals
            .iter()
            .map(|v| {
                (
                    match v.vital {
                        bace_entity::EntityVital::Health => 2,
                        bace_entity::EntityVital::Stamina => 4,
                        bace_entity::EntityVital::Mana => 6,
                    },
                    v.after,
                )
            })
            .collect(),
    };
    let mut properties = replica.properties.proposal_copy();
    let mut events = bace_replication::EventSequencer::new(binding, replica.events.next_sequence());
    let mut batch = project_experience(binding, &xp, &mut properties, limits.batch)
        .map_err(|e| format!("NPC skill XP projection: {e:?}"))?;
    if !matches!(
        ticket.npc.effect,
        NpcEffect::Service(NpcOperation::Reward {
            kind: NpcRewardKind::SkillPoints,
            ..
        })
    ) {
        let name = bace_replication::skill_name(id).ok_or("missing reward skill name")?;
        let mut text = String::from("You've earned ");
        let amount = e.credited.to_string();
        for (index, digit) in amount.chars().enumerate() {
            if index > 0 && (amount.len() - index).is_multiple_of(3) {
                text.push(',');
            }
            text.push(digit);
        }
        text.push_str(&format!(" experience in your {name} skill."));
        let bytes = bace_wire::ChatMessage::System {
            text: &text,
            chat_type: 0,
        }
        .encode()
        .map_err(|e| format!("NPC reward notice: {e:?}"))?;
        batch
            .owner
            .messages
            .insert(0, bace_replication::ReplicationMessage { queue: 9, bytes });
    }
    let mut steps = Vec::with_capacity(4);
    if let Some(patch) = &ticket.vitae {
        steps.push(P::PrivateProperty {
            property: 129,
            value: V::Int(patch.after.vitae_pool),
        });
        if patch.before_enchantments != patch.registry.entries() {
            steps.push(P::System {
                text: "Your experience has reduced your Vitae penalty!",
                chat_type: 7,
            });
        }
    }
    steps.push(P::PrivateProperty {
        property: 2,
        value: V::Int64(ticket.change.available_experience as i64),
    });
    steps.push(P::Skill(ticket.change.after));
    let spend = events
        .project_inventory_with_actor(
            binding,
            &steps,
            &mut BTreeMap::new(),
            Some(&mut properties),
            limits.objects,
            limits.batch,
        )
        .map_err(|e| format!("NPC skill projection: {e:?}"))?;
    batch.owner.messages.extend(spend.messages);
    let raised = ProgressionChange {
        before: ticket.change.before,
        after: ticket.change.after,
        revision: ticket.change.revision,
        available_experience: ticket.change.available_experience,
        rank_effect: ticket.rank_effect,
        follow_up_vital: None,
    };
    if let Some(rank) = bace_replication::project_rank_effect(ticket.actor.0, raised, limits.batch)
        .map_err(|e| format!("NPC skill rank projection: {e:?}"))?
    {
        batch.owner.messages.extend(rank.owner);
        batch.observers.extend(rank.observers);
    }
    let messages = &batch.owner.messages;
    if messages.len() > limits.batch.max_messages
        || messages
            .iter()
            .any(|m| m.bytes.len() > limits.batch.max_message_bytes)
        || messages.iter().map(|m| m.bytes.len()).sum::<usize>() > limits.batch.max_bytes
    {
        return Err("NPC skill reward batch exceeds limits".into());
    }
    replica.properties = properties;
    replica.events = events;
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_character::{
        CharacterServiceChange, CharacterServiceState, EarnedExperienceChange, ExperienceCredit,
        SkillTransitionChange,
    };
    use bace_gameplay_api::{
        CharacterBinding, ProgressionProjection, ProgressionTarget, RankEffect, SessionId,
        SkillAdvancement, TraitDetails,
    };
    use bace_replication::{EventSequencer, SequenceKind, Sequences};
    use bace_types::AccountId;

    #[test]
    fn npc_skill_award_preflights_private_sequences_and_public_scripts_in_ace_order() {
        let actor = EntityId(17);
        let binding = CharacterBinding {
            actor,
            account: AccountId(2),
            session: SessionId(1),
        };
        let mut replica = crate::player_service::SessionReplication {
            key: bace_session::SessionKey {
                id: 1,
                generation: 1,
            },
            binding,
            events: EventSequencer::new(binding, 42),
            properties: Sequences::new(24).unwrap(),
            item_properties: BTreeMap::new(),
            public_physics_state: None,
            vital_revisions: [None; 3],
        };
        let state = |level, total_experience| CharacterServiceState {
            level,
            total_experience,
            titles: vec![],
            enlightenment: 0,
            sanctuary: None,
            total_skill_credits: Some(5),
        };
        let skill = |ranks, experience_spent| ProgressionProjection {
            target: ProgressionTarget::Skill(6),
            experience_spent,
            ranks,
            advancement: SkillAdvancement::Trained,
            details: Some(TraitDetails::Skill {
                initial_level: 0,
                resistance_at_last_check: 0,
                last_used_time: 0.,
            }),
        };
        use bace_entity::EntityVital::{Health, Mana, Stamina};
        let mut ticket = NpcSkillResetTicket {
            actor,
            before_revision: 4,
            maximum_level: 3,
            next_credit_level: None,
            vitals: [Health, Stamina, Mana]
                .map(|vital| bace_entity::VitalMutation {
                    actor,
                    vital,
                    before: 2,
                    after: 10,
                })
                .to_vec(),
            vitae: None,
            rank_effect: Some(RankEffect {
                base: 102,
                reached_maximum: true,
            }),
            earned: Some(Box::new(EarnedExperienceChange {
                experience: ExperienceCredit {
                    before_revision: 4,
                    after_revision: 5,
                    before_available: 40,
                    after_available: 90,
                },
                services: CharacterServiceChange {
                    before_revision: 4,
                    after_revision: 5,
                    before: state(2, 250),
                    after: state(3, 300),
                },
                before_skill_credits: Some(4),
                after_skill_credits: Some(4),
                earned_skill_credits: 0,
                credited: 50,
            })),
            change: SkillTransitionChange {
                before: skill(1, 50),
                after: skill(2, 100),
                revision: 5,
                available_experience: 40,
                available_skill_credits: 4,
                augmentation_added: false,
            },
            npc: bace_simulation::NpcProposal {
                ticket: 1,
                context: bace_gameplay_api::NpcContext {
                    source: EntityId(8),
                    target: Some(actor),
                    operation: 1,
                },
                effect: NpcEffect::Service(NpcOperation::Reward {
                    kind: NpcRewardKind::SkillExperience,
                    stat: Some(6),
                    amount: 50,
                    percent: 0.,
                    minimum: 0,
                    maximum: 0,
                }),
            },
        };
        let limits = crate::game_runtime::entry::entry_limits(4096);
        let mut tight = limits;
        tight.batch.max_messages = 12;
        assert!(project(&ticket, &mut replica, tight).is_err());
        assert_eq!(
            replica.properties.current(SequenceKind::PropertyInt64, 2),
            255
        );
        assert_eq!(replica.properties.current(SequenceKind::Skill, 6), 255);
        let batch = project(&ticket, &mut replica, limits).unwrap();
        let messages = &batch.owner.messages;
        let word = |i: usize, offset: usize| {
            u32::from_le_bytes(messages[i].bytes[offset..offset + 4].try_into().unwrap())
        };
        // ACE GameMessageOpcode and Player_Xp.CheckForLevelUp, then HandleActionRaiseSkill.
        assert_eq!(
            (0..messages.len()).map(|i| word(i, 0)).collect::<Vec<_>>(),
            [
                0xf7e0, 0x2cf, 0x2cf, 0xf755, 0x2cd, 0x2e9, 0x2e9, 0x2e9, 0xf755, 0xf7e0, 0x2cd,
                0x2cf, 0x2dd, 0xf755, 0xf750, 0xf7e0,
            ]
        );
        assert_eq!([word(5, 5), word(6, 5), word(7, 5)], [2, 4, 6]);
        assert_eq!([word(5, 9), word(6, 9), word(7, 9)], [10; 3]);
        assert_eq!(
            [word(3, 8), word(8, 8), word(13, 8), word(14, 8)],
            [0x8d, 0x8a, 0x8d, 0x8b]
        );
        assert_eq!([word(2, 9), word(11, 9)], [90, 40]);
        assert_eq!([messages[2].bytes[4], messages[11].bytes[4]], [0, 1]);
        assert_eq!(
            batch.observers,
            [
                messages[3].clone(),
                messages[8].clone(),
                messages[13].clone()
            ]
        );
        assert_eq!(replica.events.next_sequence(), 42);
        ticket.change.after.ranks = 1;
        ticket.rank_effect = None;
        let level_only = project(&ticket, &mut replica, limits).unwrap();
        assert_eq!(level_only.observers.len(), 2);
        assert!(
            !level_only
                .owner
                .messages
                .iter()
                .any(|m| m.bytes.starts_with(&0xf750u32.to_le_bytes()))
        );
    }
}
