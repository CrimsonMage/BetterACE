use super::*;
use SkillDeviceError as E;
use bace_character::{AugmentationChange, AugmentationRule, DeviceChange, SkillProposal};
use bace_entity::{EntityProperties, PropertyFamily as F, PropertyValue as V};

fn integer(props: &EntityProperties, stat: u32) -> i32 {
    match props.get(F::Int, stat) {
        Some(V::Int(v)) => *v,
        _ => 0,
    }
}
impl Kernel {
    pub(super) fn preview_augmentation(
        &self,
        actor: EntityId,
        kind: u32,
        cost: u64,
    ) -> Result<SkillProposal<DeviceChange>, E> {
        let props = self.world.properties(actor).ok_or(E::Content)?;
        let strength = if kind == 13 {
            self.combat
                .physical_profile(actor)
                .ok_or(E::Content)?
                .strength
        } else {
            0
        };
        let proposal = self
            .characters
            .get(actor)
            .ok_or(E::Ownership)?
            .propose_augmentation(kind, cost, strength, |stat| integer(props, stat))
            .map_err(E::Domain)?;
        let DeviceChange::Augmentation(change) = proposal.change() else {
            return Err(E::Content);
        };
        self.augmentation_properties(actor, change)?;
        Ok(proposal)
    }

    pub(super) fn augmentation_properties(
        &self,
        actor: EntityId,
        change: AugmentationChange,
    ) -> Result<EntityProperties, E> {
        let rule = AugmentationRule::for_kind(change.kind).ok_or(E::Content)?;
        let mut props = self.world.properties(actor).ok_or(E::Content)?.clone();
        let root = self.inventory.container(actor).ok_or(E::Ownership)?;
        if root.root_owner != Some(actor)
            || (rule.extra == Some(7) && integer(&props, 7) != root.pack_slots as i32)
        {
            return Err(E::Stale);
        }
        for (id, value) in
            std::iter::once((rule.stat, change.rank)).chain(rule.extra.zip(change.extra))
        {
            if integer(&props, id).checked_add(1) != Some(value) {
                return Err(E::Stale);
            }
            self.validate_augmentation(actor, id, value)
                .map_err(|_| E::Content)?;
            let update = props
                .propose(F::Int, id, Some(V::Int(value)))
                .map_err(|_| E::Capacity)?;
            props.adopt(update).map_err(|_| E::Stale)?;
        }
        Ok(props)
    }

    pub(super) fn adopt_augmentation(
        &mut self,
        actor: EntityId,
        change: AugmentationChange,
        props: EntityProperties,
    ) -> Result<(), E> {
        let rule = AugmentationRule::for_kind(change.kind).ok_or(E::Content)?;
        *self.world.properties_mut(actor).ok_or(E::Content)? = props;
        for (id, value) in
            std::iter::once((rule.stat, change.rank)).chain(rule.extra.zip(change.extra))
        {
            self.refresh_augmentation(actor, id, value)
                .map_err(|_| E::Content)?;
        }
        if rule.extra == Some(7) || change.capacity.is_some() {
            self.inventory
                .augment_capacity(actor, change.extra, change.capacity);
        }
        Ok(())
    }
}
