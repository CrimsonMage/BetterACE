//! Retail Use submits an object identity and sequence to the simulation owner.
use super::*;
use crate::game_runtime::inventory::InventoryIngress;
use bace_gameplay_api::ActionContext;
use bace_simulation::{Command, PortalResolution, PortalResolutionCommand};
use bace_transport::ReceivedMessage;
use bace_wire::{GameActionEnvelope, InventoryAction, InventoryRequest, opcode::GameActionType};
use std::sync::mpsc::TrySendError;

#[cfg(test)]
mod tests;

impl GameRuntime {
    pub(super) fn project_traversal_result(
        &mut self,
        binding: bace_gameplay_api::CharacterBinding,
        result: Result<(), bace_interactions::PortalError>,
        explicit_use: bool,
    ) -> Result<bool, String> {
        use bace_interactions::PortalError as Error;
        use bace_wire::WeenieError;
        let error = match result {
            Ok(()) => Some(WeenieError::ITeleported),
            Err(Error::PkRecent) => Some(WeenieError::YouHaveBeenInPKBattleTooRecently),
            Err(Error::RecentTeleport) => Some(WeenieError::YouHaveBeenTeleportedTooRecently),
            Err(Error::Protected) => Some(WeenieError::PlayersMayNotUsePortal),
            Err(Error::TooLow) => Some(WeenieError::YouAreNotPowerfulEnoughToUsePortal),
            Err(Error::TooHigh) => Some(WeenieError::YouAreTooPowerfulToUsePortal),
            Err(Error::PkRestricted) => Some(WeenieError::PKsMayNotUsePortal),
            Err(Error::PkLiteRestricted) => Some(WeenieError::PKLiteMayNotUsePortal),
            Err(Error::NonPkRestricted) => Some(WeenieError::NonPKsMayNotUsePortal),
            Err(Error::OlthoiRestricted) => Some(WeenieError::OlthoiMayNotUsePortal),
            Err(Error::OnlyOlthoi) => Some(WeenieError::OnlyOlthoiMayUsePortal),
            Err(Error::Vitae) => Some(WeenieError::YouMayNotUsePortalWithVitae),
            Err(Error::NewAccount) => Some(WeenieError::YouMustBeTwoWeeksOldToUsePortal),
            Err(Error::Entitlement) => Some(WeenieError::MustPurchaseThroneOfDestinyToUsePortal),
            Err(Error::Advocate) => Some(WeenieError::YouMustBeAnAdvocateToUsePortal),
            Err(Error::Quest) => Some(WeenieError::YouMustCompleteQuestToUsePortal),
            Err(_) => None,
        };
        self.project_travel_result(binding, error, explicit_use)
    }

    pub(super) fn project_travel_result(
        &mut self,
        binding: bace_gameplay_api::CharacterBinding,
        error: Option<bace_wire::WeenieError>,
        explicit_use: bool,
    ) -> Result<bool, String> {
        use bace_replication::InventoryProjection as P;
        use bace_wire::SimpleGameEvent;
        let mut steps = Vec::with_capacity(2);
        if let Some(error) = error {
            steps.push(P::Simple(SimpleGameEvent::WeenieError(error as u32)));
        }
        if explicit_use {
            steps.push(P::Simple(SimpleGameEvent::UseDone(0)));
        }
        let Some(replica) = self.players.replication(binding.actor) else {
            return Ok(true);
        };
        let key = replica.key;
        if steps.is_empty()
            || replica.binding != binding
            || self
                .sessions
                .get(&key)
                .is_none_or(|session| session.disconnected || session.terminated)
        {
            return Ok(true);
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(false);
        }
        let batch = replica
            .events
            .project_inventory(
                binding,
                &steps,
                &mut replica.item_properties,
                bace_wire::ObjectCodecLimits {
                    max_message_bytes: self.limits.message_bytes,
                    max_model_entries: 255,
                    max_children: 255,
                    max_restrictions: 1024,
                    max_motion_commands: 4096,
                    max_string_bytes: 4096,
                },
                bace_replication::BatchLimits {
                    max_messages: 2,
                    max_bytes: self.limits.message_bytes,
                    max_message_bytes: self.limits.message_bytes,
                    max_string_bytes: 4096,
                },
            )
            .map_err(|error| format!("portal result projection: {error:?}"))?;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|message| (message.queue, message.bytes))
                    .collect(),
            });
        Ok(true)
    }

    pub(in crate::game_runtime) fn handle_authored_portal_message(
        &mut self,
        key: SessionKey,
        message: &ReceivedMessage,
    ) -> Result<InventoryIngress, String> {
        let Ok(envelope) = GameActionEnvelope::decode(&message.bytes, self.limits.message_bytes)
        else {
            return Ok(InventoryIngress::Unsupported);
        };
        if envelope.action != GameActionType::Use {
            return Ok(InventoryIngress::Unsupported);
        }
        let request = InventoryRequest::decode(
            envelope.action,
            envelope.payload,
            self.limits.message_bytes,
            0,
        )
        .map_err(|error| format!("portal Use request: {error:?}"))?;
        let InventoryAction::Use(id) = request.action else {
            return Ok(InventoryIngress::Unsupported);
        };
        let portal = EntityId(id);
        if !self.portals.summoned_anchors.contains(&portal)
            && self
                .world
                .as_ref()
                .is_none_or(|world| !world.regions.is_active_portal(portal))
        {
            return Ok(InventoryIngress::Unsupported);
        }
        let Some(session) = self.sessions.get(&key) else {
            return Ok(InventoryIngress::Blocked);
        };
        let Some(loading) = session.loading.as_ref() else {
            return Ok(InventoryIngress::Unsupported);
        };
        let binding = loading.loaded.binding;
        if self.draining
            || session.terminated
            || session.disconnected
            || !self.players.entered(binding.actor)
            || self.portals.controls.len() >= 64
            || self
                .portals
                .controls
                .values()
                .any(|control| control.actor() == binding.actor)
        {
            return Ok(InventoryIngress::Blocked);
        }
        if binding.account != session.account.id || binding.session.0 != key.generation {
            return Err("portal Use session binding mismatch".into());
        }
        let correlation = self.token()?;
        let resolution = PortalResolution::Use {
            context: ActionContext {
                actor: binding.actor,
                account: binding.account,
                session: binding.session,
                sequence: message.sequence,
            },
            portal,
        };
        match self
            .simulation
            .input()
            .try_submit(Command::PortalResolution(PortalResolutionCommand {
                correlation,
                resolution: resolution.clone(),
            })) {
            Ok(()) => {
                self.portals.controls.insert(correlation, resolution);
                Ok(InventoryIngress::Accepted)
            }
            Err(TrySendError::Full(_)) => Ok(InventoryIngress::Blocked),
            Err(TrySendError::Disconnected(_)) => Err("portal Use owner channel closed".into()),
        }
    }
}
