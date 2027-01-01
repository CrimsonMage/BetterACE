//! ACE 47edade3 Player_Inventory.cs:3190–3257 and 3380–3477.
//! Preserve private message order, including errors before or after SaveFailed.
use crate::game_runtime::item_names::{source_number, source_plural};
use bace_replication::InventoryProjection as P;
use bace_simulation::NpcHandInRejection as Reject;
use bace_wire::{
    GroupEvent, InventoryEvent, SocialEvent, WeenieError as Error, WeenieErrorWithString as Named,
};
use std::collections::BTreeMap;

pub(super) fn reject<'a>(
    steps: &mut Vec<P<'a>>,
    item_id: u32,
    target: Option<&'a str>,
    reason: Option<Reject>,
) {
    let named = |code| target.map(|text| P::Group(GroupEvent::ErrorWithString { code, text }));
    let mut error = 0;
    let mut following = None;
    match reason {
        Some(Reject::MissingItem) => {
            steps.push(P::Social(SocialEvent::Transient("Item not found!")))
        }
        Some(Reject::InvalidAmount) => {
            steps.push(P::Social(SocialEvent::Transient("Give amount not valid!")))
        }
        Some(Reject::Trading) => error = Error::TradeItemBeingTraded as u32,
        Some(Reject::ActivePet) => {
            steps.push(P::Social(SocialEvent::Transient(
                "You must unsummon your pet before you can transfer this item!",
            )));
            error = Error::AttunedItem as u32;
        }
        Some(Reject::Cancelled) => error = Error::ActionCancelled as u32,
        Some(Reject::NotWanted) => steps.extend(named(Error::TradeAiDoesntWant as u32)),
        Some(Reject::Cowers) => following = named(Named::CowersFromYou as u32),
        Some(Reject::Busy) => following = named(Named::AiRefuseItemDuringEmote as u32),
        Some(Reject::GiveDisabled) => following = named(Named::IsNotAcceptingGiftsRightNow as u32),
        Some(Reject::Failure(_)) | None => {}
    }
    steps.push(P::Event(InventoryEvent::SaveFailed { item_id, error }));
    steps.extend(following);
}

/// Keep only the presentation fields needed after the item row has retired.
pub(super) struct Offer {
    pub container_type: u32,
    item: String,
}
impl Offer {
    pub fn prepare(
        state: &bace_content::WeenieV1,
        count: u32,
        materials: &BTreeMap<u32, String>,
    ) -> Option<Self> {
        let properties = &state.properties;
        // WorldObject.cs:453–462,908–915 and WorldObject_Properties.cs:1128–1143.
        let container_type = if state.weenie_type == 21 {
            1
        } else if properties.bools.iter().any(|p| p.id == 81 && p.value) {
            2
        } else {
            0
        };
        let string = |id| {
            properties
                .strings
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.value.as_str())
        };
        let singular = string(1)?;
        let mut item = if count > 1 {
            string(20).map_or_else(|| source_plural(singular), str::to_owned)
        } else {
            singular.to_owned()
        };
        if let Some(material) = properties
            .ints
            .iter()
            .find(|p| p.id == 131)
            .and_then(|v| materials.get(&(v.value as u32)))
            .filter(|name| !name.is_empty())
        {
            item = format!("{material} {}", item.replace(material, ""));
        }
        if count > 1 {
            item = format!("{} {item}", source_number(count));
        }
        Some(Self {
            container_type,
            item,
        })
    }

    pub fn message(&self, target: &str, accepted: bool) -> String {
        if accepted {
            format!("You give {target} {}.", self.item)
        } else {
            format!("You allow {target} to examine your {}.", self.item)
        }
    }
}
