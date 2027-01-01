//! Read-only projection of ACE House.HasPermission for the physics owner.
//! Keep the latest generation even across unload so a late activation cannot
//! restore an invitation that has since been revoked.
use super::*;
use bace_gameplay_api::CharacterBinding;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseBarrier {
    pub house: EntityId,
    pub generation: u64,
    pub owner_account: Option<u64>,
    pub open: bool,
    pub guests: Vec<EntityId>,
    pub monarch: Option<EntityId>,
}

impl HouseBarrier {
    fn permits(&self, binding: CharacterBinding, monarch: Option<EntityId>) -> bool {
        self.owner_account.is_some_and(|account| {
            account == binding.account.0
                || self.open
                || self.guests.contains(&binding.actor)
                || self.monarch.is_some() && self.monarch == monarch
        })
    }
    pub(crate) fn valid(&self, block: u16) -> bool {
        self.house.0 >> 12 == 0x70000 + u32::from(block)
            && self.generation != 0
            && self.guests.len() <= 128
            && self.owner_account != Some(0)
            && !self.guests.contains(&EntityId(0))
            && self.monarch.is_none_or(|m| self.guests.contains(&m))
            && (self.owner_account.is_some() || !self.open && self.guests.is_empty())
    }
}
impl Housing {
    pub(crate) fn install_barrier(&mut self, barrier: HouseBarrier) {
        if self
            .barriers
            .get(&barrier.house)
            .is_none_or(|old| old.generation < barrier.generation)
        {
            self.barriers.insert(barrier.house, barrier);
        }
    }
    pub(crate) fn permits_entry(
        &self,
        restriction: u32,
        binding: CharacterBinding,
        monarch: Option<EntityId>,
    ) -> bool {
        self.barriers
            .get(&EntityId(restriction))
            .is_some_and(|b| b.permits(binding, monarch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_gameplay_api::SessionId;
    use bace_types::AccountId;

    #[test]
    fn house_entry_is_current_and_cannot_be_restored_from_a_late_region_load() {
        let mut housing = Housing::new(8);
        let house = EntityId(0x7020001a);
        let guest = CharacterBinding {
            actor: EntityId(10),
            account: AccountId(11),
            session: SessionId(1),
        };
        let stranger = CharacterBinding {
            actor: EntityId(12),
            ..guest
        };
        let roommate = CharacterBinding {
            account: AccountId(15),
            ..stranger
        };
        let invitation = HouseBarrier {
            house,
            generation: 3,
            owner_account: Some(15),
            open: false,
            guests: vec![guest.actor, EntityId(33)],
            monarch: Some(EntityId(33)),
        };
        assert!(invitation.valid(0x0200));
        assert!(!invitation.valid(0x0201));
        housing.install_barrier(invitation.clone());
        assert!(housing.permits_entry(house.0, guest, None));
        assert!(housing.permits_entry(house.0, roommate, None));
        assert!(housing.permits_entry(house.0, stranger, Some(EntityId(33))));
        assert!(!housing.permits_entry(house.0, stranger, None));
        assert!(!housing.permits_entry(house.0 + 1, guest, None));
        housing.install_barrier(HouseBarrier {
            house,
            generation: 4,
            owner_account: None,
            open: false,
            guests: vec![],
            monarch: None,
        });
        housing.install_barrier(invitation);
        assert!(!housing.permits_entry(house.0, guest, None));
        assert!(!housing.permits_entry(house.0, roommate, None));
        assert!(!housing.permits_entry(house.0, stranger, Some(EntityId(33))));
    }
}
