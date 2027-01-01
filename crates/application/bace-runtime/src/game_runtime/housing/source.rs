//! Immutable Slumlord and dwelling data from the accepted authored instance links.
use super::*;
use bace_content::WeenieV1;
use bace_housing::{HousePayment, PurchaseRules};
use bace_storage_codec::{EntitySaveV1, HousePaymentV2, HouseSaveV2, HouseSaveV3, PackGeneration};
use bace_wire::{HouseType, WirePosition};

const DAY: u64 = 86400;

#[derive(Clone)]
pub(in crate::game_runtime) struct Source {
    pub house: EntityId,
    pub slumlord: EntityId,
    pub house_id: u32,
    pub house_type: HouseType,
    pub position: WirePosition,
    pub slumlord_position: WirePosition,
    pub boot: Option<WirePosition>,
    pub maintenance_free: bool,
    pub enabled: bool,
    pub rules: PurchaseRules,
    pub rent: Vec<HousePayment>,
    pub names: BTreeMap<u32, (String, String)>,
    pub state: Arc<WeenieV1>,
    pub generation: Arc<PackGeneration>,
}

impl Source {
    pub fn from_region(
        region: &crate::world_content::PreparedRegion,
        id: EntityId,
        generation: Arc<PackGeneration>,
        by_slumlord: bool,
    ) -> Result<Option<Self>, String> {
        let by_id = region
            .instances
            .iter()
            .map(|row| (row.source.guid, row))
            .collect::<BTreeMap<_, _>>();
        let mut links = region
            .instances
            .iter()
            .filter(|root| root.template.weenie_type == 53 && !root.source.is_link_child)
            .filter(|root| by_slumlord || root.source.guid == id.0)
            .flat_map(|root| root.links.iter().map(move |child| (root, child.child_guid)))
            .filter(|(_, child)| !by_slumlord || *child == id.0)
            .filter_map(|(root, child)| {
                let slumlord = *by_id.get(&child)?;
                (slumlord.template.weenie_type == 55 && slumlord.source.is_link_child)
                    .then_some((root, slumlord))
            });
        let Some((home, slumlord)) = links.next() else {
            return Ok(None);
        };
        if links.next().is_some() {
            return Err("ambiguous authored Slumlord linkage".into());
        }
        let template = &home.template;
        let house_id = template
            .properties
            .data_ids
            .iter()
            .find(|datum| datum.id == 42)
            .map(|datum| datum.value)
            .filter(|id| *id != 0)
            .ok_or("house missing authored DID 42")?;
        let house_type = match int(template, 155) {
            1 => HouseType::Cottage,
            2 => HouseType::Villa,
            3 => HouseType::Mansion,
            4 => HouseType::Apartment,
            _ => return Err("house missing supported authored type".into()),
        };
        let apartment = house_type == HouseType::Apartment;
        let mut names = BTreeMap::new();
        let mut payments = |dest| -> Result<Vec<HousePayment>, String> {
            let mut requirements = BTreeMap::new();
            for row in slumlord
                .template
                .properties
                .create_list
                .iter()
                .filter(|row| row.destination_type == dest)
            {
                let wcid = row.weenie_class_id;
                let source = region
                    .templates
                    .get(&wcid)
                    .ok_or("housing payment template missing")?;
                let quantity =
                    u32::try_from(row.stack_size.max(1)).map_err(|_| "housing payment count")?;
                let entry = requirements.entry(wcid).or_insert(0u32);
                *entry = entry
                    .checked_add(quantity)
                    .filter(|n| *n <= i32::MAX as u32)
                    .ok_or("housing payment count overflow")?;
                let singular = string(source, 1).ok_or("housing payment name missing")?;
                let plural = string(source, 20)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("{singular}s"));
                names.insert(wcid, (singular.to_owned(), plural));
            }
            if requirements.len() > 128 {
                return Err("housing payment capacity".into());
            }
            Ok(requirements
                .into_iter()
                .map(|(template, required)| HousePayment {
                    template,
                    required,
                    paid: 0,
                })
                .collect())
        };
        let buy = payments(16)?;
        let rent = payments(32)?;
        // ACE HouseStatus: Disabled=-1, InActive=0, Active=1.
        let status = template
            .properties
            .ints
            .iter()
            .find(|property| property.id == 149)
            .map_or(1, |property| property.value);
        let shop = slumlord.template.as_ref();
        let position = |source: &bace_content::LandblockInstanceRowV1| WirePosition {
            cell: source.obj_cell_id,
            origin: [source.origin_x, source.origin_y, source.origin_z],
            rotation: [
                source.angles_w,
                source.angles_x,
                source.angles_y,
                source.angles_z,
            ],
        };
        let boot = home
            .links
            .iter()
            .filter_map(|link| by_id.get(&link.child_guid))
            .find(|i| i.source.is_link_child && i.template.weenie_type == 58)
            .map(|i| position(&i.source));
        let source = &home.source;
        Ok(Some(Self {
            house: EntityId(source.guid),
            slumlord: EntityId(slumlord.source.guid),
            house_id,
            house_type,
            position: position(source),
            boot,
            slumlord_position: position(&slumlord.source),
            maintenance_free: status <= 0,
            enabled: status >= 0,
            rules: PurchaseRules {
                minimum_level: int(shop, 86).max(0) as u32,
                requires_monarch: shop.properties.bools.iter().any(|p| p.id == 76 && p.value),
                minimum_rank: int(shop, 163).max(0) as u32,
                account_age_seconds: 15 * DAY,
                cooldown_seconds: 30 * DAY,
                apartment,
                buy,
            },
            rent,
            names,
            state: template.clone(),
            generation,
        }))
    }

    pub fn interval(&self) -> u64 {
        if self.rules.apartment {
            90 * DAY
        } else {
            30 * DAY
        }
    }

    pub fn initial_house(&self) -> HouseSaveV3 {
        HouseSaveV3 {
            previous: HouseSaveV2 {
                entity: EntitySaveV1 {
                    object_id: self.house.0,
                    template_revision: self.generation.revision(),
                    mutation_revision: 1,
                    state: self.state.as_ref().clone(),
                },
                house_id: self.house_id,
                owner_id: None,
                purchased_at: 0,
                rent_period_start: 0,
                rent_due_at: 0,
                access_generation: 1,
                open_to_all: false,
                storage_open: false,
                hooks_visible: true,
                maintenance_free: self.maintenance_free,
                rent_complete: true,
                access: vec![],
                rent: self.rent_supplement(),
            },
            enchantments: vec![],
        }
    }

    pub fn rent_supplement(&self) -> Vec<HousePaymentV2> {
        self.rent
            .iter()
            .map(|r| HousePaymentV2 {
                template: r.template,
                required: r.required,
                paid: r.paid,
            })
            .collect()
    }
}

pub(super) fn int(source: &WeenieV1, id: u32) -> i32 {
    source
        .properties
        .ints
        .iter()
        .find(|p| p.id == id)
        .map_or(0, |p| p.value)
}

fn string(source: &WeenieV1, id: u32) -> Option<&str> {
    source
        .properties
        .strings
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.value.as_str())
        .filter(|s| !s.is_empty())
}
