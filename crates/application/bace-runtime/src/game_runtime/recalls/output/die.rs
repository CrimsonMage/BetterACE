//! Countdown speech shares the actor's visibility recipient set. The
//! dying player gets a local copy, or a private busy notice on rejection.
use super::*;
impl GameRuntime {
    pub(super) fn project_die_message(
        &mut self,
        context: ActionContext,
        speech: Option<&str>,
    ) -> Result<bool, String> {
        let Some((key, binding)) = self.players.entered_bindings().find(|(_, b)| {
            b.actor == context.actor && b.session == context.session && b.account == context.account
        }) else {
            return Ok(true);
        };
        let Some(session) = self
            .sessions
            .get(&key)
            .filter(|s| !s.terminated && !s.disconnected)
        else {
            return Ok(true);
        };
        if self.network_output.len() >= self.limits.messages
            || self.visibility.service.pending()
            || !self.observer_room(1, 8192)
        {
            return Ok(false);
        }
        if let Some(text) = speech {
            let Some(loading) = &session.loading else {
                return Ok(true);
            };
            let bytes = bace_wire::ChatMessage::Speech {
                text,
                sender_name: &loading.loaded.player.player.name,
                sender_id: context.actor.0,
                chat_type: 2,
            }
            .encode()
            .map_err(|e| format!("die speech: {e:?}"))?;
            self.retain_observer_messages(vec![(
                context.actor,
                vec![bace_replication::ReplicationMessage {
                    queue: 9,
                    bytes: bytes.clone(),
                }],
            )])?;
            self.network_output
                .push_back(NetworkCommand::SendOrderedBatch {
                    key,
                    messages: vec![(9, bytes)],
                });
        } else {
            let r = self
                .players
                .replication(context.actor)
                .ok_or("die canonical recipient missing")?;
            let limits = crate::game_runtime::entry::entry_limits(self.limits.message_bytes);
            let batch = r
                .events
                .project_inventory(
                    binding,
                    &[P::Simple(SimpleGameEvent::WeenieError(0x1d))],
                    &mut r.item_properties,
                    limits.objects,
                    limits.batch,
                )
                .map_err(|e| format!("die busy output: {e:?}"))?;
            self.network_output.push_back(
                crate::game_messages::session_batch_command(key, batch)
                    .map_err(|e| e.to_string())?,
            );
        }
        Ok(true)
    }
}
