//! ACE 47edade3 Gem.ActOnUse / UseGem uses full Sanctuary, then checks
//! the live actor and gem again before PortalSending. No player spell costs.
use super::*;
use crate::recalls::{GemStance, PendingGem};
use crate::{FacilityHubError as E, PreparedFacilityHubGem as Gem, SkillDeviceError};
use bace_gameplay_api::weapon_combat::PhysicalEquipmentStamp;
use bace_inventory::ActivationFailure;

impl GemStance {
    fn matches_profile(
        &self,
        revision: u64,
        style: u32,
        equipment: &[PhysicalEquipmentStamp],
    ) -> bool {
        if self.profile_revision != revision {
            return false;
        }
        match self.mode {
            2 => self.style == style,
            8 => self.style == 0x8000_0049,
            // ACE 47edade3 Player_Combat.cs:824–868. A missile mode alone
            // is insufficient. Thrown weapons do not use a separate stack.
            4 if self.style == style => {
                let equipped = |mask| equipment.iter().any(|e| e.location & mask != 0);
                equipped(0x0040_0000)
                    && match style {
                        0x8000_003f | 0x8000_0041 | 0x8000_013b => equipped(0x0080_0000),
                        0x8000_0043 | 0x8000_0047 | 0x8000_013c => true,
                        _ => false,
                    }
            }
            _ => false,
        }
    }
}

impl Kernel {
    fn check_facility_hub(
        &mut self,
        context: ActionContext,
        item: EntityId,
        gem: Gem,
    ) -> Result<(), E> {
        let actor = context.actor;
        self.validate_contained_use(context, item, gem.revision, 49563)
            .map_err(|_| E::Busy)?;
        if self.magic.busy(actor)
            || self.combat.active(actor)
            || self.magic.registry_reserved(actor)
            || self.magic.registry_failure(actor).is_some()
            || self.recalls.dying.contains_key(&actor)
            || self.npcs.reserved(actor)
            || self.housing.reserved(actor)
        {
            return Err(E::Busy);
        }
        let body = self.world.body(actor).map_err(|_| E::Invalid)?;
        if !body.accepted().grounded() || body.jump_pending() {
            return Err(E::Airborne);
        }
        if body.has_manual_translation() {
            return Err(E::Busy);
        }
        self.prepare_inventory_time().map_err(|_| E::Busy)?;
        self.check_skill_device_activation(actor, &Gem::activation())
            .map_err(|error| match error {
                SkillDeviceError::Activation(ActivationFailure::SkillLow(14)) => E::ArcaneLore,
                SkillDeviceError::Activation(ActivationFailure::Level) => E::Level,
                SkillDeviceError::Activation(ActivationFailure::Cooldown) => E::Cooldown,
                _ => E::Invalid,
            })?;
        self.check_portal_gem_cooldown(actor).map_err(|e| match e {
            bace_interactions::PortalError::RecentTeleport => E::Cooldown,
            _ => E::Invalid,
        })?;
        if self
            .live_portal_access(actor)
            .map_err(|_| E::Invalid)?
            .pk_recent
        {
            return Err(E::RecentPk);
        }
        Ok(())
    }

    pub(super) fn start_facility_hub(
        &mut self,
        context: ActionContext,
        object: EntityId,
        before_revision: u64,
        seconds: f64,
        chains: crate::recalls::PreparedRecallChains,
        gem: Gem,
    ) {
        let actor = context.actor;
        if self.characters.binding_matches(CharacterBinding {
            actor,
            account: context.account,
            session: context.session,
        }) && self
            .characters
            .get(actor)
            .is_some_and(|c| c.revision() != before_revision)
        {
            self.recalls
                .events
                .push_back(RecallEvent::Retry { context });
            return;
        }
        let result = (|| {
            self.characters
                .authorize(context, self.world.body(actor).is_ok())
                .map_err(|_| E::Invalid)?;
            if self.recall_access(actor).map_err(|_| E::Invalid)?.busy
                || self.recalls.pending_bindings.len() >= self.recalls.capacity
                || self.recalls.binding_approaches.contains_key(&actor)
            {
                return Err(E::Busy);
            }
            self.check_facility_hub(context, object, gem)?;
            let start = self
                .accepted_portal_position(actor)
                .map_err(|_| E::Invalid)?;
            let stance = chains.0.as_ref().and_then(|chain| {
                let combatant = self.world.combatant(actor)?;
                let mode = combatant.mode();
                let style = chain.source_transition()?.before.style;
                let profile = self.combat.physical_profile(actor)?;
                let binding = self.characters.entered_binding(actor)?;
                matches!(mode, 2 | 4 | 8).then_some(GemStance {
                    binding,
                    incarnation: combatant.body_guid(),
                    profile_revision: profile.revision,
                    mode,
                    style,
                })
            });
            self.begin_sanctuary_action(
                context,
                object,
                seconds,
                chains,
                false,
                Some(PendingGem {
                    program: gem,
                    start,
                    stance,
                }),
            )
            .map_err(|_| E::Busy)
        })();
        if result.is_err() {
            self.recalls
                .events
                .push_back(RecallEvent::FacilityHubResult { context, result });
        }
    }

    /// Re-enter through the physical mode driver only after both readiness
    /// acknowledgments for the same operation. Re-evaluate the current style
    /// assets and equipment instead of replaying a frozen motion chain.
    pub(in crate::kernel) fn restore_gem_stance(&mut self, stance: GemStance) -> Option<u32> {
        let actor = stance.binding.actor;
        let combatant = self.world.combatant(actor)?;
        if self.characters.entered_binding(actor) != Some(stance.binding)
            || combatant.body_guid() != stance.incarnation
            || combatant.mode() != 1
            || combatant.health() == 0
            || self.player_death_pending(actor)
            || self.live_portal_access(actor).ok()?.pk_recent
            || self.world.is_in_portal_transit(actor)
            || self.world.source_motion_state(actor)?.style != 0x8000_003d
            || self.combat.active(actor)
            || self.magic.busy(actor)
            || self.recalls.dying.contains_key(&actor)
        {
            return None;
        }
        let profile = self.combat.physical_profile(actor)?;
        if !stance.matches_profile(profile.revision, profile.style, &profile.equipment) {
            return None;
        }
        self.combat
            .validate_physical_equipment(actor, &self.inventory)
            .ok()?;
        self.combat
            .physical_style_chain(&self.world, actor, stance.style)?;
        self.combat
            .apply_with_equipment(
                &mut self.world,
                actor,
                CombatRequest::ChangeMode(stance.mode),
                self.tick as f64 / 30.,
                &self.inventory,
            )
            .ok()?;
        Some(stance.mode)
    }

    pub(super) fn finish_facility_hub(
        &mut self,
        context: ActionContext,
        object: EntityId,
        gem: Gem,
        start: PortalPosition,
    ) -> Result<(), E> {
        let actor = context.actor;
        self.check_facility_hub(context, object, gem)?;
        let position = self
            .accepted_portal_position(actor)
            .map_err(|_| E::Invalid)?;
        // DAT 03000449 itself moves the avatar 9.25 cm when leaving
        // HandCombat. Only accepted manual controls interrupt Sanctuary.
        if position.cell != start.cell {
            return Err(E::Busy);
        }
        let movement = self
            .portal_teleport(actor, gem.destination)
            .map_err(|_| E::Invalid)?;
        self.stage_owned_portal_request(
            actor,
            movement.expected_epoch,
            0,
            crate::PortalServiceOrigin::FacilityHub {
                item: object,
                revision: gem.revision,
            },
            0,
            crate::PortalServiceEffect::Teleport(vec![movement]),
            None,
        )
        .map_err(|_| E::Invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::magic_components_fixture::{component_kernel, register_component_caster};
    use bace_gameplay_api::SessionId;
    use bace_inventory::{InventoryContainer, InventoryItem, ItemPlace};
    use bace_types::AccountId;

    const ACTOR: EntityId = EntityId(1);
    const ITEM: EntityId = EntityId(0x8000_000b);
    fn pending_action() -> (Kernel, ActionContext, Gem) {
        let mut k = component_kernel(16);
        register_component_caster(&mut k);
        let context = ActionContext {
            actor: ACTOR,
            account: AccountId(1),
            session: SessionId(7),
            sequence: 1,
        };
        k.register_character_ui(
            CharacterBinding {
                actor: ACTOR,
                account: context.account,
                session: context.session,
            },
            crate::OwnedUiState {
                state: Default::default(),
                known_spells: vec![],
                component_templates: vec![],
                entered: true,
            },
        )
        .unwrap();
        k.register_inventory_container(InventoryContainer {
            id: ACTOR,
            revision: 1,
            root_owner: Some(ACTOR),
            slots: 10,
            pack_slots: 1,
            burden_limit: 1000,
            accessible: true,
            open: false,
            generation: 1,
        })
        .unwrap();
        k.register_inventory_item(InventoryItem {
            id: ITEM,
            revision: 3,
            template: 49563,
            stack_key: 49563,
            place: ItemPlace::Contained {
                container: ACTOR,
                slot: 0,
                equipped: 0,
            },
            stack: 1,
            maximum_stack: 1,
            unit_burden: 10,
            unit_value: 0,
            structure: None,
            pack_slot: false,
            is_container: false,
            attuned: false,
            trade_reserved: false,
            active_pet: false,
            unique: false,
            quest_allowed: true,
            valid_wield: 0,
            incompatible_wield: 0,
            wield_requirements_met: true,
        })
        .unwrap();
        let start = k.accepted_portal_position(ACTOR).unwrap();
        let gem = Gem {
            revision: 3,
            destination: PortalPosition {
                cell: 1,
                origin: [9., 0., 0.5],
                rotation: [1., 0., 0., 0.],
            },
        };
        k.recalls.pending_bindings.insert(
            ACTOR,
            crate::recalls::PendingBinding {
                context,
                object: ITEM,
                gem: Some(PendingGem {
                    program: gem,
                    start,
                    stance: None,
                }),
                due: k.tick,
                motion_owner: 7,
                start_epoch: k.world.actor_state(ACTOR).unwrap().1.epoch(),
                completed: None,
                action_sequence: 1,
                action_started: true,
                action_announced: true,
                pk: None,
            },
        );
        (k, context, gem)
    }

    #[test]
    fn facility_hub_timer_waits_for_motion_and_rechecks_inventory_before_casting() {
        let (mut k, context, gem) = pending_action();
        k.step_bindings();
        assert!(k.recall_busy(ACTOR));
        assert!(k.take_recall_event().is_none());
        assert!(
            k.validate_contained_use(context, ITEM, gem.revision, 49563)
                .is_ok()
        );
        assert_eq!(
            k.check_facility_hub(context, ITEM, Gem { revision: 2, ..gem }),
            Err(E::Busy)
        );
        assert_eq!(
            k.check_facility_hub(
                ActionContext {
                    session: SessionId(8),
                    ..context
                },
                ITEM,
                gem
            ),
            Err(E::Busy)
        );
        k.inventory.set_trade_reserved(ITEM, true);
        k.recalls
            .pending_bindings
            .get_mut(&ACTOR)
            .unwrap()
            .completed = Some(true);
        k.step_bindings();
        assert_eq!(
            k.take_recall_event(),
            Some(RecallEvent::FacilityHubResult {
                context,
                result: Err(E::Busy)
            })
        );
        assert!(!k.recall_busy(ACTOR));
        assert!(k.take_portal_proposal().is_none());
        assert!(k.magic.registry(ACTOR).unwrap().entries().is_empty());
        assert_eq!(k.inventory.item(ITEM).unwrap().stack, 1);
    }

    #[test]
    fn facility_hub_manual_translation_or_jump_interrupts_before_due_tick() {
        use bace_geometry::Vec3;
        use bace_motion::MotionIntent;
        for (direction, jump) in [(Vec3::new(1., 0., 0.), false), (Vec3::ZERO, true)] {
            let (mut k, context, _) = pending_action();
            let pending = k.recalls.pending_bindings.get_mut(&ACTOR).unwrap();
            pending.due = k.tick + 100;
            // The peace transition just finished, before Sanctuary was announced.
            pending.action_announced = false;
            let body = k.world.body_mut(ACTOR).unwrap();
            body.submit_intent(
                body.accepted().epoch(),
                1,
                MotionIntent::new(direction, jump).unwrap(),
            )
            .unwrap();
            k.step_bindings();
            assert_eq!(
                k.take_recall_event(),
                Some(RecallEvent::Cancelled { context })
            );
            assert!(!k.recall_busy(ACTOR));
            assert!(k.take_portal_proposal().is_none());
            assert!(k.magic.registry(ACTOR).unwrap().entries().is_empty());
        }
    }

    #[test]
    fn facility_hub_interrupt_survives_a_full_binding_batch_and_released_controls() {
        use bace_geometry::Vec3;
        use bace_motion::MotionIntent;
        let (mut k, context, _) = pending_action();
        let pending = k.recalls.pending_bindings.remove(&ACTOR).unwrap();
        k.recalls = crate::recalls::Recalls::new(64);
        let last = EntityId(33);
        let mut actor = k.world.remove(EntityId(2)).unwrap();
        actor.id = last;
        let epoch = actor.body.accepted().epoch();
        actor
            .body
            .submit_intent(
                epoch,
                1,
                MotionIntent::new(Vec3::new(1., 0., 0.), false).unwrap(),
            )
            .unwrap();
        k.world.insert(actor).unwrap();
        for id in 1..=33 {
            let actor = EntityId(id);
            k.recalls.pending_bindings.insert(
                actor,
                crate::recalls::PendingBinding {
                    context: ActionContext { actor, ..context },
                    due: k.tick + 100,
                    start_epoch: epoch,
                    completed: (actor != last).then_some(false),
                    ..pending
                },
            );
        }
        k.step_bindings();
        assert_eq!(k.recalls.events.len(), 32);
        assert_eq!(k.recalls.pending_bindings[&last].completed, Some(false));
        k.recalls.events.clear();
        k.world
            .body_mut(last)
            .unwrap()
            .submit_intent(epoch, 2, MotionIntent::new(Vec3::ZERO, false).unwrap())
            .unwrap();
        k.step_bindings();
        assert_eq!(
            k.take_recall_event(),
            Some(RecallEvent::Cancelled {
                context: ActionContext {
                    actor: last,
                    ..context
                }
            })
        );
        assert!(k.recalls.pending_bindings.is_empty());
        assert!(k.take_portal_proposal().is_none());
    }

    #[test]
    fn facility_hub_interrupted_sanctuary_cannot_teleport_later() {
        let (mut k, context, _) = pending_action();
        k.recalls
            .pending_bindings
            .get_mut(&ACTOR)
            .unwrap()
            .completed = Some(false);
        k.step_bindings();
        k.step_bindings();
        assert_eq!(
            k.take_recall_event(),
            Some(RecallEvent::Cancelled { context })
        );
        assert!(k.take_recall_event().is_none());
        assert!(k.take_portal_proposal().is_none());
        assert!(!k.recall_busy(ACTOR));
        assert!(k.magic.registry(ACTOR).unwrap().entries().is_empty());
        assert_eq!(k.inventory.item(ITEM).unwrap().revision, 3);
    }

    #[test]
    fn facility_hub_missile_return_requires_current_launcher_and_ammunition() {
        let (k, _, _) = pending_action();
        let launcher = PhysicalEquipmentStamp {
            entity: 100,
            revision: 4,
            location: 0x0040_0000,
        };
        let ammo = PhysicalEquipmentStamp {
            entity: 101,
            revision: 7,
            location: 0x0080_0000,
        };
        let mut stance = GemStance {
            binding: k.characters.entered_binding(ACTOR).unwrap(),
            incarnation: k.world.combatant(ACTOR).unwrap().body_guid(),
            profile_revision: 3,
            mode: 4,
            style: 0x8000_003f,
        };
        for style in [0x8000_003f, 0x8000_0041, 0x8000_013b] {
            stance.style = style;
            assert!(stance.matches_profile(3, style, &[launcher, ammo]));
            assert!(!stance.matches_profile(4, style, &[launcher, ammo]));
            assert!(!stance.matches_profile(3, style, &[launcher]));
            assert!(!stance.matches_profile(3, style, &[ammo]));
            assert!(!stance.matches_profile(3, 0x8000_0047, &[launcher]));
        }
        stance.style = 0x8000_003c;
        assert!(!stance.matches_profile(3, stance.style, &[]));
        stance.style = 0x8000_0047;
        assert!(stance.matches_profile(3, stance.style, &[launcher]));
    }

    #[test]
    fn facility_hub_disconnect_or_server_teleport_discards_pending_combat_return() {
        for disconnect in [true, false] {
            let (mut k, context, gem) = pending_action();
            let stance = GemStance {
                binding: k.characters.entered_binding(ACTOR).unwrap(),
                incarnation: k.world.combatant(ACTOR).unwrap().body_guid(),
                profile_revision: 1,
                mode: 8,
                style: 0x8000_0049,
            };
            k.world.combatant_mut(ACTOR).unwrap().set_mode(1);
            let pending = k.recalls.pending_bindings.get_mut(&ACTOR).unwrap();
            pending.gem.as_mut().unwrap().stance = Some(stance);
            pending.completed = Some(true);
            if disconnect {
                k.apply_recall_command(RecallCommand::Cancel { actor: ACTOR })
                    .unwrap();
            } else {
                let movement = k.portal_teleport(ACTOR, gem.destination).unwrap();
                k.world.teleport_batch(&[movement]).unwrap();
            }
            k.step_bindings();
            assert_eq!(
                k.take_recall_event(),
                Some(RecallEvent::Cancelled { context })
            );
            assert!(k.take_portal_proposal().is_none());
            assert!(!k.recall_busy(ACTOR));
            assert_eq!(k.world.combatant(ACTOR).unwrap().mode(), 1);
        }
    }
}
