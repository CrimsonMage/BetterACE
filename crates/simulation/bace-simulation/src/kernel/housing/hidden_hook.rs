//! Pinned Hook.CheckUseRequirements and Hooker.CheckUseRequirements.
//! Hidden activation never opens the underlying container for withdrawal.
use super::*;
use crate::{HousingDecision, HousingInteraction, HousingRegistration};
use bace_gameplay_api::{CastOrigin, CastRequest, HousingRejection as E};

// Hook.CheckUseRequirements redirects to the mounted object. Books inherit
// the ordinary item requirements. Only Hooker adds House.HasPermission.
pub(super) fn mounted_access(
    registration: &HousingRegistration,
    binding: bace_gameplay_api::CharacterBinding,
    kind: u32,
    monarch: Option<EntityId>,
) -> bool {
    let state = &registration.state;
    !state.hooks_visible
        && state.owner.is_some()
        && (kind == 8
            || kind == 64
                && (registration.owner_account == Some(binding.account.0)
                    || state.permits(binding.actor, false)
                    || monarch.is_some_and(|id| state.permits_allegiance(id, false))))
}

fn select(
    source: &bace_content::WeenieV1,
    mut draw: impl FnMut() -> Result<f64, E>,
) -> Result<usize, E> {
    use bace_emotes::{NativeProgram, NativeTrigger};
    let program = NativeProgram::prepare(source.properties.emotes.clone(), Default::default())
        .map_err(|_| E::Requirements)?;
    let mut trigger = NativeTrigger {
        category: 7,
        ..Default::default()
    };
    for _ in 0..8 {
        let i = program
            .select(&trigger, Some(draw()?))
            .map_err(|_| E::Requirements)?
            .ok_or(E::Requirements)?;
        let actions = &source.properties.emotes[i].actions;
        if let [a] = actions.as_slice()
            && a.r#type == 67
            && a.delay == 0.
        {
            trigger.category = 32;
            trigger.quest = Some(a.message.clone().ok_or(E::Requirements)?);
            continue;
        }
        if actions.is_empty()
            || actions.len() > 16
            || actions.iter().any(|a| {
                !(0.0..=2.).contains(&a.delay)
                    || match a.r#type {
                        5 | 52 => a.motion.is_none(),
                        9 => a.sound.is_none(),
                        13 | 18 => a.message.as_ref().is_none_or(|m| m.len() > 1024),
                        19 => a.spell_id.is_none() || a.delay != 0.,
                        _ => true,
                    }
            })
            || actions.iter().filter(|a| a.r#type == 19).count() > 1
        {
            return Err(E::Requirements);
        }
        return Ok(i);
    }
    Err(E::Capacity)
}

impl Kernel {
    pub(super) fn activate_hidden_hook(
        &mut self,
        context: ActionContext,
        registration: &HousingRegistration,
        revision: u64,
        interaction: &HousingInteraction,
    ) -> Result<HousingDecision, E> {
        let HousingInteraction::HiddenHook {
            hook,
            item,
            revision: item_revision,
            source,
            requirements,
            mansion,
            spells,
        } = interaction
        else {
            return Err(E::Requirements);
        };
        let state = &registration.state;
        let block = ((hook.id.0 >> 12) & 0xffff) as u16;
        if !matches!(hook.kind, HouseContainerKind::Hook { .. })
            || hook.house != state.house
            || state.hooks_visible
            || state.owner.is_none()
            || registration.owner_account.is_none()
            || !self.housing.matches_generation(state.house, state.generation, registration.owner_account)
            || self.region_content_heads.get(&block).is_none_or(|(_,r,_)| *r != revision)
            || self.inventory.item(hook.id).is_none_or(|i| i.template != hook.template)
            || self.inventory.item(*item).is_none_or(|i| {
                i.revision != *item_revision
                    || i.template != source.weenie_id
                    || !matches!(i.place, bace_inventory::ItemPlace::Contained {container,equipped:0,..} if container == hook.id)
            })
        {
            return Err(E::StaleView);
        }
        if self.housing.reserved(state.house)
            || self.inventory.reserved(hook.id)
            || self.inventory.reserved(*item)
            || self.inventory.reserved(context.actor)
            || self.characters.reserved(context.actor)
            || self.world.is_in_portal_transit(context.actor)
        {
            return Err(E::DurabilityPending);
        }
        self.authorize_world_use(context, hook.id, f64::from(hook.use_radius_mm) / 1000.)
            .map_err(|_| E::OutOfRange)?;
        state.validate()?;
        // ACE Hook.CheckUseRequirements applies this before redirecting use.
        // A Hooker by itself is an ordinary object and has no such gate.
        if self
            .social_presence(context.actor)
            .is_some_and(|p| p.olthoi)
        {
            return Err(E::Olthoi);
        }
        let monarch = self.allegiance_relation(context.actor).map(|a| a.monarch);
        let binding = bace_gameplay_api::CharacterBinding {
            actor: context.actor,
            account: context.account,
            session: context.session,
        };
        if !mounted_access(registration, binding, source.weenie_type, monarch) {
            return Err(E::AccessDenied);
        }
        self.check_inventory_item_activation(context.actor, requirements)
            .map_err(|_| E::Requirements)?;
        if source.weenie_type == 8 {
            return Ok(HousingDecision::HiddenHook(None));
        }
        if !*mansion
            && source
                .properties
                .ints
                .iter()
                .any(|p| p.id == 197 && matches!(p.value, 4 | 32))
        {
            return Err(E::AccessDenied);
        }
        let event = (u64::from(context.actor.0) << 32) | u64::from(context.sequence);
        let mut stream = self
            .combat
            .healing_stream(event)
            .map_err(|_| E::Requirements)?
            .fork(b"hook-use", u64::from(hook.id.0))
            .map_err(|_| E::Requirements)?;
        let selected = select(source, || {
            Ok((stream.next_u64().map_err(|_| E::Capacity)? >> 11) as f64 / (1_u64 << 53) as f64)
        })?;
        if let Some(spell) = source.properties.emotes[selected]
            .actions
            .iter()
            .find(|a| a.r#type == 19)
            .and_then(|a| a.spell_id)
        {
            let definition = spells
                .iter()
                .find(|d| d.spell.spell.id == spell as u32)
                .ok_or(E::Requirements)?;
            self.prepare_instant_object_caster(hook.id, source)
                .map_err(|_| E::Requirements)?;
            self.magic
                .register_instant_definition(definition.clone(), vec![])
                .map_err(|_| E::Requirements)?;
            self.cast_from_server(
                CastOrigin::Emote {
                    actor: hook.id,
                    event,
                    instant: true,
                },
                CastRequest::Targeted {
                    target: context.actor,
                    spell: spell as u32,
                },
            )
            .map_err(|_| E::Requirements)?;
        }
        Ok(HousingDecision::HiddenHook(Some(selected)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_content::{Emote, EmoteAction, WeenieV1};
    #[test]
    fn hidden_hook_uses_authored_probability_and_rejects_partial_quest_scripts() {
        let action = |sound| EmoteAction {
            r#type: 9,
            sound: Some(sound),
            ..Default::default()
        };
        let mut source = WeenieV1 {
            schema_version: 1,
            weenie_id: 500,
            class_name: "hook".into(),
            weenie_type: 64,
            last_modified: None,
            properties: Default::default(),
        };
        source.properties.emotes = vec![
            Emote {
                category: 7,
                probability: 0.5,
                actions: vec![action(1)],
                ..Default::default()
            },
            Emote {
                category: 7,
                probability: 1.,
                actions: vec![action(2)],
                ..Default::default()
            },
        ];
        assert_eq!(select(&source, || Ok(0.49)), Ok(0));
        assert_eq!(select(&source, || Ok(0.5)), Ok(1));
        source.properties.emotes[0].actions.push(EmoteAction {
            r#type: 21,
            ..Default::default()
        });
        assert!(select(&source, || Ok(0.)).is_err());
    }
}
