//! One accepted NPC award, after both durable commit and simulation adoption.
use super::*;
mod skills;
mod vitae;
use bace_replication::InventoryProjection as P;

pub(super) struct Delivery {
    pub binding: bace_gameplay_api::CharacterBinding,
    reward: Reward,
}

enum Reward {
    Contract(crate::game_runtime::contracts::Update),
    Skill(Box<bace_simulation::NpcSkillResetTicket>),
    Vitae(std::sync::Arc<bace_simulation::NpcVitaeTicket>),
    Title(u32),
    Spell(u16),
    Credit(Box<NpcEffect>),
}

impl Delivery {
    pub(super) fn prepare(work: &effects::Work) -> Result<Option<Self>, String> {
        let (actor, reward) = match &work.proposal.effect {
            NpcEffect::Service(NpcOperation::Reward {
                kind: NpcRewardKind::Vitae | NpcRewardKind::RemoveVitae,
                ..
            }) => {
                let effects::Owner::Vitae(ticket) = &work.owner else {
                    return Err("NPC vitae ticket missing".into());
                };
                if ticket.npc != work.proposal || work.proposal.context.target != Some(ticket.actor)
                {
                    return Err("NPC vitae proposal mismatch".into());
                }
                if ticket.before_revision == ticket.after_revision {
                    return Ok(None);
                }
                (ticket.actor, Reward::Vitae(ticket.clone()))
            }
            NpcEffect::Service(NpcOperation::Reward {
                kind:
                    NpcRewardKind::SkillExperience
                    | NpcRewardKind::SkillPoints
                    | NpcRewardKind::LevelSkillExperience,
                ..
            }) => {
                let effects::Owner::Skill(ticket) = &work.owner else {
                    return Err("NPC skill award ticket missing".into());
                };
                if ticket.npc != work.proposal || work.proposal.context.target != Some(ticket.actor)
                {
                    return Err("NPC skill award proposal mismatch".into());
                }
                if ticket
                    .earned
                    .as_ref()
                    .ok_or("missing skill award XP")?
                    .credited
                    == 0
                {
                    return Ok(None);
                }
                (ticket.actor, Reward::Skill(Box::new(ticket.clone())))
            }
            NpcEffect::Service(NpcOperation::Reward {
                kind: NpcRewardKind::TeachSpell,
                amount,
                ..
            }) => {
                let effects::Owner::Book(ticket) = &work.owner else {
                    return Err("NPC TeachSpell ticket missing".into());
                };
                if ticket.npc != work.proposal
                    || i64::from(ticket.spell) != *amount
                    || work.proposal.context.target != Some(ticket.actor)
                {
                    return Err("NPC TeachSpell proposal mismatch".into());
                }
                if ticket.before == ticket.after {
                    return Ok(None);
                }
                let spell = u16::try_from(ticket.spell)
                    .ok()
                    .filter(|s| *s != 0)
                    .ok_or("NPC TeachSpell invalid spell")?;
                (ticket.actor, Reward::Spell(spell))
            }
            NpcEffect::Contract { actor, change, .. } => {
                if change.before == change.after {
                    return Ok(None);
                }
                let (delete, larger, smaller) = if change.before.len() > change.after.len() {
                    (true, &change.before, &change.after)
                } else {
                    (false, &change.after, &change.before)
                };
                let changed = larger
                    .iter()
                    .find(|entry| {
                        smaller
                            .binary_search_by_key(&entry.id, |row| row.id)
                            .is_err()
                    })
                    .ok_or("NPC contract change lacks membership delta")?;
                (
                    *actor,
                    Reward::Contract(crate::game_runtime::contracts::Update::Membership {
                        id: changed.id,
                        delete,
                        display: changed.display,
                    }),
                )
            }
            NpcEffect::Quest {
                actor,
                aggregate: Some(_),
                change,
            } if change.before != change.after => (
                *actor,
                Reward::Contract(crate::game_runtime::contracts::Update::Quest(
                    change.name.clone(),
                )),
            ),
            NpcEffect::CharacterService { actor, change } => {
                let Some(&title) = change
                    .after
                    .titles
                    .iter()
                    .find(|id| change.before.titles.binary_search(id).is_err())
                else {
                    return Ok(None);
                };
                (*actor, Reward::Title(title))
            }
            NpcEffect::Luminance { actor, .. } | NpcEffect::Experience { actor, .. } => (
                *actor,
                Reward::Credit(Box::new(work.proposal.effect.clone())),
            ),
            NpcEffect::Property {
                actor,
                aggregate: Some(_),
                change,
            } if change.family == bace_entity::PropertyFamily::Int64
                && matches!(change.stat, 6 | 7) =>
            {
                (
                    *actor,
                    Reward::Credit(Box::new(work.proposal.effect.clone())),
                )
            }
            _ => return Ok(None),
        };
        let binding = work
            .snapshot
            .as_ref()
            .ok_or("NPC reward snapshot missing")?
            .0
            .binding();
        if actor != binding.actor {
            return Err("NPC reward recipient mismatch".into());
        }
        Ok(Some(Self { binding, reward }))
    }
}

pub(in crate::game_runtime) fn append_title(title: u32, steps: &mut Vec<P<'_>>) {
    // Pinned Player_Character.AddTitle leaves the current choice intact.
    steps.push(P::Simple(bace_wire::SimpleGameEvent::UpdateTitle(title)));
    steps.push(P::Social(bace_wire::SocialEvent::Transient(
        "You have been granted a new title.",
    )));
}

fn append_spell(spell: u16, steps: &mut Vec<P<'_>>) {
    // ACE 47edade3 EmoteManager.TeachSpell calls LearnSpellWithNetworking(id, false).
    steps.push(P::Magic(bace_wire::MagicEvent::UpdateSpell {
        spell,
        layer: 0,
    }));
    steps.push(P::Social(bace_wire::SocialEvent::Transient(
        "You have learned a new spell.",
    )));
}

impl GameRuntime {
    pub(super) fn poll_npc_reward(&mut self) -> Result<bool, String> {
        let Some(delivery) = self.npc.reward_output.as_ref() else {
            return Ok(true);
        };
        let binding = delivery.binding;
        // Level-up, character cap and skill cap can each emit one public script.
        let observer_room = self.observer_room(1, 3 * 16);
        let replica = self
            .players
            .replication(binding.actor)
            .filter(|r| r.binding == binding)
            .ok_or("NPC reward binding missing")?;
        if self
            .sessions
            .get(&replica.key)
            .is_none_or(|s| s.disconnected || s.terminated)
        {
            // The committed book and balances will be sent on the next login.
            self.npc.reward_output = None;
            return Ok(true);
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(false);
        }
        let mut text = String::new();
        let mut steps = Vec::with_capacity(2);
        let vitae_wire;
        let mut skill_batch = None;
        let limits = super::super::entry::entry_limits(self.limits.message_bytes);
        match &delivery.reward {
            Reward::Contract(update) => {
                let (saved, _, _) = self
                    .online_saves
                    .baseline(binding.actor.0)
                    .ok_or("NPC contract actor unavailable")?;
                let events = self.assets.contract_catalog.updates(
                    saved,
                    update,
                    crate::game_runtime::contracts::now(self.clock, self.last_elapsed)?,
                )?;
                if events.is_empty() {
                    self.npc.reward_output = None;
                    return Ok(true);
                }
                steps.extend(events.into_iter().map(P::Contract));
            }
            Reward::Vitae(ticket) => {
                vitae_wire = vitae::project(self.sessions.get(&replica.key), &self.assets, ticket)?;
                vitae::append(ticket, vitae_wire.as_ref(), &mut steps)?;
            }
            Reward::Skill(ticket) => {
                if !observer_room && skills::has_observers(ticket) {
                    return Ok(false);
                }
                skill_batch = Some(skills::project(ticket, replica, limits)?);
            }
            Reward::Spell(spell) => append_spell(*spell, &mut steps),
            Reward::Title(title) => append_title(*title, &mut steps),
            Reward::Credit(effect) => rewards::append_reward(effect, &mut text, &mut steps)?,
        }
        let mut observers = Vec::new();
        let batch = if let Some(skill) = skill_batch {
            observers = skill.observers;
            skill.owner
        } else {
            replica
                .events
                .project_inventory_with_actor(
                    binding,
                    &steps,
                    &mut replica.item_properties,
                    Some(&mut replica.properties),
                    limits.objects,
                    limits.batch,
                )
                .map_err(|e| format!("NPC reward projection: {e:?}"))?
        };
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key: replica.key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|m| (m.queue, m.bytes))
                    .collect(),
            });
        if !observers.is_empty() {
            self.retain_observer_messages(vec![(binding.actor, observers)])?;
        }
        self.npc.reward_output = None;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_gameplay_api::{CharacterBinding, SessionId};
    use bace_types::AccountId;

    #[test]
    fn taught_spell_sends_private_update_and_transient_without_scroll_effects() {
        let binding = CharacterBinding {
            actor: EntityId(17),
            account: AccountId(1),
            session: SessionId(7),
        };
        let mut events = bace_replication::EventSequencer::new(binding, 42);
        let limits = crate::game_runtime::entry::entry_limits(4096);
        let mut steps = vec![];
        append_spell(20, &mut steps);
        let batch = events
            .project_inventory(
                binding,
                &steps,
                &mut BTreeMap::new(),
                limits.objects,
                limits.batch,
            )
            .unwrap();
        assert_eq!(batch.messages.len(), 2);
        assert!(batch.messages.iter().all(|m| m.queue == 9));
        // Same GameEventMagicUpdateSpell golden as bace-replication staff_spellbook.csv.
        assert_eq!(
            &batch.messages[0].bytes,
            &[
                0xb0, 0xf7, 0, 0, 17, 0, 0, 0, 42, 0, 0, 0, 0xc1, 2, 0, 0, 20, 0, 0, 0
            ]
        );
        let notice = &batch.messages[1].bytes;
        assert_eq!(&notice[8..18], &[43, 0, 0, 0, 0xeb, 2, 0, 0, 29, 0]);
        assert_eq!(&notice[18..47], b"You have learned a new spell.");
    }

    #[test]
    fn new_title_update_precedes_notice_and_retries_without_spending_sequences() {
        let binding = CharacterBinding {
            actor: EntityId(0x5000_0001),
            account: AccountId(1),
            session: SessionId(7),
        };
        let mut events = bace_replication::EventSequencer::new(binding, 7);
        let limits = crate::game_runtime::entry::entry_limits(4096);
        let mut steps = vec![];
        append_title(889, &mut steps);
        let project = |events: &mut bace_replication::EventSequencer, max_messages| {
            events.project_inventory(
                binding,
                &steps,
                &mut BTreeMap::new(),
                limits.objects,
                bace_replication::BatchLimits {
                    max_messages,
                    ..limits.batch
                },
            )
        };
        assert!(project(&mut events, 1).is_err());
        assert_eq!(events.next_sequence(), 7);
        let batch = project(&mut events, 2).unwrap();
        assert_eq!(events.next_sequence(), 9);
        assert_eq!(batch.messages.len(), 2);
        assert!(batch.messages.iter().all(|m| m.queue == 9));
        assert_eq!(
            &batch.messages[0].bytes[8..],
            &[7, 0, 0, 0, 0x2b, 0, 0, 0, 0x79, 3, 0, 0, 0, 0, 0, 0]
        );
        // GameEventCommunicationTransientString uses a String16L.
        let notice = &batch.messages[1].bytes;
        assert_eq!(&notice[8..18], &[8, 0, 0, 0, 0xeb, 2, 0, 0, 34, 0]);
        assert_eq!(&notice[18..52], b"You have been granted a new title.");
    }
}
