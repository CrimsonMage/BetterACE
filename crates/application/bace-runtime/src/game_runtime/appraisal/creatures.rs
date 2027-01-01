//! ACE 47edade3 Player.Examine and OnAppraisal. Visibility and session identity
//! are rechecked after the bounded owner reply, before either private send.
use super::*;
use bace_gameplay_api::{ActionContext, CharacterBinding};
use bace_simulation::CreatureAssessment;
use inventory::InventoryIngress as I;
#[derive(Clone, Copy)]
pub(super) struct PendingCreature {
    player: Option<CharacterBinding>,
    incarnation: Option<u64>,
}
impl GameRuntime {
    pub(super) fn appraisal_world_source(
        &self,
        target: EntityId,
    ) -> Option<&bace_content::WeenieV1> {
        self.npc
            .appraisal_source(target)
            .or_else(|| self.world.as_ref()?.regions.appraisal_source(target))
    }
    pub(super) fn begin_assessment(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
        target: EntityId,
        sequence: u32,
    ) -> Result<I, String> {
        if self.appraisal.pending.len() >= self.limits.messages {
            return Ok(I::Blocked);
        }
        let expected_player = self.players.replication(target).map(|r| r.binding);
        let assessment = PendingCreature {
            player: expected_player,
            incarnation: self.visibility.service.lock_incarnation(target),
        };
        let correlation = self.token()?;
        let context = ActionContext {
            actor: binding.actor,
            account: binding.account,
            session: binding.session,
            sequence,
        };
        match self.simulation.input().try_submit(Command::Appraise {
            context,
            target,
            expected_player,
            correlation,
        }) {
            Ok(()) => {
                self.appraisal.pending.insert(
                    correlation,
                    PendingAppraisal {
                        key,
                        binding,
                        target,
                        owner: binding,
                        assessment: Some(assessment),
                    },
                );
                self.appraisal.by_session.insert(key, correlation);
                Ok(I::Accepted)
            }
            Err(TrySendError::Full(_)) => Ok(I::Blocked),
            Err(TrySendError::Disconnected(_)) => {
                Err("IdentifyObject assessment simulation closed".into())
            }
        }
    }
    pub(super) fn complete_assessment(
        &mut self,
        p: &PendingAppraisal,
        expected: PendingCreature,
        outcome: ItemManaQueryOutcome,
    ) -> Result<(), String> {
        if p.target.0 == 0 {
            return Ok(());
        }
        let mut profile = AppraisalProfile::default();
        let visible = p.binding.actor == p.target || self.visibility.service.knows(p.key, p.target);
        if visible
            && expected.incarnation == self.visibility.service.lock_incarnation(p.target)
            && outcome.result.is_ok()
        {
            if let Some(player) = expected.player {
                if self.players.entered(p.target)
                    && let Some(replica) = self
                        .players
                        .replication(p.target)
                        .filter(|r| r.binding == player)
                    && let Some((saved, _, _)) = self.online_saves.baseline(p.target.0)
                    && let Some(live) = outcome.assessment
                {
                    let peer = replica.key;
                    if p.target == p.binding.actor {
                        profile = source_profile(&saved.player.entity.state);
                    }
                    // Never copy a peer's private character record. The live
                    // title book applies DisplayNumberCharacterTitles.
                    let (title, count) = self.progression.title_view(peer, saved)?;
                    overlay_titles(&mut profile, title, count);
                    overlay_creature(&mut profile, live);
                    if live.notify_failure {
                        let name = &self.sessions[&p.key]
                            .loading
                            .as_ref()
                            .ok_or("assessment sender detached")?
                            .loaded
                            .player
                            .player
                            .name;
                        let bytes = bace_wire::ChatMessage::System {
                            text: &format!("{name} tried and failed to assess you!"),
                            chat_type: 0x10,
                        }
                        .encode()
                        .map_err(|e| format!("assessment notice: {e:?}"))?;
                        self.network_output
                            .push_back(NetworkCommand::SendOrderedBatch {
                                key: peer,
                                messages: vec![(9, bytes)],
                            });
                    }
                }
            } else {
                if let Some(source) = self.appraisal_world_source(p.target) {
                    profile = source_profile(source);
                }
                if let Some(live) = outcome.assessment {
                    overlay_creature(&mut profile, live);
                }
            }
        }
        self.send_appraisal(p.key, p.binding, p.target, &profile)
    }
}
fn overlay_creature(profile: &mut AppraisalProfile, live: CreatureAssessment) {
    profile.success = live.success;
    profile.integers.retain(|(id, _)| *id != 5);
    profile.creature = Some(bace_wire::AppraisalCreature {
        health: live.health,
        maximum_health: live.maximum_health,
        attributes: live.attributes,
        attribute_mask: live.attribute_mask,
    });
}
