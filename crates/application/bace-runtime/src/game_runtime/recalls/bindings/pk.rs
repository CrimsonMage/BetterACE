//! ACE Player.HandleActionEnterPkLite and PKModifier.ActOnUse. Publish the
//! avatar's status to observers, keeping private errors and UseDone private.
use super::*;
use bace_interactions::bindings::PkResponse as R;
use bace_wire::{PropertyValue, SimpleGameEvent as Simple, WeenieError as Error};

fn context(event: &RecallEvent) -> Option<ActionContext> {
    match event {
        RecallEvent::BindingStarted { context, .. }
        | RecallEvent::BindingActionStarted { context, .. }
        | RecallEvent::AltarMotion { context, .. }
        | RecallEvent::PkFinished { context, .. }
        | RecallEvent::Rejected { context, .. }
        | RecallEvent::Cancelled { context } => Some(*context),
        _ => None,
    }
}
impl BindingRuntime {
    pub(in crate::game_runtime::recalls) fn is_pk_event(&self, event: &RecallEvent) -> bool {
        context(event).is_some_and(|c| {
            self.pending.values().any(|p| {
                p.context == c && matches!(p.kind, BindingKind::PkLite | BindingKind::PkAltar)
            })
        })
    }
}

fn response<'a>(
    result: R,
    text: Option<&'a str>,
    actor: EntityId,
    steps: &mut Vec<P<'a>>,
) -> Option<(usize, u32)> {
    let error = |e: Error| P::Simple(Simple::WeenieError(e as u32));
    let chat = |text| P::System { text, chat_type: 0 };
    let message = text.filter(|s| !s.trim().is_empty());
    match result {
        R::EnteredLite | R::Changed(_) => {
            let status = if let R::Changed(status) = result {
                if let Some(text) = message {
                    steps.push(chat(text))
                }
                status
            } else {
                64
            };
            let index = steps.len();
            steps.push(P::Property {
                item: actor,
                property: 134,
                value: PropertyValue::Int(status as i32),
            });
            if result == R::EnteredLite {
                steps.push(error(Error::YouAreNowPKLite))
            }
            return Some((index, status));
        }
        R::NotPermanentNpk => steps.push(error(Error::OnlyNonPKsMayEnterPKLite)),
        R::Busy => steps.push(error(Error::YoureTooBusy)),
        R::Olthoi => steps.push(error(Error::OlthoiCannotInteractWithThat)),
        R::Advocate => steps.push(error(Error::AdvocatesCannotChangePKStatus)),
        R::Recovery => steps.push(error(Error::CannotChangePKStatusWhileRecovering)),
        R::InUse => steps.push(P::Group(bace_wire::GroupEvent::ErrorWithString {
            code: 0x54d,
            text: message.unwrap_or_default(),
        })),
        R::Dissonance => steps.push(error(Error::YouFeelAHarshDissonance)),
        R::Disabled | R::Already | R::LiteRestricted => {
            if let Some(text) = message {
                steps.push(chat(text))
            }
            if result == R::LiteRestricted {
                steps.push(chat("Player Killer Lites may not change their PK status."))
            }
        }
    }
    None
}

impl GameRuntime {
    pub(in crate::game_runtime::recalls) fn project_pk_binding_event(
        &mut self,
        event: &RecallEvent,
    ) -> Result<bool, String> {
        let context = context(event).ok_or("PK event context")?;
        let (&key, p) = self
            .recalls
            .bindings
            .pending
            .iter()
            .find(|(_, p)| p.context == context)
            .ok_or("PK action owner missing")?;
        let actor = context.actor;
        let binding = p.binding;
        let altar = p.kind == BindingKind::PkAltar;
        let terminal = matches!(
            event,
            RecallEvent::PkFinished { .. }
                | RecallEvent::Rejected { .. }
                | RecallEvent::Cancelled { .. }
        );
        if self.binding_session_closing(key)
            || matches!(
                event,
                RecallEvent::Rejected {
                    error: RecallError::Stale,
                    ..
                }
            )
        {
            if terminal {
                self.recalls.bindings.pending.remove(&key);
            }
            return Ok(true);
        }
        if self.visibility.service.pending()
            || self.network_output.len() >= self.limits.messages
            || !self.observer_room(1, 16384)
        {
            return Ok(false);
        }
        if let RecallEvent::AltarMotion { object, motion, .. } = event {
            if !altar || p.object != *object || !matches!(p.phase, BindingPhase::Submitted) {
                return Err("altar action mismatch".into());
            }
            let view = binding_motion_view(Some(*motion as u16));
            let packet = self
                .visibility
                .service
                .project_object_motion(*object, &view)
                .map_err(|e| format!("PK altar motion: {e:?}"))?;
            self.retain_observer_messages(vec![(*object, vec![packet])])?;
            self.recalls
                .bindings
                .pending
                .get_mut(&key)
                .expect("validated altar")
                .phase = BindingPhase::Running;
            return Ok(true);
        }
        let announcement;
        let mut steps = Vec::new();
        let mut motion = None;
        let mut public = None;
        match event {
            RecallEvent::BindingStarted { object, .. }
            | RecallEvent::BindingActionStarted { object, .. } => {
                if altar || *object != actor {
                    return Err("PKLite start mismatch".into());
                }
                let prepared = p.prepared.as_ref().ok_or("PKLite chain missing")?;
                if matches!(event, RecallEvent::BindingStarted { .. }) && prepared.style.is_some() {
                    steps.push(P::PrivateProperty {
                        property: 40,
                        value: PropertyValue::Int(1),
                    });
                    motion = Some(binding_motion_view(None));
                } else {
                    announcement = format!("{} is looking for a fight!", p.name);
                    steps.push(P::System {
                        text: &announcement,
                        chat_type: 0,
                    });
                    public = Some(0);
                    motion = Some(binding_motion_view(Some(0x167)));
                }
            }
            RecallEvent::PkFinished {
                response: result,
                text,
                ..
            } => {
                if let Some((index, status)) = response(*result, text.as_deref(), actor, &mut steps)
                {
                    match self.visibility.service.replace_player_pk_status(
                        actor,
                        key.generation,
                        status,
                    ) {
                        Ok(()) => (),
                        Err(crate::visibility_service::VisibilityServiceError::Capacity) => {
                            return Ok(false);
                        }
                        Err(e) => return Err(format!("PK visibility: {e:?}")),
                    }
                    public = Some(index);
                }
            }
            RecallEvent::Rejected { error, .. } => {
                let error = if *error == RecallError::MovedTooFar {
                    0x498
                } else {
                    Error::YoureTooBusy as u32
                };
                steps.push(P::Simple(Simple::WeenieError(error)));
            }
            RecallEvent::Cancelled { .. } => (),
            _ => return Err("PK correlation mismatch".into()),
        }
        if altar && terminal {
            steps.push(P::Simple(Simple::UseDone(0)))
        }
        if !steps.is_empty() {
            let r = self
                .players
                .replication(actor)
                .filter(|r| r.key == key && r.binding == binding)
                .ok_or("PK canonical owner missing")?;
            let limits = binding_limits(self.limits.message_bytes);
            let mut batch = r
                .events
                .project_inventory_with_actor(
                    binding,
                    &steps,
                    &mut r.item_properties,
                    Some(&mut r.properties),
                    binding_objects(self.limits.message_bytes),
                    limits,
                )
                .map_err(|e| format!("PK action response: {e:?}"))?;
            let mut observers: Vec<_> = public
                .map(|index| batch.messages[index].clone())
                .into_iter()
                .collect();
            if let Some(view) = motion {
                let packet = bace_replication::project_server_motion(
                    actor.0,
                    &view,
                    &mut r.properties,
                    limits,
                )
                .map_err(|e| format!("PKLite motion: {e:?}"))?;
                batch.messages.push(packet.clone());
                observers.push(packet);
            }
            if !observers.is_empty() {
                self.retain_observer_messages(vec![(actor, observers)])?
            }
            self.network_output.push_back(
                crate::game_messages::session_batch_command(key, batch)
                    .map_err(|e| e.to_string())?,
            );
        }
        if terminal {
            self.recalls.bindings.pending.remove(&key);
        } else {
            self.recalls
                .bindings
                .pending
                .get_mut(&key)
                .expect("validated entry")
                .phase = BindingPhase::Running;
        }
        Ok(true)
    }
}
