//! PKModifier.ActOnUse and Player.HandleActionEnterPkLite, pinned ACE.
//! Only the simulation owns the range, cooldown, motion and PK state.
use super::*;
use crate::recalls::{PendingBinding, PreparedBindingObject};
use bace_interactions::bindings::{PkAccess, PkAltar, PkResponse as Response};

impl Kernel {
    pub(super) fn pk_access(
        &self,
        actor: EntityId,
        altar: Option<EntityId>,
    ) -> Result<PkAccess, RecallError> {
        let state = self
            .player_death_state(actor)
            .ok_or(RecallError::MissingAssets)?;
        let live = self
            .live_portal_access(actor)
            .map_err(|_| RecallError::MissingAssets)?;
        let flag = |key| {
            self.world.properties(actor).is_some_and(|p| {
                matches!(
                    p.get(bace_entity::PropertyFamily::Bool, key),
                    Some(bace_entity::PropertyValue::Bool(true))
                )
            })
        };
        let now = self.social.epoch as f64 + self.tick as f64 / 30.;
        Ok(PkAccess {
            status: state.pk_status,
            level: state.pk_level,
            recovering: state.pk_respite_elapsed.is_some(),
            busy: self.recall_access(actor)?.busy
                || self.player_death_pending(actor)
                || self.world.combatant(actor).is_none_or(|c| c.health() == 0),
            olthoi: self
                .social_presence(actor)
                .map_or(live.olthoi, |p| p.olthoi),
            advocate: live.advocate || flag(21) || flag(43),
            forced_server: self.death_policy.pk_server || self.death_policy.pkl_server,
            altar_busy: altar.is_some_and(|object| {
                self.recalls
                    .pending_bindings
                    .iter()
                    .any(|(id, p)| *id != actor && p.object == object)
            }),
            elapsed_since_kill: state.last_pk_kill.map(|kill| now - kill),
        })
    }
    pub(super) fn pk_finished(
        &mut self,
        context: ActionContext,
        response: Response,
        text: Option<Arc<str>>,
    ) {
        self.recalls.events.push_back(RecallEvent::PkFinished {
            context,
            response,
            text,
        });
    }
    pub(super) fn start_altar(
        &mut self,
        context: ActionContext,
        object: &PreparedBindingObject,
        altar: &PkAltar,
    ) -> Result<(), RecallError> {
        let player = self.pk_access(context.actor, Some(object.entity))?;
        let (animation, response) = match altar.activate(player) {
            Ok(action) => action,
            Err(reason) => {
                let message = match reason {
                    Response::Disabled | Response::LiteRestricted => {
                        Some(altar.unavailable.clone())
                    }
                    Response::InUse => Some(altar.name.clone()),
                    Response::Already => Some(altar.already.clone()),
                    _ => None,
                };
                self.pk_finished(context, reason, message);
                return Ok(());
            }
        };
        let due = self
            .tick
            .checked_add(animation.ticks)
            .ok_or(RecallError::Invalid)?;
        let start_epoch = self
            .world
            .actor_state(context.actor)
            .map_err(|_| RecallError::Stale)?
            .1
            .epoch();
        self.recalls.pending_bindings.insert(
            context.actor,
            PendingBinding {
                gem: None,
                context,
                object: object.entity,
                due,
                start_epoch,
                // The altar, not the player, plays this motion.
                motion_owner: 0,
                action_sequence: 0,
                action_started: true,
                action_announced: true,
                completed: None,
                pk: Some(response),
            },
        );
        self.recalls.events.push_back(RecallEvent::AltarMotion {
            context,
            object: object.entity,
            motion: animation.motion,
        });
        Ok(())
    }
    pub(super) fn complete_pk_binding(
        &mut self,
        context: ActionContext,
        object: EntityId,
        response: Response,
    ) -> Result<(), RecallError> {
        let actor = context.actor;
        if !self.characters.binding_matches(CharacterBinding {
            actor,
            account: context.account,
            session: context.session,
        }) {
            return Err(RecallError::Stale);
        }
        if self.characters.reserved(actor) || self.player_death_pending(actor) {
            return Err(RecallError::Busy);
        }
        let mut live = self.pk_access(actor, (object != actor).then_some(object))?;
        // Our own pending binding is busy by definition. Reject interruption
        // by death, a portal, or another action before touching the revision.
        live.busy = self.world.is_in_portal_transit(actor)
            || self.world.combatant(actor).is_none_or(|c| c.health() == 0)
            || self.magic.busy(actor)
            || self.portals.reserved(actor)
            || self.combat.active(actor);
        let (status, level, text) = if object == actor {
            if let Err(reason) = live.enter_lite() {
                self.pk_finished(context, reason, None);
                return Ok(());
            }
            if self.pk_overlap(actor, 64)? {
                self.pk_finished(context, Response::Busy, None);
                return Ok(());
            }
            (64, 0, None)
        } else {
            let object = self
                .recalls
                .bindings
                .get(&object)
                .ok_or(RecallError::Stale)?;
            if !self.binding_in_range(actor, object)? {
                return Err(RecallError::MovedTooFar);
            }
            let altar = object.altar.as_deref().ok_or(RecallError::Invalid)?;
            if response == Response::Dissonance {
                self.pk_finished(context, response, None);
                return Ok(());
            }
            let reason = match altar.activate(live) {
                Ok((_, r)) | Err(r) => r,
            };
            if response != reason {
                self.pk_finished(
                    context,
                    if reason == Response::Dissonance {
                        reason
                    } else {
                        Response::Busy
                    },
                    None,
                );
                return Ok(());
            }
            let Response::Changed(status) = response else {
                return Err(RecallError::Invalid);
            };
            if status == 4 && self.pk_overlap(actor, 4)? {
                self.pk_finished(context, Response::Busy, None);
                return Ok(());
            }
            (
                status,
                u8::from(status == 4),
                Some(object.use_message.clone()),
            )
        };
        if !self
            .characters
            .touch_auxiliary(actor)
            .map_err(|_| RecallError::Invalid)?
        {
            return Err(RecallError::Busy);
        }
        let state = self
            .player_deaths
            .states
            .get_mut(&actor)
            .expect("validated PK owner");
        state.pk_status = status;
        state.pk_level = level;
        self.synchronize_death_projection(actor);
        self.pk_finished(context, response, text);
        Ok(())
    }

    // ACE's optional SetPositionSimple bump can cross closed doors. A transition
    // that would create a new overlap is refused without moving either actor.
    fn pk_overlap(&self, actor: EntityId, status: u32) -> Result<bool, RecallError> {
        use bace_physics::{CollisionSphere, DynamicSphere};
        let (cell, state) = self
            .world
            .actor_state(actor)
            .map_err(|_| RecallError::Stale)?;
        let body = self.world.body(actor).map_err(|_| RecallError::Stale)?;
        let Some(shape) = body.collision_shape() else {
            return Ok(false);
        };
        for (&other, player) in &self.player_deaths.states {
            if other == actor
                || !bace_physics::players_collide(Some(status), Some(player.pk_status))
                || self.world.is_in_portal_transit(other)
            {
                continue;
            }
            let Ok((other_cell, other_state)) = self.world.actor_state(other) else {
                continue;
            };
            if other_cell != cell {
                continue;
            }
            let other_body = self.world.body(other).map_err(|_| RecallError::Stale)?;
            let Some(other_shape) = other_body.collision_shape() else {
                continue;
            };
            for (sphere, cylinder_height) in
                other_shape.movement_obstacles_at(other_body.collision_heading())
            {
                let obstacle = DynamicSphere {
                    object: other.0,
                    cell: cell.0,
                    player_status: Some(player.pk_status),
                    cylinder_height,
                    sphere: CollisionSphere {
                        center: other_state.position() + sphere.center,
                        radius: sphere.radius,
                    },
                };
                if shape.spheres_at(body.collision_heading()).any(|s| {
                    obstacle.overlaps(CollisionSphere {
                        center: state.position() + s.center,
                        radius: s.radius,
                    })
                }) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}
