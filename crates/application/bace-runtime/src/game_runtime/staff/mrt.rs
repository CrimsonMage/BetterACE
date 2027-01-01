//! ACE 47edade3 Player.HandleMRT (Player.cs:663–680) and
//! Player_Properties.cs:1134–1144,1217–1223. Send one public sequence
//! to the wearer and observers. Only the issuer receives the Broadcast.
use super::*;
use bace_gameplay_api::CharacterBinding;
use bace_replication::{
    BatchLimits, EventSequencer, InventoryProjection as P, Sequences, SessionBatch,
};
use bace_wire::{ObjectCodecLimits, PropertyValue};

fn project(
    binding: CharacterBinding,
    enabled: bool,
    counters: &mut Sequences,
    limits: BatchLimits,
) -> Result<SessionBatch, String> {
    let reply = if enabled {
        "Bypass Housing Barriers now set to: True"
    } else {
        "Bypass Housing Barriers now set to: False"
    };
    // Neither message is a GameEvent. Only the player's bool counter moves.
    EventSequencer::new(binding, 0)
        .project_inventory_with_actor(
            binding,
            &[
                P::Property {
                    item: binding.actor,
                    property: 25,
                    value: PropertyValue::Bool(enabled),
                },
                P::System {
                    text: reply,
                    chat_type: 0,
                },
            ],
            &mut BTreeMap::new(),
            Some(counters),
            ObjectCodecLimits {
                max_message_bytes: limits.max_message_bytes,
                max_model_entries: 255,
                max_children: 128,
                max_restrictions: 1024,
                max_motion_commands: 32,
                max_string_bytes: limits.max_string_bytes,
            },
            limits,
        )
        .map_err(|e| format!("MRT projection: {e:?}"))
}

impl GameRuntime {
    pub(super) fn project_house_barriers(
        &mut self,
        binding: CharacterBinding,
        enabled: bool,
        limits: BatchLimits,
    ) -> Result<bool, String> {
        let actor = binding.actor;
        let Some(replica) = self
            .players
            .replication(actor)
            .filter(|r| r.binding == binding)
        else {
            // Never cross a logout and deliver an old toggle to a new session.
            return Ok(true);
        };
        let key = replica.key;
        let mut counters = replica.properties.proposal_copy();
        let batch = project(binding, enabled, &mut counters, limits)?;
        let public = batch.messages[0].clone();
        let command =
            crate::game_messages::session_batch_command(key, batch).map_err(|e| e.to_string())?;
        if !self.observer_room(1, public.bytes.len()) {
            return Ok(false);
        }
        match self
            .visibility
            .service
            .replace_house_barriers(actor, key.generation, enabled)
        {
            Ok(()) => (),
            Err(crate::visibility_service::VisibilityServiceError::Capacity) => return Ok(false),
            Err(e) => return Err(format!("MRT visibility: {e:?}")),
        }
        self.retain_observer_messages(vec![(actor, vec![public])])?;
        self.players
            .replication(actor)
            .expect("same MRT session during projection")
            .properties = counters;
        self.staff.output.push_back(command);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mrt_pinned_public_bool_and_private_reply_are_atomic() {
        use bace_gameplay_api::SessionId;
        use bace_types::{AccountId, EntityId};
        let binding = CharacterBinding {
            actor: EntityId(0x50000123),
            account: AccountId(1),
            session: SessionId(2),
        };
        let limits = BatchLimits {
            max_bytes: 512,
            max_message_bytes: 512,
            max_string_bytes: 256,
            max_messages: 2,
        };
        let mut counters = Sequences::new(8).unwrap();
        assert!(
            project(
                binding,
                true,
                &mut counters,
                BatchLimits {
                    max_bytes: 17,
                    ..limits
                }
            )
            .is_err()
        );
        for (enabled, sequence, reply) in [
            (true, 0, "Bypass Housing Barriers now set to: True"),
            (false, 1, "Bypass Housing Barriers now set to: False"),
        ] {
            let batch = project(binding, enabled, &mut counters, limits).unwrap();
            let [property, feedback] = batch.messages.as_slice() else {
                panic!("expected MRT pair")
            };
            // GameMessagePublicUpdatePropertyBool.cs writes Bool25 as a UInt32.
            assert_eq!(property.queue, 9);
            assert_eq!(
                property.bytes,
                [
                    0xd2,
                    2,
                    0,
                    0,
                    sequence,
                    0x23,
                    1,
                    0,
                    0x50,
                    25,
                    0,
                    0,
                    0,
                    u8::from(enabled),
                    0,
                    0,
                    0
                ]
            );
            assert_eq!(feedback.queue, 9);
            let mut reader = bace_wire::Reader::new(&feedback.bytes);
            assert_eq!(
                reader.u32(),
                Ok(bace_wire::opcode::GameMessageOpcode::ServerMessage.0)
            );
            assert_eq!(reader.string16(255).unwrap(), reply);
            assert_eq!(reader.u32(), Ok(0));
        }
    }
}
