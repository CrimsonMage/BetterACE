//! Notify the killer of an accepted lethal hit independently of corpse and
//! reward persistence. ACE Creature_Death.GetDeathMessage selects the damage
//! family's text and sends KillerNotification on the killer's private queue.
use super::*;
use bace_combat::death_messages::{death_message_templates, format_death_message};
use bace_replication::BatchLimits;
use bace_wire::CombatEvent;

impl GameRuntime {
    pub(super) fn project_pve_killer_notice(&mut self, event: &PveEvent) -> Result<bool, String> {
        let PveEvent::KillerNotice {
            killer,
            killer_incarnation,
            victim,
            victim_name,
            blow,
        } = event
        else {
            return Err("PVE killer-notice lane received a different event".into());
        };
        let Some(replica) = self.players.replication(*killer).filter(|replica| {
            replica.key.generation == *killer_incarnation
                && replica.binding.session.0 == *killer_incarnation
        }) else {
            return Ok(true);
        };
        let key = replica.key;
        if self
            .sessions
            .get(&key)
            .is_none_or(|session| session.disconnected || session.terminated)
        {
            return Ok(true);
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(false);
        }

        let templates = death_message_templates(blow.damage_type, blow.critical);
        let mut identity = [0; 16];
        identity[..8].copy_from_slice(&self.bootstrap.world_owner.epoch().to_le_bytes());
        identity[8..].copy_from_slice(&u64::from(victim.0).to_le_bytes());
        let mut stream = self
            .bootstrap
            .random
            .root()
            .event_stream(identity, bace_random::Domain::Combat)
            .and_then(|r| r.fork(b"monster-death-announcement", u64::from(killer.0)))
            .map_err(|error| format!("PVE killer notice stream: {error:?}"))?;
        let choice = stream
            .below(templates.len() as u64)
            .map_err(|error| format!("PVE killer notice selection: {error:?}"))?;
        let text = format_death_message(templates[choice as usize].killer, victim_name, "");
        let batch = replica
            .events
            .project_combat(
                replica.binding,
                &[CombatEvent::KillerNotification(&text)],
                BatchLimits {
                    max_messages: 1,
                    max_bytes: self.limits.message_bytes,
                    max_message_bytes: self.limits.message_bytes,
                    max_string_bytes: 4096,
                },
            )
            .map_err(|error| format!("PVE killer notice projection: {error:?}"))?;
        self.network_output.push_back(
            crate::game_messages::session_batch_command(key, batch)
                .map_err(|error| error.to_string())?,
        );
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_wire::{GameEventEnvelope, Reader, opcode::GameEventType};

    #[tokio::test]
    async fn lethal_notice_preserves_exact_private_text_under_pressure_and_reentry() {
        let (_cluster, _directory, mut runtime, key, binding) =
            crate::game_runtime::portals::tests::output_runtime().await;
        let event = |killer_incarnation| PveEvent::KillerNotice {
            killer: binding.actor,
            killer_incarnation,
            victim: EntityId(0x8000_1000),
            victim_name: "Sparring Golem".into(),
            // ACE Strings uses this general death text for an unmapped type.
            blow: bace_simulation::DeathBlow {
                damage_type: 0x200,
                critical: false,
            },
        };
        let next = runtime
            .players
            .replication(binding.actor)
            .unwrap()
            .events
            .next_sequence();
        let maximum = runtime.limits.messages;
        runtime.limits.messages = 0;
        assert!(
            !runtime
                .project_pve_killer_notice(&event(key.generation))
                .unwrap()
        );
        assert!(
            runtime
                .project_pve_killer_notice(&event(key.generation - 1))
                .unwrap()
        );
        assert!(runtime.network_output.is_empty());
        assert_eq!(
            runtime
                .players
                .replication(binding.actor)
                .unwrap()
                .events
                .next_sequence(),
            next
        );
        runtime.limits.messages = maximum;

        assert!(
            runtime
                .project_pve_killer_notice(&event(key.generation))
                .unwrap()
        );
        let Some(NetworkCommand::SendOrderedBatch {
            key: sent,
            messages,
        }) = runtime.network_output.pop_front()
        else {
            panic!("missing ordered killer notice");
        };
        assert_eq!(sent, key);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].0, 9);
        let event = GameEventEnvelope::decode(&messages[0].1, 128).unwrap();
        assert_eq!(event.sequence, next);
        assert_eq!(event.event, GameEventType::KillerNotification);
        assert_eq!(
            Reader::new(event.payload).string16(64).unwrap(),
            "Sparring Golem died!"
        );
    }
}
