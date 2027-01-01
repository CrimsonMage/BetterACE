//! ACE 47edade3 Player.OnTalk and GameActionTalkDirect. Only a validated
//! local utterance or a live direct target can start one of these scripts.
use super::*;
use bace_entity::{PropertyFamily, PropertyValue};

impl Kernel {
    pub(in crate::kernel) fn social_in_range(&self, a: EntityId, b: EntityId, range: f32) -> bool {
        let (Ok((ac, ap)), Ok((bc, bp))) = (self.world.actor_state(a), self.world.actor_state(b))
        else {
            return false;
        };
        let ai = ac.0 & 0xffff >= 0x100;
        let bi = bc.0 & 0xffff >= 0x100;
        if ai != bi || ai && ac.0 >> 16 != bc.0 >> 16 {
            return false;
        }
        let mut d = ap.position() - bp.position();
        if !ai {
            d.x += (((ac.0 >> 24) & 255) as f32 - ((bc.0 >> 24) & 255) as f32) * 192.0;
            d.y += (((ac.0 >> 16) & 255) as f32 - ((bc.0 >> 16) & 255) as f32) * 192.0;
        }
        d.length_squared() <= range * range
    }
    pub(super) fn local_npc_listeners(&mut self, actor: EntityId, text: &str) {
        let mut cursor = EntityId(0);
        while let Some(&source) = self.npcs.listeners.range(cursor..).next() {
            if self.social_in_range(actor, source, 30.) && self.npc_can_hear(actor, source) {
                self.start_npc_dialogue(source, actor, 24, text.to_owned());
            }
            let Some(next) = source.0.checked_add(1) else {
                break;
            };
            cursor = EntityId(next);
        }
    }
    fn npc_can_hear(&self, actor: EntityId, source: EntityId) -> bool {
        let (Ok((a, _)), Ok((b, _))) = (
            self.world.actor_state(actor),
            self.world.actor_state(source),
        ) else {
            return false;
        };
        !self.world.is_in_portal_transit(actor)
            && !self.world.actor_region_dormant(source)
            && !self.world.is_in_portal_transit(source)
            && self
                .world
                .combatant(source)
                .is_some_and(|c| c.health() != 0 && !c.profile().player)
            && (a == b || self.world.cells_share_visibility(a, b).unwrap_or(false))
    }
    pub(super) fn direct_npc_message(
        &mut self,
        actor: EntityId,
        source: EntityId,
        text: String,
    ) -> Result<(), E> {
        if !self.npc_can_hear(actor, source) {
            self.emit_chat_error(actor, 0x52b, None);
            return Err(E::Offline);
        }
        if self
            .social
            .directory
            .presence(actor)
            .ok_or(E::Missing)?
            .gagged
        {
            self.emit_gag_error(actor);
            return Err(E::Gagged);
        }
        if text.encode_utf16().count() > 255 || text.contains('\0') {
            return Err(E::Invalid);
        }
        let Some(PropertyValue::String(name)) = self
            .world
            .properties(source)
            .and_then(|p| p.get(PropertyFamily::String, 1))
        else {
            return Err(E::Missing);
        };
        self.social.events.push_back(SocialEvent::System {
            recipient: actor,
            text: format!("You tell {name}, \"{text}\""),
            chat_type: 4,
        });
        self.start_npc_dialogue(source, actor, 38, text);
        Ok(())
    }
    fn start_npc_dialogue(
        &mut self,
        source: EntityId,
        actor: EntityId,
        category: u32,
        text: String,
    ) {
        let trigger = bace_emotes::NativeTrigger {
            category,
            quest: Some(text),
            ..Default::default()
        };
        let result = self.start_npc_branch(source, actor, trigger);
        // Busy NPCs decline an external invocation. A genuine routing failure
        // must not make the server send the accepted chat a second time.
        if let Err(e) = result
            && e != E::Busy
        {
            self.emit_chat_error(actor, 0x52b, None);
        }
    }
}
