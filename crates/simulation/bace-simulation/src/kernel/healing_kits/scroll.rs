//! ACE 47edade3 Scroll.ActOnUse. The scroll grants knowledge, never a cast.
//! Defer both the live caster and UI mutation until the joint item/player receipt.
use super::*;

impl PreparedHealingKit {
    pub(super) fn scroll(&self) -> Option<&PreparedScroll> {
        self.consumable.as_ref()?.scroll.as_deref()
    }
}

impl Kernel {
    pub(super) fn begin_reading(
        &mut self,
        actor: EntityId,
        profile: &PreparedHealingKit,
        motion: Arc<PreparedMotionChain>,
        token: &mut MotionToken,
    ) -> Result<(), E> {
        let scroll = profile.scroll().ok_or(E::Content)?;
        let source = motion.source_transition().ok_or(E::Content)?;
        if profile.vital.is_some()
            || profile.unlimited_use
            || profile
                .consumable
                .as_ref()
                .is_some_and(|item| item.spell.is_some())
            || scroll.spell == 0
            || scroll.name.is_empty()
            || scroll.name.len() > 1024
            || source.before.style != 0x8000_003d
            || source.after.style != 0x8000_003d
            || motion.stop_chain().is_none()
        {
            return Err(E::Content);
        }
        if self.combat.active(actor) {
            return Err(E::Busy);
        }
        if let Some(stance) = &scroll.stance {
            let action = MotionToken {
                sequence: 2,
                ..*token
            };
            self.world
                .begin_style_action(actor, *token, stance.clone(), action, motion)
                .map_err(|_| E::Busy)?;
            self.world
                .combatant_mut(actor)
                .expect("preflighted scroll reader")
                .set_mode(1);
            *token = action;
        } else {
            if self.world.combatant(actor).is_none_or(|c| c.mode() != 1) {
                return Err(E::Busy);
            }
            self.world
                .begin_motion(actor, *token, motion)
                .map_err(|_| E::Busy)?;
        }
        Ok(())
    }

    pub(super) fn check_reading(
        &mut self,
        actor: EntityId,
        scroll: &PreparedScroll,
    ) -> Result<u16, E> {
        self.characters.check_scroll_book(actor, scroll.spell)?;
        self.refresh_character_skills(actor)
            .map_err(|_| E::Content)?;
        let skill = self
            .character_skill_projection(actor, scroll.skill())
            .map(|(_, skill)| (skill.advancement, skill.current));
        scroll.check_skill(skill)?;
        Ok(scroll.spell)
    }

    pub(super) fn finish_interaction(
        &mut self,
        actor: EntityId,
        token: MotionToken,
    ) -> Option<bool> {
        let animation = self.healing_kits.animations.get_mut(&actor)?;
        if token.sequence == 2 && animation.profile.scroll().is_some() {
            let style = MotionToken {
                sequence: 1,
                ..token
            };
            for _ in 0..128 {
                if self
                    .world
                    .take_motion_event_matching(actor, style)
                    .is_none()
                {
                    break;
                }
            }
        }
        for _ in 0..128 {
            let Some(event) = self.world.take_motion_event_matching(actor, token) else {
                break;
            };
            match event.event {
                MotionExecutionEvent::Cancelled => return Some(false),
                MotionExecutionEvent::Completed if animation.profile.scroll().is_some() => {
                    // ACE waits another second in Reading after the transition.
                    animation.read_until = Some(self.tick.saturating_add(30));
                }
                MotionExecutionEvent::Completed => return Some(true),
                _ => {}
            }
        }
        let until = animation.read_until?;
        if self.world.source_motion_token(actor) != Some(token) {
            return Some(false);
        }
        (self.tick >= until).then_some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{food_fixture, food_use, motion};
    use super::*;
    use bace_gameplay_api::{CharacterBinding, SessionId};
    use bace_types::AccountId;

    const ACTOR: EntityId = EntityId(1);
    const ITEM: EntityId = EntityId(10);

    fn fixture(known: Vec<u32>) -> Kernel {
        let mut kernel = food_fixture();
        kernel
            .register_character_ui(
                CharacterBinding {
                    actor: ACTOR,
                    account: AccountId(1),
                    session: SessionId(1),
                },
                crate::OwnedUiState {
                    state: Default::default(),
                    known_spells: known,
                    component_templates: vec![],
                    entered: true,
                },
            )
            .unwrap();
        kernel
    }

    fn reading(power: u32) -> Command {
        let mut cmd = food_use(None, 0, None);
        let Command::HealingKit(C::Use {
            profile,
            motion: chain,
            ..
        }) = &mut cmd
        else {
            unreachable!()
        };
        profile.consumable.as_mut().unwrap().scroll = Some(Arc::new(PreparedScroll {
            spell: 1,
            name: "Strength Other I".into(),
            school: bace_magic::MagicSchool::Creature,
            power,
            stance: None,
        }));
        *chain = motion(0x4000_001c);
        cmd
    }

    fn read(kernel: &mut Kernel, power: u32) -> Result<D, E> {
        kernel.enqueue(reading(power)).unwrap();
        kernel.step().unwrap();
        assert!(matches!(
            kernel.take_healing_kit_outcome().unwrap().result,
            Ok(D::MotionStarted {
                command: 0x4000_001c,
                ..
            })
        ));
        for _ in 0..29 {
            kernel.step().unwrap();
            assert!(kernel.take_healing_kit_outcome().is_none());
        }
        for _ in 0..30 {
            kernel.step().unwrap();
            if let Some(outcome) = kernel.take_healing_kit_outcome() {
                return outcome.result;
            }
        }
        panic!("Reading did not finish")
    }

    #[test]
    fn learning_waits_for_the_matching_consumption_receipt_and_is_exactly_once() {
        let mut kernel = fixture(vec![]);
        let D::Proposed(ticket) = read(&mut kernel, 1).unwrap() else {
            panic!("missing scroll proposal")
        };
        assert_eq!(ticket.learned_spell, Some(1));
        let commit = |revision| C::Commit {
            correlation: 10,
            operation: ticket.operation,
            receipt: Some(crate::InventoryReceipt {
                operation: ticket.operation,
                revisions: vec![(ITEM, revision)],
            }),
        };
        assert_eq!(
            kernel
                .apply_healing_kit_command(commit(1))
                .result
                .unwrap_err(),
            E::Receipt
        );
        assert_eq!(kernel.characters.knows_spell(ACTOR, 1), Some(false));
        assert_eq!(kernel.inventory.item(ITEM).unwrap().stack, 2);
        assert!(matches!(
            kernel.apply_healing_kit_command(commit(2)).result,
            Ok(D::Committed(_))
        ));
        assert_eq!(
            kernel
                .apply_healing_kit_command(commit(2))
                .result
                .unwrap_err(),
            E::Receipt
        );
        assert_eq!(kernel.characters.knows_spell(ACTOR, 1), Some(true));
        assert_eq!(kernel.inventory.item(ITEM).unwrap().stack, 1);
    }

    #[test]
    fn reading_checks_the_current_school_at_completion_even_after_a_combat_stance() {
        use bace_combat::specialization::CombatSkill;
        for (advancement, current, expected) in [
            (SkillAdvancement::Untrained, 500, Some(E::SchoolUntrained)),
            (SkillAdvancement::Trained, 99, Some(E::SchoolTooLow)),
            (SkillAdvancement::Specialized, 100, None),
        ] {
            let mut kernel = fixture(vec![]);
            kernel.world.combatant_mut(ACTOR).unwrap().set_mode(2);
            let mut cmd = reading(150);
            let Command::HealingKit(C::Use { profile, .. }) = &mut cmd else {
                unreachable!()
            };
            let mut stance = (*motion(0x8000_003d)).clone();
            let mut transition = stance.source_transition().unwrap();
            transition.before.style = 0x8000_003c;
            stance = stance.with_source_transition(transition).unwrap();
            let scroll = profile
                .consumable
                .as_mut()
                .unwrap()
                .scroll
                .as_mut()
                .unwrap();
            Arc::make_mut(scroll).stance = Some(Arc::new(stance));
            kernel.enqueue(cmd).unwrap();
            kernel.step().unwrap();
            assert!(matches!(
                kernel.take_healing_kit_outcome().unwrap().result,
                Ok(D::MotionStarted {
                    style: 0x8000_003d,
                    ..
                })
            ));
            assert_eq!(kernel.world.combatant(ACTOR).unwrap().mode(), 1);
            kernel.combat.skills.get_mut(&ACTOR).unwrap().values.insert(
                31,
                CombatSkill {
                    advancement,
                    base: 500,
                    current,
                },
            );
            for _ in 0..60 {
                kernel.step().unwrap();
                if !kernel.healing_kits.animations.contains_key(&ACTOR) {
                    break;
                }
            }
            let result = kernel.take_healing_kit_outcome().unwrap().result;
            assert_eq!(result.err(), expected);
            assert_eq!(kernel.inventory.item(ITEM).unwrap().stack, 2);
        }
    }

    #[test]
    fn known_full_and_unverifiable_books_do_not_spend_the_scroll() {
        for (known, power, error) in [
            (vec![1], 100, E::AlreadyKnown),
            ((2..4098).collect(), 1, E::Capacity),
            (vec![], 250, E::Content),
        ] {
            let mut kernel = fixture(known);
            assert_eq!(read(&mut kernel, power).unwrap_err(), error);
            assert_eq!(kernel.inventory.item(ITEM).unwrap().stack, 2);
            assert!(!kernel.characters.reserved(ACTOR));
            assert!(!kernel.inventory.reserved(ITEM));
        }
    }

    #[test]
    fn interrupted_or_rejected_reading_leaves_book_and_stack_untouched() {
        for cancel in [false, true] {
            let mut kernel = fixture(vec![]);
            if cancel {
                kernel.enqueue(reading(10)).unwrap();
                kernel.step().unwrap();
                kernel.take_healing_kit_outcome().unwrap();
                for _ in 0..12 {
                    kernel.step().unwrap();
                }
                let active = &kernel.healing_kits.animations[&ACTOR];
                assert!(active.read_until.is_some());
                kernel.world.cancel_motion(ACTOR, active.token).unwrap();
                kernel.step().unwrap();
                assert_eq!(
                    kernel
                        .take_healing_kit_outcome()
                        .unwrap()
                        .result
                        .unwrap_err(),
                    E::MotionDisrupted
                );
            } else {
                let D::Proposed(ticket) = read(&mut kernel, 300).unwrap() else {
                    panic!("missing scroll proposal")
                };
                assert!(matches!(
                    kernel
                        .apply_healing_kit_command(C::Reject {
                            correlation: 11,
                            operation: ticket.operation
                        })
                        .result,
                    Ok(D::Rejected(_))
                ));
            }
            assert_eq!(kernel.characters.knows_spell(ACTOR, 1), Some(false));
            assert_eq!(kernel.inventory.item(ITEM).unwrap().stack, 2);
            assert!(!kernel.characters.reserved(ACTOR));
            assert!(!kernel.inventory.reserved(ITEM));
        }
    }
}
