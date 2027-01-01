//! Rebuild the same derived inputs as player_assets::stats and equipment_mana
//! after a durable player property change. Keep active casts and in-flight
//! missiles on their admitted snapshots.
use super::Kernel;
use bace_combat::preparation::{PhysicalQualityFamily, PreparedPhysicalRefreshSource};
use bace_entity::{PropertyFamily, PropertyValue};
use bace_gameplay_api::{NpcFailure, social::SocialError as E};
use bace_types::EntityId;
use std::sync::Arc;

pub(super) enum Update {
    Skills(crate::PreparedCharacterSkillInputs),
    EquipmentMana(u32),
    Physical(Arc<PreparedPhysicalRefreshSource>),
}

impl Kernel {
    pub(super) fn prepare_npc_augmentation(
        &self,
        effect: &crate::NpcEffect,
    ) -> Result<Option<(EntityId, Update)>, NpcFailure> {
        let crate::NpcEffect::Property {
            actor,
            aggregate: Some(_),
            change,
        } = effect
        else {
            return Ok(None);
        };
        if change.family != PropertyFamily::Int || change.before == change.after {
            return Ok(None);
        }
        let rank = match change.after {
            Some(PropertyValue::Int(value)) => value,
            None => 0,
            _ => return Err(NpcFailure::InvalidInput),
        };
        self.prepare_augmentation(*actor, change.stat, rank)
            .map(|update| update.map(|update| (*actor, update)))
            .map_err(|_| NpcFailure::InvalidInput)
    }

    pub(in crate::kernel) fn validate_augmentation(
        &self,
        actor: EntityId,
        stat: u32,
        rank: i32,
    ) -> Result<(), E> {
        self.prepare_augmentation(actor, stat, rank).map(|_| ())
    }

    pub(in crate::kernel) fn refresh_augmentation(
        &mut self,
        actor: EntityId,
        stat: u32,
        rank: i32,
    ) -> Result<(), E> {
        if let Some(update) = self.prepare_augmentation(actor, stat, rank)? {
            self.apply_augmentation(actor, update)?;
        }
        Ok(())
    }

    fn prepare_augmentation(
        &self,
        actor: EntityId,
        stat: u32,
        rank: i32,
    ) -> Result<Option<Update>, E> {
        match stat {
            300..=302 | 326 | 344 | 365 => {
                let Some(current) = self.combat.skills.get(&actor) else {
                    return Ok(None);
                };
                let mut prepared = current.prepared.clone();
                let rank = u32::try_from(rank).map_err(|_| E::Invalid)?;
                for (_, input) in &mut prepared.inputs {
                    let bonus = &mut input.bonuses;
                    match stat {
                        300 => bonus.skilled_melee = rank,
                        301 => bonus.skilled_missile = rank,
                        302 => bonus.skilled_magic = rank,
                        326 => bonus.jack_of_all_trades = rank,
                        344 => bonus.specialized_luminance = rank,
                        365 => bonus.all_skills = rank,
                        _ => return Err(E::Invalid),
                    }
                }
                self.validate_prepared_skill_refresh(
                    actor,
                    self.characters.get(actor).ok_or(E::Missing)?,
                    &prepared,
                )
                .map_err(|_| E::Invalid)?;
                Ok(Some(Update::Skills(prepared)))
            }
            339 => {
                let rank = u32::try_from(rank).map_err(|_| E::Invalid)?;
                Ok(Some(Update::EquipmentMana(
                    rank.checked_mul(5).ok_or(E::Overflow)?,
                )))
            }
            230 | 233 | 239..=246 | 298 | 299 | 309 | 310 | 327 | 333..=336 | 342 => {
                if rank < 0 {
                    return Err(E::Invalid);
                }
                let Some(current) = self.combat.physical_refresh_source(actor) else {
                    return Ok(None);
                };
                let mut source = (**current).clone();
                let ints = &mut Arc::make_mut(&mut source.weenie).properties.ints;
                if let Some(p) = ints.iter_mut().find(|p| p.id == stat) {
                    p.value = rank;
                } else {
                    ints.push(bace_content::Property {
                        id: stat,
                        value: rank,
                    });
                }
                if let Some(q) = source.qualities.iter_mut().find(|q| {
                    q.entity == actor.0 && q.family == PhysicalQualityFamily::Int && q.stat == stat
                }) {
                    (q.details, q.value) = bace_magic::enchant_physical_quality(
                        self.magic.registry(actor).ok_or(E::Missing)?,
                        4,
                        stat,
                        f64::from(rank),
                        true,
                    )
                    .map_err(|_| E::Invalid)?;
                }
                self.combat
                    .validate_physical_refresh_source(actor, &source)
                    .map_err(|_| E::Invalid)?;
                Ok(Some(Update::Physical(Arc::new(source))))
            }
            _ => Ok(None),
        }
    }

    pub(super) fn apply_augmentation(&mut self, actor: EntityId, update: Update) -> Result<(), E> {
        match update {
            Update::Skills(prepared) => self
                .install_skill_inputs(actor, prepared)
                .map_err(|_| E::Invalid)?,
            Update::EquipmentMana(rating) => {
                if let Some(player) = self.equipment_mana.players.get_mut(&actor) {
                    player.rating = rating;
                }
            }
            Update::Physical(source) => {
                self.combat
                    .register_physical_refresh_source(actor, source)
                    .map_err(|_| E::Invalid)?;
                match self.refresh_physical_qualities_actor(actor) {
                    Ok(()) => {
                        self.physical_refresh_dirty.remove(&actor);
                    }
                    Err(crate::SkillRefreshError::Busy) => {
                        self.physical_refresh_dirty.insert(actor);
                    }
                    Err(_) => return Err(E::Invalid),
                }
            }
        }
        Ok(())
    }
}
