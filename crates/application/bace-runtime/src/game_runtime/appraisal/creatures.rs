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
            item_owner: None,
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
        unix_millis: u64,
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
                    overlay_player(&mut profile, &saved.player.entity.state, live);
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
                    item_metadata::apply(&mut profile, source, unix_millis);
                    let spells = self.sessions[&p.key]
                        .loading
                        .as_ref()
                        .and_then(|l| l.spell_table.as_deref());
                    overlay_scroll(&mut profile, source, spells);
                }
                if let Some(live) = outcome.assessment {
                    overlay_creature(&mut profile, live);
                }
            }
        }
        self.send_appraisal(p.key, p.binding, p.target, &profile)
    }
}
// ACE 47edade3 AppraiseInfo.BuildProperties, lines 360–374. The subject's
// options apply on self examination too. Do not restore a stale private field
// from the character's entry snapshot after the current display bit was cleared.
fn overlay_player(
    profile: &mut AppraisalProfile,
    source: &bace_content::WeenieV1,
    live: CreatureAssessment,
) {
    profile
        .integers
        .retain(|(id, _)| !matches!(*id, 43 | 125 | 181 | 192));
    profile.strings.retain(|(id, _)| *id != 43);
    if let Some(level) = live.level {
        set_int(&mut profile.integers, 25, level);
    }
    if let Some(age) = live.age {
        set_int(&mut profile.integers, 125, age);
    }
    if let Some(deaths) = live.deaths {
        set_int(&mut profile.integers, 43, deaths);
    }
    if live.display_saved & 2 != 0
        && let Some(value) = string(source, 43)
    {
        set_string(&mut profile.strings, 43, value.to_owned());
    }
    for (bit, id) in [(4, 181), (8, 192)] {
        if live.display_saved & bit != 0
            && let Some(value) = int(source, id)
        {
            set_int(&mut profile.integers, id as u16, value);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use bace_content::{Property, WeenieV1};

    fn assessment() -> CreatureAssessment {
        CreatureAssessment {
            success: true,
            health: 55,
            maximum_health: 60,
            attributes: Some([10, 30, 30, 40, 50, 60, 7, 10, 55, 84]),
            attribute_mask: Some((0x1c2, 0x142)),
            notify_failure: false,
            level: Some(28),
            age: None,
            deaths: None,
            display_saved: 0,
        }
    }

    #[test]
    fn ace_creature_profile_writes_vital_colors_in_the_high_mask_byte() {
        // ACE 47edade3 CreatureProfile.Write, AttributeMaskHelper. Green
        // Endurance/Health/Mana, red Stamina. Both masks are UInt16.
        let mut profile = AppraisalProfile::default();
        overlay_creature(&mut profile, assessment());
        let bytes = profile
            .encode(
                1,
                2,
                3,
                AppraisalLimits {
                    table_entries: 32,
                    string_bytes: 128,
                    message_bytes: 512,
                },
            )
            .unwrap();
        assert_eq!(&bytes[20..32], &[0, 1, 0, 0, 1, 0, 0, 0, 9, 0, 0, 0]);
        assert_eq!(&bytes[80..], &[0xc2, 1, 0x42, 1]);
    }

    #[test]
    fn ace_display_options_filter_self_and_only_copy_public_fields_for_peers() {
        // ACE AppraiseInfo.cs 360–374. PropertyInt and PropertyString share
        // ID 43 but use different display bits.
        let mut source = WeenieV1 {
            schema_version: 1,
            weenie_id: 123,
            class_name: "assessment".into(),
            weenie_type: 10,
            last_modified: None,
            properties: Default::default(),
        };
        source.properties.ints.extend([
            Property { id: 25, value: 3 },
            Property { id: 43, value: 40 },
            Property {
                id: 125,
                value: 400,
            },
            Property { id: 181, value: 72 },
            Property { id: 192, value: 11 },
        ]);
        source.properties.strings.extend([
            Property {
                id: 43,
                value: "birth date".into(),
            },
            Property {
                id: 16,
                value: "private".into(),
            },
        ]);
        let mut own = source_profile(&source);
        overlay_player(&mut own, &source, assessment());
        assert_eq!(own.integers, [(25, 28)]);
        assert!(!own.strings.iter().any(|(key, _)| *key == 43));

        let mut peer = AppraisalProfile::default();
        let mut view = assessment();
        view.age = Some(512);
        view.deaths = Some(41);
        view.display_saved = 4;
        overlay_player(&mut peer, &source, view);
        assert_eq!(peer.integers, [(25, 28), (125, 512), (43, 41), (181, 72)]);
        assert!(peer.strings.is_empty());

        view.display_saved = 10;
        view.age = None;
        view.deaths = None;
        overlay_player(&mut peer, &source, view);
        assert_eq!(peer.integers, [(25, 28), (192, 11)]);
        assert_eq!(peer.strings, [(43, "birth date".into())]);
    }
}
