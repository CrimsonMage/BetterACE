//! A closed program for the accepted ACE-World 49563 Use / QuestFailure
//! script. Destination evidence must come from the prepared native spell.
use bace_interactions::PortalPosition;
use bace_inventory::{ActivationObject, ActivationRequirements};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacilityHubError {
    ArcaneLore,
    Level,
    Cooldown,
    RecentPk,
    Airborne,
    Busy,
    Invalid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreparedFacilityHubGem {
    pub(crate) revision: u64,
    pub(crate) destination: PortalPosition,
}

impl PreparedFacilityHubGem {
    pub(crate) fn activation() -> ActivationRequirements {
        ActivationRequirements {
            object: ActivationObject::RestrictedOlthoi,
            difficulty: Some(10),
            level: Some(10),
            cooldown: Some(221),
            ..Default::default()
        }
    }
    pub fn prepare(
        item: &bace_content::WeenieV1,
        revision: u64,
        requirements: &ActivationRequirements,
        spell: &crate::PreparedMagicDefinition,
    ) -> Option<Self> {
        let p = &item.properties;
        let int = |id| p.ints.iter().find(|v| v.id == id).map(|v| v.value);
        if item.weenie_type != 38
            || item.weenie_id != 49563
            || revision == 0
            || int(16) != Some(8)
            || int(119) == Some(0)
            || int(83).unwrap_or(2) != 2
            || *requirements != Self::activation()
            || !p.bools.iter().any(|v| v.id == 63 && v.value)
            || !p.floats.iter().any(|v| v.id == 167 && v.value == 30.)
            || p.strings.iter().any(|v| v.id == 51 && !v.value.is_empty())
            || !p
                .data_ids
                .iter()
                .any(|v| v.id == 27 && v.value == 0x1000_0057)
            || !p.data_ids.iter().any(|v| v.id == 28 && v.value == 5175)
            || !Self::matches_script(item)
            || spell.spell.spell.id != 5175
        {
            return None;
        }
        let bace_magic::SpellEffect::Portal(bace_magic::PortalEffect::Sending {
            cell,
            position,
            heading,
        }) = &spell.spell.spell.effect
        else {
            return None;
        };
        let (sin, cos) = (*heading * 0.5).sin_cos();
        let destination = PortalPosition {
            cell: *cell,
            origin: [position.x, position.y, position.z],
            rotation: [cos, 0., 0., sin],
        };
        destination.validate().ok()?;
        Some(Self {
            revision,
            destination,
        })
    }
    fn matches_script(item: &bace_content::WeenieV1) -> bool {
        let rows = &item.properties.emotes;
        let quest = Some("FaciltyHubFound_1111");
        rows.len()==2 && [(7,None,21),(13,quest,22)].iter().all(|&(category,key,action)|{
            rows.iter().any(|row| {
                row.category==category && row.quest.as_deref()==key && row.probability==1.
                    && row.weenie_class_id.is_none() && row.style.is_none() && row.substyle.is_none()
                    && row.vendor_type.is_none() && row.min_health.is_none() && row.max_health.is_none()
                    && matches!(row.actions.as_slice(), [a] if a.r#type==action && a.message.as_deref()==quest && a.delay==0.)
            })
        })
    }
    pub fn landblock(self) -> u16 {
        (self.destination.cell >> 16) as u16
    }
}
