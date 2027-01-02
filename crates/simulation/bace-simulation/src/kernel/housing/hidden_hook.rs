//! Pinned Hook.CheckUseRequirements and Hooker.CheckUseRequirements.
//! Hidden activation never opens the underlying container for withdrawal.
use super::*;
use crate::{HousingDecision, HousingInteraction, HousingRegistration};
use bace_gameplay_api::{CastOrigin, CastRequest, HousingRejection as E};

// Hook.CheckUseRequirements redirects to the mounted object. Books inherit
// the ordinary item requirements. Only Hooker adds House.HasPermission.
pub(super) fn mounted_access(
    registration: &HousingRegistration,
    binding: bace_gameplay_api::CharacterBinding,
    kind: u32,
    monarch: Option<EntityId>,
) -> bool {
    let state = &registration.state;
    !state.hooks_visible
        && state.owner.is_some()
        && (kind == 8
            || kind == 64
                && (registration.owner_account == Some(binding.account.0)
                    || state.permits(binding.actor, false)
                    || monarch.is_some_and(|id| state.permits_allegiance(id, false))))
}

// ACE EmoteManager.ExecuteEmote uses the activating player as the target.
// Branches must stand alone. Selecting one branch may never publish the
// visible prefix of a program with unsupported side effects.
#[derive(Clone, Copy)]
enum Inquiry<'a> {
    Quest(&'a str),
    Specialized(u32),
}

// Authored Fireworks and Snowmaker: the timer gates a cosmetic motion.
// It must be the same quest that was just checked. Never accept a stamp
// alongside spells, teaching, rewards or any additional mutation.
fn cosmetic_timer(
    category: u32,
    quest: Option<&str>,
    actions: &[bace_content::EmoteAction],
) -> bool {
    let [text, stamp, motion] = actions else {
        return false;
    };
    category == 13
        && text.r#type == 18
        && stamp.r#type == 22
        && motion.r#type == 5
        && actions.iter().all(|a| a.delay == 0.)
        && quest.is_some_and(|name| {
            stamp
                .message
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(name))
        })
}

fn select(
    source: &bace_content::WeenieV1,
    mut draw: impl FnMut() -> Result<f64, E>,
    inquire: impl Fn(Inquiry<'_>) -> Result<bool, E>,
) -> Result<usize, E> {
    use bace_emotes::{NativeProgram, NativeTrigger};
    let program = NativeProgram::prepare(source.properties.emotes.clone(), Default::default())
        .map_err(|_| E::Requirements)?;
    let mut trigger = NativeTrigger {
        category: 7,
        ..Default::default()
    };
    for _ in 0..8 {
        let i = program
            .select(&trigger, Some(draw()?))
            .map_err(|_| E::Requirements)?
            .ok_or(E::Requirements)?;
        let actions = &source.properties.emotes[i].actions;
        if let [a] = actions.as_slice()
            && matches!(a.r#type, 21 | 46 | 67)
            && a.delay == 0.
        {
            let name = a
                .message
                .as_deref()
                .filter(|name| !name.is_empty() && name.len() <= 256)
                .ok_or(E::Requirements)?;
            trigger.category = match a.r#type {
                21 => {
                    if inquire(Inquiry::Quest(name))? {
                        12
                    } else {
                        13
                    }
                }
                46 => {
                    let skill = a
                        .stat
                        .and_then(|id| u32::try_from(id).ok())
                        .filter(|id| *id != 0)
                        .ok_or(E::Requirements)?;
                    if inquire(Inquiry::Specialized(skill))? {
                        22
                    } else {
                        23
                    }
                }
                _ => 32,
            };
            trigger.quest = Some(name.to_owned());
            continue;
        }
        if actions.is_empty()
            || actions.len() > 16
            || actions.iter().any(|a| {
                !(0.0..=2.).contains(&a.delay)
                    || match a.r#type {
                        5 => a.motion.is_none(),
                        // Doorbell, Head of the Homunculus and Font of the
                        // Empty Soul. Never project arbitrary locomotion.
                        52 => {
                            a.extent != 1.
                                || !matches!(
                                    a.motion,
                                    Some(0x1300_0084 | 0x1300_0083 | 0x4100_0003)
                                )
                        }
                        9 => a.sound.is_none(),
                        13 | 18 => a.message.as_ref().is_none_or(|m| m.len() > 1024),
                        19 => a.spell_id.is_none() || a.delay != 0.,
                        22 => !cosmetic_timer(trigger.category, trigger.quest.as_deref(), actions),
                        _ => true,
                    }
            })
            || actions.iter().filter(|a| a.r#type == 19).count() > 1
            || actions
                .iter()
                .position(|a| a.r#type == 19)
                .is_some_and(|index| actions[..index].iter().any(|a| a.delay != 0.))
        {
            return Err(E::Requirements);
        }
        return Ok(i);
    }
    Err(E::Capacity)
}

impl Kernel {
    pub(super) fn activate_hidden_hook(
        &mut self,
        context: ActionContext,
        registration: &HousingRegistration,
        revision: u64,
        interaction: &HousingInteraction,
        event: u64,
    ) -> Result<HousingDecision, E> {
        let HousingInteraction::HiddenHook {
            hook,
            item,
            revision: item_revision,
            source,
            requirements,
            mansion,
            spells,
        } = interaction
        else {
            return Err(E::Requirements);
        };
        let state = &registration.state;
        let block = ((hook.id.0 >> 12) & 0xffff) as u16;
        if !matches!(hook.kind, HouseContainerKind::Hook { .. })
            || hook.house != state.house
            || state.hooks_visible
            || state.owner.is_none()
            || registration.owner_account.is_none()
            || !self.housing.matches_generation(state.house, state.generation, registration.owner_account)
            || self.region_content_heads.get(&block).is_none_or(|(_,r,_)| *r != revision)
            || self.inventory.item(hook.id).is_none_or(|i| i.template != hook.template)
            || self.inventory.item(*item).is_none_or(|i| {
                i.revision != *item_revision
                    || i.template != source.weenie_id
                    || !matches!(i.place, bace_inventory::ItemPlace::Contained {container,equipped:0,..} if container == hook.id)
            })
        {
            return Err(E::StaleView);
        }
        if self.housing.reserved(state.house)
            || self.inventory.reserved(hook.id)
            || self.inventory.reserved(*item)
            || self.inventory.reserved(context.actor)
            || self.characters.reserved(context.actor)
            || self.world.is_in_portal_transit(context.actor)
        {
            return Err(E::DurabilityPending);
        }
        self.authorize_world_use(context, hook.id, f64::from(hook.use_radius_mm) / 1000.)
            .map_err(|_| E::OutOfRange)?;
        state.validate()?;
        // ACE Hook.CheckUseRequirements applies this before redirecting use.
        // A Hooker by itself is an ordinary object and has no such gate.
        if self
            .social_presence(context.actor)
            .is_some_and(|p| p.olthoi)
        {
            return Err(E::Olthoi);
        }
        let monarch = self.allegiance_relation(context.actor).map(|a| a.monarch);
        let binding = bace_gameplay_api::CharacterBinding {
            actor: context.actor,
            account: context.account,
            session: context.session,
        };
        if !mounted_access(registration, binding, source.weenie_type, monarch) {
            return Err(E::AccessDenied);
        }
        self.check_inventory_item_activation(context.actor, requirements)
            .map_err(|_| E::Requirements)?;
        if source.weenie_type == 8 {
            return Ok(HousingDecision::HiddenHook {
                index: None,
                target_style: None,
                cast: None,
                quest_stamped: false,
            });
        }
        if !*mansion
            && source
                .properties
                .ints
                .iter()
                .any(|p| p.id == 197 && matches!(p.value, 4 | 32))
        {
            return Err(E::AccessDenied);
        }
        // The hook is the caster. Its server event must increase across
        // different visitors, independent of their GUIDs and action counters.
        let mut stream = self
            .combat
            .healing_stream(event)
            .map_err(|_| E::Requirements)?
            .fork(b"hook-use", u64::from(hook.id.0))
            .map_err(|_| E::Requirements)?;
        let selected = select(
            source,
            || Ok((stream.next_u64().map_err(|_| E::Capacity)? >> 11) as f64 / (1_u64 << 53) as f64),
            |inquiry| match inquiry {
                // HasQuest && !CanSolve, including the active cooldown window.
                Inquiry::Quest(name) => self
                    .npcs
                    .portal_quest_allowed(context.actor, name, self.tick)
                    .map_err(|_| E::Requirements),
                Inquiry::Specialized(skill) => {
                    let skills = self
                        .combat
                        .skills
                        .get(&context.actor)
                        .ok_or(E::Requirements)?;
                    Ok(skills.skill(skill).advancement
                        == bace_gameplay_api::SkillAdvancement::Specialized)
                }
            },
        )?;
        let actions = &source.properties.emotes[selected].actions;
        // ACE Entity/Motion.cs takes the target's current stance and falls
        // back to NonCombat only when it has no current motion state.
        let target_style = if actions.iter().any(|a| a.r#type == 52) {
            Some(
                self.world
                    .body(context.actor)
                    .map_err(|_| E::Requirements)?
                    .prepared_locomotion_style()
                    .unwrap_or(0x8000_003d),
            )
        } else {
            None
        };
        let cast = actions
            .iter()
            .find(|a| a.r#type == 19)
            .and_then(|a| a.spell_id)
            .map(|id| (hook.id, id as u32));
        if let Some((_, spell)) = cast {
            let definition = spells
                .iter()
                .find(|d| d.spell.spell.id == spell)
                .ok_or(E::Requirements)?;
            let rejected = |stage, cause| {
                Ok(HousingDecision::HiddenCastRejected {
                    spell,
                    stage,
                    cause,
                })
            };
            if let Err(error) = self
                .magic
                .register_instant_definition(definition.clone(), vec![])
            {
                return rejected("definition", error);
            }
            if self.characters.reserved(hook.id)
                || self.housing.reserved(hook.id)
                || self.housing.hook_caster.is_some()
                || self.magic.has_object_caster(hook.id)
                || !self.magic.can_retire_npc(hook.id)
            {
                return Err(E::DurabilityPending);
            }
            self.magic
                .refresh_item_targets(&self.inventory, Some(context.actor));
            self.magic
                .claim_emote_outcome(hook.id, event)
                .map_err(|_| E::Capacity)?;
            if let Err(error) = self.prepare_instant_object_caster(hook.id, source) {
                self.magic.release_emote_outcome(hook.id, event);
                return rejected("caster", error);
            }
            self.housing.hook_caster = Some((event, hook.id));
            if let Err(error) = self.magic.apply_scoped_source(
                CastOrigin::Emote {
                    actor: hook.id,
                    event,
                    instant: true,
                },
                CastRequest::Targeted {
                    target: context.actor,
                    spell,
                },
                None,
                &mut self.world,
                self.tick as f64 / 30.0,
                &self.combat,
                &self.fellowships,
                Some((&self.characters, self.tick)),
                Some(context.actor),
            ) {
                self.magic.release_emote_outcome(hook.id, event);
                return rejected("admission", error);
            }
        }
        let stamp = actions.iter().find(|a| a.r#type == 22);
        if let Some(action) = stamp {
            let name = action.message.as_deref().ok_or(E::Requirements)?;
            let (_, definition) = self
                .npcs
                .portal_gem_quest(context.actor, name)
                .ok_or(E::Requirements)?;
            if definition.maximum_solves != -1 || definition.minimum_delta_seconds != 90 {
                return Err(E::Requirements);
            }
            // Share the single-owner quest timer and the player's bounded
            // snapshot delta with ordinary timed chest activations.
            let change = self
                .npcs
                .chest_quest(context.actor, name, self.tick)
                .map_err(|_| E::Requirements)?
                .map_err(|_| E::Requirements)?;
            if !self
                .characters
                .touch_auxiliary(context.actor)
                .map_err(|_| E::Capacity)?
            {
                return Err(E::DurabilityPending);
            }
            self.npcs.apply_chest_quest(context.actor, change);
        }
        Ok(HousingDecision::HiddenHook {
            index: Some(selected),
            target_style,
            cast,
            quest_stamped: stamp.is_some(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_content::{Emote, EmoteAction, WeenieV1};
    #[test]
    fn hidden_hook_uses_authored_probability_and_rejects_partial_quest_scripts() {
        let action = |sound| EmoteAction {
            r#type: 9,
            sound: Some(sound),
            ..Default::default()
        };
        let mut source = WeenieV1 {
            schema_version: 1,
            weenie_id: 500,
            class_name: "hook".into(),
            weenie_type: 64,
            last_modified: None,
            properties: Default::default(),
        };
        source.properties.emotes = vec![
            Emote {
                category: 7,
                probability: 0.5,
                actions: vec![action(1)],
                ..Default::default()
            },
            Emote {
                category: 7,
                probability: 1.,
                actions: vec![action(2)],
                ..Default::default()
            },
        ];
        assert_eq!(
            select(&source, || Ok(0.49), |_| Err(E::Requirements)),
            Ok(0)
        );
        assert_eq!(select(&source, || Ok(0.5), |_| Err(E::Requirements)), Ok(1));
        source.properties.emotes[0].actions.push(EmoteAction {
            r#type: 21,
            ..Default::default()
        });
        assert!(select(&source, || Ok(0.), |_| Err(E::Requirements)).is_err());
    }

    fn branch(category: i32, quest: Option<&str>, actions: Vec<EmoteAction>) -> Emote {
        Emote {
            category,
            quest: quest.map(str::to_owned),
            actions,
            probability: 1.,
            ..Default::default()
        }
    }

    fn action(kind: u32, name: &str) -> EmoteAction {
        EmoteAction {
            r#type: kind,
            message: Some(name.into()),
            ..Default::default()
        }
    }

    fn hook(sets: Vec<Emote>) -> WeenieV1 {
        let mut source = WeenieV1 {
            schema_version: 1,
            weenie_id: 500,
            class_name: "hook".into(),
            weenie_type: 64,
            last_modified: None,
            properties: Default::default(),
        };
        source.properties.emotes = sets;
        source
    }

    // World Database v0.9.295, WCID 51422. No flag bypasses the skill check.
    // A flagged character must also specialize in Life Magic (33).
    #[test]
    fn hidden_hook_virindi_cage_inquires_quest_then_skill_before_casting() {
        let flag = "JTMCanUseCage_0613";
        let skill = "LifeMagicSpec";
        let mut test = action(46, skill);
        test.stat = Some(33);
        let mut source = hook(vec![
            branch(7, None, vec![action(21, flag)]),
            branch(12, Some(flag), vec![test]),
            branch(13, Some(flag), vec![action(18, "shock")]),
            branch(
                22,
                Some(skill),
                vec![EmoteAction {
                    r#type: 19,
                    spell_id: Some(6146),
                    ..Default::default()
                }],
            ),
            branch(23, Some(skill), vec![action(18, "shock")]),
        ]);
        for (has_flag, specialized, result) in [(false, true, 2), (true, false, 4), (true, true, 3)]
        {
            let selected = select(
                &source,
                || Ok(0.5),
                |test| match test {
                    Inquiry::Quest(name) if name == flag => Ok(has_flag),
                    Inquiry::Specialized(33) if has_flag => Ok(specialized),
                    _ => Err(E::Requirements),
                },
            );
            assert_eq!(selected, Ok(result));
        }
        source.properties.emotes[1].actions[0].stat = Some(-1);
        assert_eq!(
            select(&source, || Ok(0.), |_| Ok(true)),
            Err(E::Requirements)
        );
    }

    #[test]
    fn hidden_hook_cosmetic_timer_rejects_cross_quest_stamps_and_partial_spell_sets() {
        let timer = "FireworksUsed0105";
        let mut source = hook(vec![
            branch(7, None, vec![action(21, timer)]),
            branch(12, Some(timer), vec![action(18, "cooldown")]),
            branch(
                13,
                Some(timer),
                vec![
                    action(18, "fireworks"),
                    action(22, timer),
                    EmoteAction {
                        r#type: 5,
                        motion: Some(0x1000_0051),
                        ..Default::default()
                    },
                ],
            ),
        ]);
        let ready = |item: &WeenieV1| select(item, || Ok(0.), |_| Ok(false));
        assert_eq!(ready(&source), Ok(2));
        assert_eq!(select(&source, || Ok(0.), |_| Ok(true)), Ok(1));
        source.properties.emotes[2].actions[1] = action(22, "OtherFlag");
        assert_eq!(ready(&source), Err(E::Requirements));
        source.properties.emotes[2].actions[1] = action(22, timer);
        let cast = EmoteAction {
            r#type: 19,
            spell_id: Some(4025),
            ..Default::default()
        };
        source.properties.emotes[2].actions.push(cast.clone());
        assert_eq!(ready(&source), Err(E::Requirements));
        source.properties.emotes[2].actions = vec![cast.clone(), cast.clone()];
        assert_eq!(ready(&source), Err(E::Requirements));
        let mut delayed_text = action(18, "delay");
        delayed_text.delay = 0.5;
        source.properties.emotes[2].actions = vec![delayed_text, cast];
        assert_eq!(ready(&source), Err(E::Requirements));
    }

    #[test]
    fn hidden_hook_bounds_goto_loops_and_blocks_forced_locomotion() {
        let mut source = hook(vec![
            branch(7, None, vec![action(67, "repeat")]),
            branch(32, Some("repeat"), vec![action(67, "repeat")]),
        ]);
        let choose = |item: &WeenieV1| select(item, || Ok(0.), |_| Err(E::Requirements));
        assert_eq!(choose(&source), Err(E::Capacity));
        source.properties.emotes[1].actions = vec![EmoteAction {
            r#type: 52,
            extent: 1.,
            motion: Some(0x4500_0006),
            ..Default::default()
        }];
        assert_eq!(choose(&source), Err(E::Requirements));
        source.properties.emotes[1].actions[0].motion = Some(0x1300_0084);
        assert_eq!(choose(&source), Ok(1));
    }
}
