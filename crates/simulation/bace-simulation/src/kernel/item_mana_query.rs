//! Small read projection of current item mana and weapon enchantments for
//! IdentifyObject. The simulation owns both live registries and the wield slot.
use super::*;
mod assessment;
pub use assessment::CreatureAssessment;
mod weapon;
pub use weapon::WeaponAppraisalModifiers;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemManaValues {
    pub current: Option<i32>,
    pub maximum: Option<i32>,
}

/// Bounded read request queued to the simulation owner after authenticated C8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemManaQueryRequest {
    pub correlation: u64,
    pub binding: CharacterBinding,
    pub target: EntityId,
}

/// The correlation is an application-owned token, never a client action ID.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemManaQueryOutcome {
    pub correlation: u64,
    pub result: Result<Option<ItemManaValues>, CharacterRegistrationError>,
    pub assessment: Option<CreatureAssessment>,
    pub item_revision: u64,
    pub shield: Option<bace_gameplay_api::weapon_combat::PhysicalQuality>,
    pub item: WeaponAppraisalModifiers,
    pub wielder: WeaponAppraisalModifiers,
}

impl Kernel {
    pub fn peek_item_mana_query_outcome(&self) -> Option<&ItemManaQueryOutcome> {
        self.item_mana_query_outcomes.front()
    }

    pub fn take_item_mana_query_outcome(&mut self) -> Option<ItemManaQueryOutcome> {
        self.item_mana_query_outcomes.pop_front()
    }

    pub fn has_item_mana_query_work(&self) -> bool {
        !self.item_mana_query_outcomes.is_empty()
            || self.commands.iter().any(|command| {
                matches!(
                    command,
                    Command::ItemManaQuery(_) | Command::Appraise { .. }
                )
            })
    }

    pub(super) fn handle_item_mana_query(&mut self, request: ItemManaQueryRequest) {
        self.item_mana_query_outcomes
            .push_back(self.answer_item_mana_query(request));
    }

    pub fn answer_item_mana_query(&self, request: ItemManaQueryRequest) -> ItemManaQueryOutcome {
        let result = if request.correlation == 0 {
            Err(CharacterRegistrationError::OwnershipMismatch)
        } else {
            self.current_item_mana(request.binding, request.target)
        };
        let mut outcome = ItemManaQueryOutcome {
            correlation: request.correlation,
            result,
            assessment: None,
            item_revision: 0,
            shield: None,
            item: Default::default(),
            wielder: Default::default(),
        };
        if outcome.result.is_ok()
            && let Some(item) = self.inventory.item(request.target)
        {
            outcome.item_revision = item.revision;
            let registry = self.magic.registry(request.target);
            outcome.item = WeaponAppraisalModifiers::read(registry);
            if let Some(registry) = registry.filter(|r| !r.entries().is_empty()) {
                match bace_magic::enchant_physical_quality(registry, 4, 56, 0., true) {
                    Ok((details, _)) => outcome.shield = Some(details),
                    Err(_) => {
                        outcome.result = Err(CharacterRegistrationError::CompleteStateRequired)
                    }
                }
            }
            if matches!(item.place, bace_inventory::ItemPlace::Contained {container, equipped, ..}
                if container == request.binding.actor && equipped != 0)
            {
                outcome.wielder =
                    WeaponAppraisalModifiers::read(self.magic.registry(request.binding.actor));
            }
        }
        outcome
    }

    /// Return a live value only for an exact bound owner and owned item.
    /// `None` means the item has no equipment-mana state; its immutable source
    /// properties remain the appraisal source in that case.
    pub fn current_item_mana(
        &self,
        binding: CharacterBinding,
        target: EntityId,
    ) -> Result<Option<ItemManaValues>, CharacterRegistrationError> {
        if target.0 == 0
            || !self.characters.binding_matches(binding)
            || !self.inventory.owned(binding.actor, target)
        {
            return Err(CharacterRegistrationError::OwnershipMismatch);
        }
        Ok(self
            .equipment_mana
            .players
            .get(&binding.actor)
            .and_then(|player| player.items.get(&target))
            .map(|item| ItemManaValues {
                current: item.current,
                maximum: item.maximum,
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_character::{CharacterProgression, ProgressionTables, RankTable};
    use bace_gameplay_api::SessionId;
    use bace_inventory::{InventoryContainer, InventoryItem, ItemPlace};
    use bace_types::AccountId;
    use std::sync::Arc;

    fn binding() -> CharacterBinding {
        CharacterBinding {
            actor: EntityId(1),
            account: AccountId(1),
            session: SessionId(7),
        }
    }

    fn with_item(equipped: u32) -> Kernel {
        let mut kernel = crate::synthetic_scenario(1, 0).unwrap();
        let ranks = RankTable::new(&[0, 10]).unwrap();
        kernel
            .register_character(
                binding(),
                CharacterProgression::new(
                    &[],
                    Arc::new(ProgressionTables {
                        attributes: ranks.clone(),
                        vitals: ranks.clone(),
                        trained_skills: ranks.clone(),
                        specialized_skills: ranks,
                    }),
                    0,
                    0,
                )
                .unwrap(),
            )
            .unwrap();
        kernel
            .register_inventory_container(InventoryContainer {
                id: EntityId(1),
                revision: 1,
                root_owner: Some(EntityId(1)),
                slots: 10,
                pack_slots: 2,
                burden_limit: 1000,
                accessible: true,
                open: false,
                generation: 1,
            })
            .unwrap();
        kernel
            .register_inventory_item(InventoryItem {
                structure: None,
                id: EntityId(2),
                revision: 1,
                template: 100,
                stack_key: 1,
                place: ItemPlace::Contained {
                    container: EntityId(1),
                    slot: 0,
                    equipped,
                },
                stack: 1,
                maximum_stack: 1,
                unit_burden: 1,
                unit_value: 1,
                pack_slot: false,
                is_container: false,
                attuned: false,
                trade_reserved: false,
                active_pet: false,
                unique: false,
                quest_allowed: true,
                valid_wield: 1,
                incompatible_wield: 0,
                wield_requirements_met: true,
            })
            .unwrap();
        kernel
    }

    #[test]
    fn live_weapon_appraisal_reads_item_and_equipped_aura_only_after_ownership_check() {
        use bace_magic::{EnchantmentEntry, EnchantmentRegistry, EnchantmentSpec, MagicSchool};
        let mut kernel = with_item(1);
        let registry = |stat_type, stat_key, value| {
            EnchantmentRegistry::restore(
                8,
                20,
                vec![EnchantmentEntry {
                    spell: 123,
                    caster: 100,
                    school: MagicSchool::Creature,
                    spec: EnchantmentSpec {
                        category: 23,
                        power: 100,
                        duration: -1.0,
                        layer: 3,
                        stat_type,
                        stat_key,
                        value,
                        beneficial: true,
                        set_id: None,
                    },
                    start_time: 0.0,
                    is_set_spell: false,
                    is_level8_aura: false,
                    metadata: Default::default(),
                }],
            )
            .unwrap()
        };
        assert!(
            kernel
                .register_magic_registry(EntityId(2), registry(0x9004, 44, 12.), true)
                .is_ok()
        );
        assert!(
            kernel
                .register_magic_registry(EntityId(1), registry(0x9008, 169, 0.125), true)
                .is_ok()
        );
        let mut request = ItemManaQueryRequest {
            correlation: 77,
            binding: binding(),
            target: EntityId(2),
        };
        let result = kernel.answer_item_mana_query(request);
        assert_eq!(result.result, Ok(None));
        assert_eq!(result.item.damage, 12);
        assert_eq!(result.item.defense, 0.);
        assert_eq!(result.wielder.damage, 0);
        assert_eq!(result.wielder.defense, 0.125);
        let mut pack = with_item(0);
        assert!(
            pack.register_magic_registry(EntityId(1), registry(0x9008, 169, 0.125), true)
                .is_ok()
        );
        let unwielded = pack.answer_item_mana_query(request);
        assert_eq!(unwielded.result, Ok(None));
        assert_eq!(unwielded.wielder, Default::default());
        request.binding.session = SessionId(8);
        let rejected = kernel.answer_item_mana_query(request);
        assert_eq!(
            rejected.result,
            Err(CharacterRegistrationError::OwnershipMismatch)
        );
        assert_eq!(rejected.item, Default::default());
        assert_eq!(rejected.wielder, Default::default());
    }

    #[test]
    fn current_item_mana_is_exact_owned_read_without_full_snapshot() {
        let mut kernel = with_item(1);
        assert_eq!(kernel.current_item_mana(binding(), EntityId(2)), Ok(None));
        kernel
            .register_equipment_mana(
                binding(),
                crate::EquipmentManaRecovery {
                    fresh: false,
                    heartbeat: 5.0,
                    rating: 0,
                    heartbeat_remaining: 5.0,
                    items: vec![crate::EquipmentManaItem {
                        item: EntityId(2),
                        name: "Training Wand".into(),
                        current: Some(40),
                        maximum: Some(100),
                        rate: Some(-0.5),
                        affecting: Some(true),
                        removals: Vec::new(),
                        accumulator: 0.0,
                        warned: false,
                        removal_remaining: None,
                    }],
                },
            )
            .unwrap();
        kernel
            .equipment_mana
            .players
            .get_mut(&EntityId(1))
            .unwrap()
            .items
            .get_mut(&EntityId(2))
            .unwrap()
            .current = Some(39);
        assert_eq!(
            kernel.current_item_mana(binding(), EntityId(2)),
            Ok(Some(ItemManaValues {
                current: Some(39),
                maximum: Some(100),
            }))
        );
        assert_eq!(
            kernel.answer_item_mana_query(ItemManaQueryRequest {
                correlation: 77,
                binding: binding(),
                target: EntityId(2),
            }),
            ItemManaQueryOutcome {
                correlation: 77,
                assessment: None,
                item_revision: 1,
                shield: None,
                item: Default::default(),
                wielder: Default::default(),
                result: Ok(Some(ItemManaValues {
                    current: Some(39),
                    maximum: Some(100),
                })),
            }
        );
        assert_eq!(
            kernel
                .answer_item_mana_query(ItemManaQueryRequest {
                    correlation: 0,
                    binding: binding(),
                    target: EntityId(2),
                })
                .result,
            Err(CharacterRegistrationError::OwnershipMismatch)
        );
        let mut wrong = binding();
        wrong.session = SessionId(8);
        assert_eq!(
            kernel.current_item_mana(wrong, EntityId(2)),
            Err(CharacterRegistrationError::OwnershipMismatch)
        );
        assert_eq!(
            kernel.current_item_mana(binding(), EntityId(3)),
            Err(CharacterRegistrationError::OwnershipMismatch)
        );
    }

    #[test]
    fn batch_outcomes_fill_capacity_and_retain_next_request() {
        let mut kernel =
            Kernel::with_gameplay_limits(bace_world::World::default(), 2048, 1, 1024).unwrap();
        for correlation in 1..=1025 {
            assert!(
                kernel
                    .try_enqueue(Command::ItemManaQuery(ItemManaQueryRequest {
                        correlation,
                        binding: binding(),
                        target: EntityId(2),
                    }))
                    .is_ok()
            );
        }
        kernel.step().unwrap();
        assert_eq!(kernel.item_mana_query_outcomes.len(), 1024);
        assert_eq!(kernel.commands.len(), 1);
        assert_eq!(
            kernel.peek_item_mana_query_outcome().unwrap().correlation,
            1
        );
        assert_eq!(
            kernel.take_item_mana_query_outcome().unwrap().correlation,
            1
        );
        kernel.step().unwrap();
        assert_eq!(kernel.item_mana_query_outcomes.len(), 1024);
        assert!(kernel.commands.is_empty());
        for correlation in 2..=1025 {
            assert_eq!(
                kernel.take_item_mana_query_outcome().unwrap().correlation,
                correlation
            );
        }
        assert!(!kernel.has_item_mana_query_work());
    }
}
