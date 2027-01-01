//! Sentinel buffs use prepared source spell order and accepted fellowship/equipment.
use super::*;
use bace_gameplay_api::staff::{StaffBuffPlan, StaffError as E, StaffEvent};
impl Kernel {
    pub fn register_staff_buff_plans(&mut self, plans: Vec<StaffBuffPlan>) -> Result<(), E> {
        if plans.len() > 8 || !self.staff.buffs.is_empty() {
            return Err(E::Capacity);
        }
        let mut map = std::collections::BTreeMap::new();
        for plan in plans {
            if !(1..=8).contains(&plan.level)
                || plan.self_spells.len() > 128
                || plan.other_spells.len() > 128
                || plan.banes.len() > 16
                || plan.effects.len() > 256
                || plan.missing.len() > 256
                || plan.missing.iter().any(|s| s.len() > 128)
            {
                return Err(E::Invalid);
            }
            if map.insert(plan.level, plan).is_some() {
                return Err(E::Invalid);
            }
        }
        self.staff.buffs = map;
        Ok(())
    }
    pub fn staff_buff(
        &mut self,
        context: ActionContext,
        target: EntityId,
        fellowship: bool,
        maximum_level: u8,
        sudo: bool,
    ) -> Result<(), E> {
        if !self.staff.room(1) {
            return Err(E::Capacity);
        }
        let (targets, is_self) = if fellowship {
            self.fellowships.membership(target).map_or(
                (vec![target], target == context.actor),
                |g| {
                    (
                        g.members().to_vec(),
                        g.members().len() == 1 && g.leader() == context.actor,
                    )
                },
            )
        } else {
            (vec![target], target == context.actor)
        };
        if targets.len() > 9 {
            return Err(E::Capacity);
        }
        let plan = self
            .staff
            .buffs
            .get(&maximum_level.clamp(1, 8))
            .ok_or(E::Invalid)?
            .clone();
        self.authorize_staff(context, 2, sudo)?;
        let mut requests = Vec::new();
        let mut scripts = Vec::new();
        for actor in targets {
            if self.characters.get(actor).is_none() {
                return Err(E::MissingTarget);
            }
            if self.characters.reserved(actor)
                || self.inventory.reserved(actor)
                || self.npcs.reserved(actor)
                || self.housing.reserved(actor)
            {
                return Err(E::Busy);
            }
            if self
                .characters
                .get(actor)
                .is_none_or(|p| p.revision() == u64::MAX)
            {
                return Err(E::Overflow);
            }
            let spells = if is_self {
                &plan.self_spells
            } else {
                &plan.other_spells
            };
            let mut effects = std::collections::BTreeSet::new();
            for &spell in spells {
                requests.push((actor, spell));
                if let Some(&(_, effect)) = plan.effects.iter().find(|&&(id, _)| id == spell)
                    && effects.insert(effect)
                {
                    scripts.push((actor, effect));
                }
            }
            // ACE 47edade3 Player_Spells.cs:282–294 enumerates each
            // target's equipment. Match the accepted inventory index to
            // that same wearer's immutable source before any registry changes.
            let gear = self
                .combat
                .physical_refresh_source(actor)
                .map_or(&[][..], |source| source.equipment.as_slice());
            if self.inventory.equipped_items(actor).count() != gear.len() {
                return Err(E::Stale);
            }
            for source in gear {
                let item = self
                    .inventory
                    .item(EntityId(source.entity))
                    .ok_or(E::Stale)?;
                if item.revision != source.revision
                    || item.template != source.weenie.weenie_id
                    || !matches!(item.place, bace_inventory::ItemPlace::Contained { container, equipped, .. }
                        if container == actor && equipped != 0 && equipped == source.location)
                {
                    return Err(E::Stale);
                }
                if !accepts_banes(&source.weenie) {
                    continue;
                }
                if item.revision == u64::MAX {
                    return Err(E::Overflow);
                }
                if self.inventory.reserved(item.id) {
                    return Err(E::Busy);
                }
                requests.extend(plan.banes.iter().map(|&spell| (item.id, spell)));
            }
        }
        self.magic
            .staff_buffs(
                context.actor,
                &requests,
                self.tick as f64 / 30.,
                &self.staff.effects,
            )
            .map_err(|e| match e {
                bace_gameplay_api::CastRejection::Capacity => E::Capacity,
                bace_gameplay_api::CastRejection::Busy => E::Busy,
                _ => E::Invalid,
            })?;
        self.sync_registry_revisions().map_err(|_| E::Overflow)?;
        self.staff.push(StaffEvent::Scripts {
            context,
            targets: scripts,
        });
        Ok(())
    }
}

// ACE WorldObject.IsShield and WorldObject_Weapon.IsEnchantable.
fn accepts_banes(source: &bace_content::WeenieV1) -> bool {
    let value = |id| {
        source
            .properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .map_or(0, |p| p.value)
    };
    (source.weenie_type == 2 || value(51) == 4) && value(36) < 9999
}
