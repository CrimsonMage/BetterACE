//! ACE 47edade3 Player_Inventory.cs:3329–3344 and Player_Trade.cs:238–265
//! move the same objects. BetterACE also keeps actor-specific equipment state
//! outside inventory. Change its owner only on the exact placement receipt.
use super::*;

pub(in crate::kernel::inventory_commands) struct Hold {
    pub(super) parties: [CharacterBinding; 2],
    pub(super) trade: bool,
    moves: Vec<MetadataMove>,
    pub(super) motions: Vec<(EntityId, u16, u32)>,
    pub(super) dequips: Vec<super::dequip::Dequip>,
}

struct MetadataMove {
    item: EntityId,
    from: EntityId,
    to: EntityId,
    order: u64,
}

impl Kernel {
    pub(super) fn prepare_exchange_ownership(
        &self,
        parties: [CharacterBinding; 2],
        trade: bool,
        transfers: &[(EntityId, EntityId)],
    ) -> Result<Hold, E> {
        let actors = parties.map(|p| p.actor);
        let mut order = [0u64; 2];
        let mut entries = [0usize; 2];
        let moved: BTreeMap<_, _> = transfers.iter().copied().collect();
        let mut moves = Vec::new();
        // Count the actual post-transfer set entries against the player
        // snapshot limit. Existing equipment keeps its relative order.
        for (side, actor) in actors.into_iter().enumerate() {
            for item in self.inventory.owned_items(actor) {
                let moving = moved.contains_key(&item.id);
                let receiver = if moving { 1 - side } else { side };
                if let Some(xp) = self.item_experience.items.get(&item.id) {
                    if !moving {
                        order[side] = order[side].max(xp.equipment_order);
                    }
                    if let Some(set) = &xp.set {
                        entries[receiver] += set.tiers.values().map(Vec::len).sum::<usize>();
                        if entries[receiver] > 65536 {
                            return Err(E::Capacity);
                        }
                    }
                }
            }
        }
        // The exact transfer set excludes ordinary slot shifts and split
        // remainders. A fresh partial stack has no former equipment state.
        for &(item, from) in transfers {
            let receiver = usize::from(from == actors[0]);
            let to = actors[receiver];
            let mana = self
                .equipment_mana
                .players
                .get(&from)
                .is_some_and(|p| p.items.contains_key(&item));
            if mana
                && self
                    .equipment_mana
                    .players
                    .get(&to)
                    .is_none_or(|p| p.items.contains_key(&item))
            {
                return Err(E::InvalidState);
            }
            if self.item_experience.items.contains_key(&item) {
                order[receiver] = order[receiver].checked_add(1).ok_or(E::Overflow)?;
            } else if !mana {
                continue;
            }
            moves.push(MetadataMove {
                item,
                from,
                to,
                order: order[receiver],
            });
        }
        Ok(Hold {
            parties,
            trade,
            moves,
            dequips: Vec::new(),
            motions: Vec::new(),
        })
    }

    pub(super) fn adopt_exchange_ownership(&mut self, hold: Hold) -> Vec<crate::InventoryMotion> {
        for MetadataMove {
            item,
            from,
            to,
            order,
        } in hold.moves
        {
            if let Some(meta) = self.item_experience.items.get_mut(&item) {
                meta.actor = to;
                meta.equipment_order = order;
                if let Some(xp) = &mut meta.experience {
                    xp.revision = self
                        .inventory
                        .item(item)
                        .expect("committed exchange item")
                        .revision;
                }
                if let Some(set) = &mut meta.set {
                    for spell in set.tiers.values_mut().flatten() {
                        if spell.target != item {
                            spell.target = to;
                        }
                    }
                }
            }
            // Both players and all moved items remained reserved. A pending
            // mana removal blocks negotiation before this hold is acquired.
            if let Some(mut mana) = self
                .equipment_mana
                .players
                .get_mut(&from)
                .and_then(|p| p.items.remove(&item))
            {
                for (target, _) in &mut mana.removals {
                    if *target == from {
                        *target = to;
                    }
                }
                self.equipment_mana
                    .players
                    .get_mut(&to)
                    .expect("reserved exchange recipient")
                    .items
                    .insert(item, mana);
            }
        }
        hold.motions
            .into_iter()
            .filter_map(|(actor, epoch, command)| {
                self.apply_equipment_motion(actor, epoch, command)
            })
            .collect()
    }
}
