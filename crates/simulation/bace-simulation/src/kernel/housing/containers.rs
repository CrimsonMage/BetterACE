//! ACE Storage.CheckUseRequirements and Hook.CheckUseRequirements, 47edade3.
//! Only the simulation opens a container. SQL revalidates the recorded access
//! generation in the same transaction as the inventory changes.
use super::*;
use bace_gameplay_api::{HousingRejection as E, InventoryRejection as I};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HouseContainerKind {
    Storage,
    Hook { hook_type: u32, item_types: u32 },
}
impl HouseContainerKind {
    /// Pinned HookType and property masks. A missing mount or item type does
    /// not confer permission even if the other mask is unrestricted.
    pub fn accepts_item(self, mounts: u32, item_type: u32) -> bool {
        match self {
            Self::Storage => true,
            Self::Hook {
                hook_type,
                item_types,
            } => mounts & hook_type != 0 && item_type & item_types != 0,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HouseContainer {
    pub id: EntityId,
    pub house: EntityId,
    pub template: u32,
    pub use_radius_mm: u16,
    pub kind: HouseContainerKind,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HouseContainerView {
    pub container: HouseContainer,
    pub binding: CharacterBinding,
    pub access_generation: u64,
    pub view_generation: u64,
    pub source_revision: u64,
    pub activation_epoch: u64,
    pub monarch: Option<EntityId>,
    /// True only when the view depends on this session's @mrt toggle.
    pub staff_access: bool,
}

impl HouseContainer {
    pub fn permits(
        self,
        registration: &crate::HousingRegistration,
        binding: CharacterBinding,
    ) -> bool {
        let state = &registration.state;
        if self.house != state.house
            || state.owner.is_none()
            || registration.owner_account.is_none()
        {
            return false;
        }
        let owner = registration.owner_account == Some(binding.account.0);
        match self.kind {
            HouseContainerKind::Storage => owner || state.permits(binding.actor, true),
            HouseContainerKind::Hook { .. } => owner && state.hooks_visible,
        }
    }
}

impl Kernel {
    fn staff_house_access(
        &self,
        container: HouseContainer,
        registration: &crate::HousingRegistration,
        binding: CharacterBinding,
    ) -> bool {
        container.house == registration.state.house
            && registration.state.owner.is_some()
            && registration.owner_account.is_some()
            && self.staff.ignores_house_barriers(binding)
    }

    pub(super) fn use_house_container(
        &mut self,
        context: ActionContext,
        registration: &crate::HousingRegistration,
        source_revision: u64,
        container: HouseContainer,
        close_only: bool,
    ) -> Result<bool, E> {
        let binding = CharacterBinding {
            actor: context.actor,
            session: context.session,
            account: context.account,
        };
        let block = ((container.id.0 >> 12) & 0xffff) as u16;
        let &(activation_epoch, revision, _) =
            self.region_content_heads.get(&block).ok_or(E::StaleView)?;
        if container.house != registration.state.house
            || !self.housing.matches_generation(
                container.house,
                registration.state.generation,
                registration.owner_account,
            )
            || revision != source_revision
            || self
                .inventory
                .item(container.id)
                .is_none_or(|i| i.template != container.template)
        {
            return Err(E::StaleView);
        }
        if self.inventory.reserved(container.id)
            || self.inventory.reserved(binding.actor)
            || self.housing.reserved(container.house)
        {
            return Err(E::DurabilityPending);
        }
        if self.house_containers.get(&container.id).is_some_and(|v| {
            v.activation_epoch != activation_epoch
                || v.source_revision != source_revision
                || v.access_generation != registration.state.generation
        }) {
            self.close_house_container(container.id);
        }
        if self
            .house_containers
            .get(&container.id)
            .is_some_and(|v| v.binding == binding)
        {
            self.characters
                .authorize(context, self.world.body(context.actor).is_ok())
                .map_err(|_| E::NotBound)?;
            self.close_house_container(container.id);
            return Ok(false);
        }
        if close_only {
            return Err(E::StaleView);
        }
        // Reuse the accepted cylinder separation and swept world obstruction checks.
        self.authorize_world_use(
            context,
            container.id,
            f64::from(container.use_radius_mm) / 1000.,
        )
        .map_err(|_| E::OutOfRange)?;
        registration.state.validate()?;
        // ACE Hook.CheckUseRequirements rejects Olthoi before checking
        // IgnoreHouseBarriers. The house link and ownership must still exist.
        if matches!(container.kind, HouseContainerKind::Hook { .. })
            && self
                .social_presence(binding.actor)
                .is_some_and(|p| p.olthoi)
        {
            return Err(E::Olthoi);
        }
        let ordinary = container.permits(registration, binding);
        let staff_access = !ordinary && self.staff_house_access(container, registration, binding);
        let monarch = if ordinary || staff_access {
            None
        } else if matches!(container.kind, HouseContainerKind::Storage)
            && registration.state.house == container.house
            && registration.owner_account.is_some()
        {
            let monarch = self
                .allegiance_relation(binding.actor)
                .ok_or(E::AccessDenied)?
                .monarch;
            if !registration.state.permits_allegiance(monarch, true) {
                return Err(E::AccessDenied);
            }
            Some(monarch)
        } else {
            return Err(E::AccessDenied);
        };
        if self.house_containers.contains_key(&container.id) {
            return Err(E::AccessDenied);
        }
        if self.house_containers.len() >= self.outcome_capacity.min(4096) {
            return Err(E::Capacity);
        }
        if self
            .house_containers
            .values()
            .any(|v| v.binding == binding && self.inventory.reserved(v.container.id))
        {
            return Err(E::DurabilityPending);
        }
        self.inventory
            .set_world_container_open(container.id, false, true, None)
            .map_err(|_| E::StaleView)?;
        self.close_viewer_house_containers(binding);
        let view_generation = self
            .inventory
            .container(container.id)
            .expect("opened container")
            .generation;
        self.house_containers.insert(
            container.id,
            HouseContainerView {
                container,
                binding,
                access_generation: registration.state.generation,
                view_generation,
                source_revision,
                activation_epoch,
                monarch,
                staff_access,
            },
        );
        Ok(true)
    }

    pub(in crate::kernel) fn close_staff_house_views(&mut self, binding: CharacterBinding) {
        if self
            .house_containers
            .values()
            .any(|v| v.binding == binding && v.staff_access)
        {
            self.close_viewer_house_containers(binding);
        }
    }

    fn close_house_container(&mut self, id: EntityId) {
        self.house_containers.remove(&id);
        if self.inventory.container(id).is_some_and(|c| c.open) {
            self.inventory.close_house_container(id);
        }
    }

    pub(in crate::kernel) fn close_viewer_house_containers(&mut self, binding: CharacterBinding) {
        if let Some(view) = self
            .house_containers
            .values()
            .find(|v| v.binding == binding)
        {
            self.close_house_container(view.container.id);
        }
    }

    pub(super) fn house_container_busy(&self, house: EntityId) -> bool {
        self.house_containers
            .values()
            .any(|v| v.container.house == house && self.inventory.reserved(v.container.id))
    }

    pub(super) fn invalidate_house_containers(&mut self, house: EntityId, generation: u64) {
        let ids = self
            .house_containers
            .values()
            .filter(|v| v.container.house == house && v.access_generation < generation)
            .map(|v| v.container.id)
            .collect::<Vec<_>>();
        for id in ids {
            self.close_house_container(id);
        }
    }

    pub(in crate::kernel) fn checked_house_view(
        &self,
        context: ActionContext,
        id: EntityId,
    ) -> Result<Option<HouseContainerView>, I> {
        let Some(view) = self.house_containers.get(&id) else {
            return Ok(None);
        };
        let binding = CharacterBinding {
            actor: context.actor,
            session: context.session,
            account: context.account,
        };
        if binding != view.binding
            || view.staff_access && !self.staff.ignores_house_barriers(binding)
            || self.housing.reserved(view.container.house)
            || view.monarch.is_some_and(|m| {
                self.allegiance_relation(binding.actor)
                    .is_none_or(|a| a.monarch != m)
            })
        {
            return Err(I::AccessDenied);
        }
        let block = ((id.0 >> 12) & 0xffff) as u16;
        if self
            .region_content_heads
            .get(&block)
            .is_none_or(|(epoch, revision, _)| {
                *epoch != view.activation_epoch || *revision != view.source_revision
            })
            || self
                .inventory
                .container(id)
                .is_none_or(|c| !c.open || !c.accessible || c.generation != view.view_generation)
            || self
                .inventory
                .item(id)
                .is_none_or(|i| i.template != view.container.template)
        {
            return Err(I::StaleView);
        }
        Ok(Some(*view))
    }
}

#[cfg(test)]
mod tests;
