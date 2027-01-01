//! Authoritative traversal through an accepted authored or summoned portal.
use super::*;
use bace_gameplay_api::{ActionContext, CharacterBinding};
use bace_geometry::Vec3;
use bace_types::CellId;

#[cfg(test)]
mod tests;

const MAX_PORTALS: usize = 16_384;
const MAX_PORTALS_PER_BLOCK: usize = 256;
const APPROACH_TICKS: u64 = 450;

#[derive(Clone, Copy)]
pub(in crate::kernel) struct PortalSweep {
    pub actor: EntityId,
    pub before: (CellId, Vec3),
    pub after: (CellId, Vec3),
}

pub(super) struct PendingTraversal {
    binding: CharacterBinding,
    anchor: Arc<PortalAnchor>,
    use_started: bool,
    on_portal: Option<crate::npc::NativeInvocation>,
    epoch: u16,
    started: u64,
    explicit_use: bool,
    approach: Option<super::super::world_use::WorldApproach>,
}

impl PortalServices {
    pub(in crate::kernel) fn collect_portal_motion(
        &mut self,
        actor: EntityId,
        before: (CellId, Vec3),
        after: (CellId, Vec3),
    ) {
        if self.sweep.len() < 4096
            && (self.triggers.contains_key(&((before.0.0 >> 16) as u16))
                || self.triggers.contains_key(&((after.0.0 >> 16) as u16))
                || self.touches.contains_key(&actor))
        {
            self.sweep.push(PortalSweep {
                actor,
                before,
                after,
            });
        }
    }

    pub(in crate::kernel) fn adopt_trigger(&mut self, anchor: Arc<PortalAnchor>) {
        let entity = EntityId(anchor.entity);
        if anchor.kind == bace_interactions::PortalKind::Portal {
            self.triggers
                .entry((anchor.position.cell >> 16) as u16)
                .or_default()
                .insert(entity);
        }
        self.anchors.insert(entity, anchor);
    }

    pub(in crate::kernel) fn remove_trigger(&mut self, id: EntityId) {
        if let Some(anchor) = self.anchors.remove(&id) {
            let block = (anchor.position.cell >> 16) as u16;
            if let Some(entities) = self.triggers.get_mut(&block) {
                entities.remove(&id);
                if entities.is_empty() {
                    self.triggers.remove(&block);
                }
            }
        }
    }

    pub(super) fn trigger_room(&self, block: u16, count: usize) -> bool {
        self.anchors.len().saturating_add(count) <= MAX_PORTALS
            && self
                .triggers
                .get(&block)
                .map_or(0, |ids| ids.len())
                .saturating_add(count)
                <= MAX_PORTALS_PER_BLOCK
    }
}

impl Kernel {
    pub(in crate::kernel) fn preflight_authored_portals(
        &self,
        region: &crate::PreparedGeneratorRegion,
    ) -> Result<(), crate::GeneratorServiceError> {
        use crate::GeneratorServiceError as Error;
        let anchors = region
            .roots
            .iter()
            .filter_map(|root| root.portal.as_ref().map(|p| (root, p)));
        if !self
            .portals
            .trigger_room(region.landblock, anchors.clone().count())
        {
            return Err(Error::Capacity);
        }
        for (root, anchor) in anchors {
            if !root.authored_static
                || anchor.kind != bace_interactions::PortalKind::Portal
                || anchor.entity != root.entity.0
                || anchor.position.cell != root.location.cell
                || anchor.position.origin != root.location.origin
                || self.portals.anchors.contains_key(&root.entity)
                || anchor.validate().is_err()
            {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }

    pub(crate) fn use_portal(
        &mut self,
        context: ActionContext,
        target: EntityId,
    ) -> Result<(), PortalError> {
        if self.portals.events.len() >= self.portals.capacity
            || self.portals.traversals.len() >= self.portals.capacity
        {
            return Err(PortalError::Capacity);
        }
        let binding = CharacterBinding {
            actor: context.actor,
            account: context.account,
            session: context.session,
        };
        if self.characters.entered_binding(context.actor) != Some(binding) {
            return Err(PortalError::Invalid);
        }
        self.characters
            .authorize(context, self.world.body(context.actor).is_ok())
            .map_err(|_| PortalError::Invalid)?;
        if let Err(error) = self.begin_traversal(binding, target, true) {
            self.deny_traversal(binding, error, true);
        }
        Ok(())
    }

    fn begin_traversal(
        &mut self,
        binding: CharacterBinding,
        target: EntityId,
        explicit_use: bool,
    ) -> Result<(), PortalError> {
        if self.portals.traversals.contains_key(&binding.actor)
            || self.portals.reserved(binding.actor)
        {
            return Err(PortalError::Teleporting);
        }
        let anchor = self.traversal_anchor(target)?;
        let position = self
            .world
            .actor_state(binding.actor)
            .map_err(|_| PortalError::Invalid)?
            .1;
        if explicit_use
            && !super::super::world_use::within_use_radius(&self.world, binding.actor, target, 15.0)
                .unwrap_or(false)
        {
            return Err(PortalError::OutOfRange);
        }
        let in_range = !explicit_use || self.portal_in_use_range(binding.actor, &anchor);
        if in_range {
            self.check_traversal(binding.actor, &anchor)?;
        }
        if self.portals.traversals.len() >= self.portals.capacity {
            return Err(PortalError::Capacity);
        }
        self.portals.traversals.insert(
            binding.actor,
            PendingTraversal {
                binding,
                anchor,
                use_started: false,
                on_portal: None,
                epoch: position.epoch(),
                started: self.tick,
                explicit_use,
                approach: (!in_range)
                    .then(|| super::super::world_use::WorldApproach::new(self.tick)),
            },
        );
        Ok(())
    }

    pub(super) fn retire_portal_approach(&mut self, actor: EntityId) {
        if let Some(request) = self.portals.traversals.remove(&actor)
            && let Some(approach) = request.approach
        {
            approach.stop(&mut self.world, actor);
        }
    }

    fn traversal_anchor(&self, entity: EntityId) -> Result<Arc<PortalAnchor>, PortalError> {
        let anchor = self
            .portals
            .anchors
            .get(&entity)
            .ok_or(PortalError::WrongKind)?;
        if anchor.kind != bace_interactions::PortalKind::Portal
            || !self.world.is_anchor(entity)
            || self
                .region_residency
                .state((anchor.position.cell >> 16) as u16)
                .is_some_and(|state| state.phase == crate::RegionPhase::Draining)
        {
            return Err(PortalError::WrongKind);
        }
        Ok(anchor.clone())
    }

    fn portal_in_use_range(&self, actor: EntityId, anchor: &PortalAnchor) -> bool {
        super::super::world_use::within_use_radius(
            &self.world,
            actor,
            EntityId(anchor.entity),
            anchor.use_radius,
        )
        .unwrap_or(false)
    }

    fn check_traversal(&self, actor: EntityId, anchor: &PortalAnchor) -> Result<(), PortalError> {
        if self.world.combatant(actor).is_none_or(|c| c.health() == 0) {
            return Err(PortalError::Invalid);
        }
        anchor.check(self.portal_restricted_access(actor, anchor.quest_restriction.as_deref())?)
    }

    pub(super) fn portal_restricted_access(
        &self,
        actor: EntityId,
        quest: Option<&str>,
    ) -> Result<PortalAccess, PortalError> {
        let mut access = self.live_portal_access(actor)?;
        if !access.ignore_restrictions
            && let Some(name) = quest
        {
            access.quest_allowed = self
                .npcs
                .portal_quest_allowed(actor, name, self.tick)
                .map_err(|_| PortalError::Quest)?;
        }
        Ok(access)
    }

    fn deny_traversal(
        &mut self,
        binding: CharacterBinding,
        error: PortalError,
        explicit_use: bool,
    ) {
        self.portals
            .events
            .push_back(PortalServiceEvent::TraversalDenied {
                binding,
                error,
                explicit_use,
            });
    }

    pub(in crate::kernel) fn process_portal_traversal(&mut self) {
        let mut sweeps = std::mem::take(&mut self.portals.sweep);
        for sweep in sweeps.drain(..) {
            let Some(binding) = self.characters.entered_binding(sweep.actor) else {
                continue;
            };
            if self.portals.traversals.contains_key(&sweep.actor) {
                continue;
            }
            let Some(portal) = self.crossed_portal(sweep) else {
                self.portals.touches.remove(&sweep.actor);
                continue;
            };
            if self.portals.events.len() >= self.portals.capacity
                || self.portals.traversals.len() >= self.portals.capacity
                || self.portals.touches.insert(sweep.actor, portal) == Some(portal)
            {
                continue;
            }
            if let Err(error) = self.begin_traversal(binding, portal, false) {
                self.deny_traversal(binding, error, false);
            }
        }
        self.portals.sweep = sweeps;
        if self.portals.traversals.is_empty() {
            return;
        }
        let mut requests = std::mem::take(&mut self.portals.traversal_work);
        requests.extend(self.portals.traversals.keys().copied());
        for actor in requests.drain(..) {
            if self.portals.events.len() >= self.portals.capacity {
                break;
            }
            let mut request = self
                .portals
                .traversals
                .remove(&actor)
                .expect("queued traversal");
            if self.characters.entered_binding(actor) != Some(request.binding) {
                if let Some(approach) = request.approach {
                    approach.stop(&mut self.world, actor);
                }
                continue;
            }
            match self.advance_traversal(&mut request) {
                Ok(false) => {
                    self.portals.traversals.insert(actor, request);
                }
                Ok(true) => {}
                Err(error) => {
                    if let Some(approach) = request.approach {
                        approach.stop(&mut self.world, actor);
                    }
                    self.deny_traversal(request.binding, error, request.explicit_use);
                }
            }
        }
        self.portals.traversal_work = requests;
    }

    fn crossed_portal(&self, sweep: PortalSweep) -> Option<EntityId> {
        let (before_block, after_block) = (
            (sweep.before.0.0 >> 16) as u16,
            (sweep.after.0.0 >> 16) as u16,
        );
        let geometry = self.world.geometry()?;
        let body = self.world.body(sweep.actor).ok()?;
        let shape = body.collision_shape()?;
        let radius = shape.horizontal_radius();
        let height = shape.height();
        let blocks = [
            Some(before_block),
            (after_block != before_block).then_some(after_block),
        ];
        blocks
            .into_iter()
            .flatten()
            .filter_map(|block| self.portals.triggers.get(&block))
            .flatten()
            .filter_map(|&id| self.portals.anchors.get(&id).map(|anchor| (id, anchor)))
            .filter_map(|(id, anchor)| {
                let cell = anchor.position.cell;
                let in_frame = |(other, point): (CellId, Vec3)| {
                    Some(point + geometry.frame_offset(cell, other.0).ok()?)
                };
                let a = in_frame(sweep.before)?;
                let b = in_frame(sweep.after)?;
                let center = Vec3::new(
                    anchor.position.origin[0],
                    anchor.position.origin[1],
                    anchor.position.origin[2],
                );
                let delta = b - a;
                let t = ((center - a).dot(delta) / delta.length_squared().max(f32::EPSILON))
                    .clamp(0.0, 1.0);
                let closest = a + delta * t;
                let target = self.world.body(id).ok()?.collision_shape()?;
                let distance = bace_emotes::cylinder_distance(
                    bace_emotes::SignalCylinder {
                        position: closest,
                        radius,
                        height,
                    },
                    bace_emotes::SignalCylinder {
                        position: center,
                        radius: target.horizontal_radius(),
                        height: target.height(),
                    },
                )
                .ok()?;
                if distance > 0.0 {
                    return None;
                }
                let up = Vec3::new(0.0, 0.0, 0.2);
                self.world
                    .segment_clear(CellId(cell), closest + up, center + up, Some(id.0))
                    .ok()
                    .filter(|clear| *clear)
                    .map(|_| (t, id))
            })
            .min_by(|left, right| left.0.total_cmp(&right.0).then(left.1.cmp(&right.1)))
            .map(|(_, id)| id)
    }

    /// ACE Portal.OnCollideObject and explicit Use both enter OnActivate.
    /// Let the existing VM finish Use including any durable quest work before
    /// reserving the player. Retries never restart a selected set.
    fn prepare_traversal_emotes(
        &mut self,
        request: &mut PendingTraversal,
    ) -> Result<bool, PortalError> {
        use bace_entity::{PropertyFamily, PropertyValue};
        let portal = EntityId(request.anchor.entity);
        let actor = request.binding.actor;
        let Some((on_use, on_portal)) = self.npcs.portal_categories(portal) else {
            return Ok(false);
        };
        if self.portals.reserved(portal) {
            return Ok(false);
        }
        let int = |id| match self
            .world
            .properties(portal)?
            .get(PropertyFamily::Int, id)?
        {
            PropertyValue::Int(value) => Some(*value),
            _ => None,
        };
        if int(119) == Some(0) {
            return Err(PortalError::Invalid);
        }
        let use_response = int(83).unwrap_or(2) & 2 != 0;
        let invocation = |kernel: &mut Kernel, category| {
            kernel
                .npcs
                .monster_emote_invocation(
                    portal,
                    actor,
                    bace_emotes::NativeTrigger {
                        category,
                        ..Default::default()
                    },
                )
                .map_err(|_| PortalError::Capacity)?
                .ok_or(PortalError::MissingAssets)
        };
        if on_use && use_response && !request.use_started {
            let inv = invocation(self, 7)?;
            match self.start_npc_emote(
                inv.actor,
                inv.target,
                inv.trigger,
                inv.event,
                inv.operation,
                false,
            ) {
                Ok(entered) => {
                    request.use_started = true;
                    if entered {
                        return Ok(false);
                    }
                }
                Err(bace_emotes::NativeError::Busy | bace_emotes::NativeError::Capacity) => {
                    return Ok(false);
                }
                Err(_) => return Err(PortalError::Invalid),
            }
        }
        if on_portal && request.on_portal.is_none() {
            request.on_portal = Some(invocation(self, 4)?);
        }
        Ok(true)
    }

    fn advance_traversal(&mut self, request: &mut PendingTraversal) -> Result<bool, PortalError> {
        let actor = request.binding.actor;
        let portal = EntityId(request.anchor.entity);
        let anchor = self.traversal_anchor(portal)?;
        if !Arc::ptr_eq(&request.anchor, &anchor) {
            return Err(PortalError::Conflict);
        }
        if self.tick.saturating_sub(request.started) >= APPROACH_TICKS
            || !self
                .world
                .actor_state(actor)
                .is_ok_and(|(_, pose)| pose.epoch() == request.epoch)
        {
            return Err(PortalError::OutOfRange);
        }
        if let Some(approach) = request.approach.as_mut() {
            if !self.portal_in_use_range(actor, &anchor) {
                approach
                    .advance(&mut self.world, actor, portal, anchor.use_radius.max(0.0))
                    .map_err(|_| PortalError::OutOfRange)?;
                return Ok(false);
            }
            request
                .approach
                .take()
                .expect("active portal approach")
                .stop(&mut self.world, actor);
        }
        if (request.explicit_use || request.started != self.tick)
            && !super::super::world_use::within_use_radius(
                &self.world,
                actor,
                portal,
                anchor.use_radius.max(0.0) + 0.5,
            )
            .unwrap_or(false)
        {
            return Err(PortalError::OutOfRange);
        }
        self.check_traversal(actor, &anchor)?;
        let destination = anchor.destination.ok_or(PortalError::NoLink)?;
        if self
            .world
            .geometry()
            .is_some_and(|geometry| geometry.cell(destination.cell).is_none())
        {
            let block = (destination.cell >> 16) as u16;
            if self.region_residency.state(block).is_none() {
                match self.request_region(block, false) {
                    Ok(_) | Err(crate::ResidencyError::Capacity) => {}
                    Err(_) => return Err(PortalError::MissingAssets),
                }
            }
            return Ok(false);
        }
        let movement = self.portal_teleport(actor, destination)?;
        let last_portal = (anchor.restrictions & 0x20 == 0)
            .then_some(anchor.original_template.unwrap_or(anchor.template));
        if last_portal.is_some()
            && self
                .portals
                .links
                .get(&actor)
                .is_none_or(|links| links.revision() == u64::MAX)
        {
            return Err(PortalError::Invalid);
        }
        let clears_recall_restriction = anchor.clears_recall_restriction
            && self.world.properties(actor).is_some_and(|properties| {
                properties.get(bace_entity::PropertyFamily::Bool, 107)
                    == Some(&bace_entity::PropertyValue::Bool(true))
            });
        if clears_recall_restriction {
            self.world
                .properties(actor)
                .ok_or(PortalError::Invalid)?
                .propose(bace_entity::PropertyFamily::Bool, 107, None)
                .map_err(|_| PortalError::Invalid)?;
        }
        if !self.prepare_traversal_emotes(request)? {
            return Ok(false);
        }
        let origin = PortalServiceOrigin::Traversal {
            clears_recall_restriction,
            last_portal,
            explicit_use: request.explicit_use,
        };
        match self.stage_owned_portal_request(
            actor,
            request.epoch,
            0,
            origin,
            0,
            PortalServiceEffect::Teleport(vec![movement]),
            None,
        ) {
            Ok(()) => {
                let operation = self.portals.next;
                self.portals
                    .pending
                    .get_mut(&operation)
                    .expect("same-owner staged traversal")
                    .on_portal = request.on_portal.take();
                Ok(true)
            }
            Err(PortalError::Conflict | PortalError::Capacity) => Ok(false),
            Err(error) => Err(error),
        }
    }
}
