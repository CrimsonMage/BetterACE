//! ACE HouseList.GetAvailableLocations and Player.HandleActionListAvailable.
//! Cache only the immutable dwelling coordinates, never an ownership decision.
use super::*;
use bace_content::WorldRecordV1;
use bace_storage_codec::{PackGeneration, PackKey, PackLookup};
use bace_wire::{HouseType, HousingEvent};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Finder {
    cache: Option<Arc<Catalog>>,
    work: Option<Lookup>,
}
struct Lookup {
    key: SessionKey,
    binding: CharacterBinding,
    job: Job<Result<Report, String>>,
}
struct Report {
    catalog: Arc<Catalog>,
    kind: HouseType,
    locations: Vec<u32>,
    total: i32,
}
struct Catalog {
    revision: u64,
    roots: Vec<(HouseType, u32, u32)>,
}
impl Finder {
    pub(super) fn blocks(&self, key: SessionKey) -> bool {
        self.work.as_ref().is_some_and(|w| w.key == key)
    }
    pub(super) fn busy(&self) -> bool {
        self.work.is_some()
    }
}

fn kind(number: u32) -> Result<HouseType, String> {
    match number {
        1 => Ok(HouseType::Cottage),
        2 => Ok(HouseType::Villa),
        3 => Ok(HouseType::Mansion),
        4 => Ok(HouseType::Apartment),
        _ => Err("invalid dwelling type".into()),
    }
}
impl Catalog {
    fn build(g: &PackGeneration) -> Result<Self, String> {
        let mut roots = Vec::new();
        let mut cursor = PackKey {
            namespace: 3,
            id: 0,
        };
        let mut classes = BTreeMap::new();
        let mut scanned = 0usize;
        // Only dwellings with instance links can be purchased. Scan the
        // sorted parent index off-thread once per requested pack generation.
        'pages: loop {
            let batch = g.scan(Some(cursor), 512).map_err(|e| e.to_string())?;
            if batch.is_empty() {
                break;
            }
            for (key, links) in batch {
                if key.namespace != 3 {
                    break 'pages;
                }
                if key <= cursor || scanned >= 524288 {
                    return Err("house parent scan limit".into());
                }
                cursor = key;
                scanned += 1;
                let PackLookup::Record(links) = links else {
                    continue;
                };
                let PackLookup::Record(instance) = g
                    .lookup(PackKey {
                        namespace: 20,
                        id: key.id,
                    })
                    .map_err(|e| e.to_string())?
                else {
                    continue;
                };
                let WorldRecordV1::LandblockInstance(home) =
                    bace_content_tools::decode_world_record(instance.bytes())?
                else {
                    return Err("invalid house parent kind".into());
                };
                if home.is_link_child || u64::from(home.guid) != key.id {
                    continue;
                }
                let template = home.weenie_class_id;
                let dwelling = if let Some(&house) = classes.get(&template) {
                    house
                } else {
                    let PackLookup::Record(record) = g
                        .lookup(PackKey {
                            namespace: 1,
                            id: u64::from(template),
                        })
                        .map_err(|e| e.to_string())?
                    else {
                        continue;
                    };
                    let w =
                        bace_content_tools::decode(record.bytes()).map_err(|e| e.to_string())?;
                    let house = (w.weenie_type == 53)
                        .then(|| kind(source::int(&w, 155) as u32).ok())
                        .flatten();
                    classes.insert(template, house);
                    house
                };
                if let Some(house) = dwelling {
                    let children = bace_content_tools::decode_instance_link_index(links.bytes())?;
                    if children.parent_guid != home.guid || children.children.is_empty() {
                        continue;
                    }
                    if roots.len() >= 65536 {
                        return Err("house finder capacity".into());
                    }
                    roots.push((house, home.guid, home.obj_cell_id | 1));
                }
            }
        }
        Ok(Self {
            revision: g.revision(),
            roots,
        })
    }

    fn available(self: Arc<Self>, kind: HouseType, occupied: &[u32]) -> Result<Report, String> {
        let mut cells = BTreeSet::new();
        let mut total = 0;
        let mut locations = Vec::new();
        for &(category, id, cell) in &self.roots {
            if category == kind && occupied.binary_search(&id).is_err() {
                total += 1;
                if cells.insert(cell) {
                    if locations.len() >= 4096 {
                        return Err("too many distinct dwelling locations".into());
                    }
                    locations.push(cell);
                }
            }
        }
        Ok(Report {
            catalog: self,
            kind,
            locations,
            total,
        })
    }
}

impl GameRuntime {
    pub(super) fn start_house_finder(
        &mut self,
        key: SessionKey,
        binding: CharacterBinding,
        number: u32,
    ) {
        let generation = self.bootstrap.pack.generation.clone();
        let cached = self
            .housing
            .finder
            .cache
            .clone()
            .filter(|c| c.revision == generation.revision());
        let store = self.bootstrap.store.clone();
        let job = Box::pin(async move {
            let kind = kind(number)?;
            let catalog = match cached {
                Some(cache) => cache,
                None => Arc::new(
                    tokio::task::spawn_blocking(move || Catalog::build(&generation))
                        .await
                        .map_err(|e| e.to_string())??,
                ),
            };
            let occupied = store
                .occupied_house_ids()
                .await
                .map_err(|e| e.to_string())?;
            tokio::task::spawn_blocking(move || catalog.available(kind, &occupied))
                .await
                .map_err(|e| e.to_string())?
        });
        self.housing.finder.work = Some(Lookup { key, binding, job });
    }

    pub(super) fn poll_house_finder(&mut self) -> Result<(), String> {
        if self.network_output.len() >= self.limits.messages {
            return Ok(());
        }
        let Some(work) = self.housing.finder.work.as_mut() else {
            return Ok(());
        };
        let Some(result) = poll_job(&mut work.job) else {
            return Ok(());
        };
        let Lookup { binding, key, .. } = self
            .housing
            .finder
            .work
            .take()
            .expect("completed house finder");
        if self.sessions.get(&key).is_none_or(|s| {
            s.terminated
                || s.disconnected
                || s.loading
                    .as_ref()
                    .is_none_or(|l| l.loaded.binding != binding)
        }) {
            return Ok(());
        }
        let max = self.limits.message_bytes;
        let mut payload = None;
        if let Ok(report) = &result {
            if report.catalog.revision == self.bootstrap.pack.generation.revision()
                && report.locations.len().saturating_mul(4) + 28 <= max
            {
                self.housing.finder.cache = Some(report.catalog.clone());
                payload = Some(HousingEvent::AvailableHouses {
                    house_type: report.kind,
                    locations: &report.locations,
                    total_available: report.total,
                });
            }
        } else if let Err(e) = &result {
            self.diagnostic("info", "game.house_finder_rejected", e);
        }
        let replica = self
            .players
            .replication(binding.actor)
            .ok_or("house finder owner missing")?;
        if replica.key != key || replica.binding != binding {
            return Ok(());
        }
        use bace_replication::InventoryProjection as P;
        let step = payload.map_or(
            P::Simple(bace_wire::SimpleGameEvent::WeenieError(
                bace_wire::WeenieError::BadParam.value(),
            )),
            P::Housing,
        );
        let batch = replica
            .events
            .project_inventory(
                binding,
                &[step],
                &mut replica.item_properties,
                bace_wire::ObjectCodecLimits {
                    max_message_bytes: max,
                    max_model_entries: 255,
                    max_children: 128,
                    max_restrictions: 1024,
                    max_motion_commands: 32,
                    max_string_bytes: 1024,
                },
                bace_replication::BatchLimits {
                    max_messages: 1,
                    max_bytes: max,
                    max_message_bytes: max,
                    max_string_bytes: 1024,
                },
            )
            .map_err(|e| format!("house finder output: {e:?}"))?;
        self.network_output
            .push_back(NetworkCommand::SendOrderedBatch {
                key,
                messages: batch
                    .messages
                    .into_iter()
                    .map(|r| (r.queue, r.bytes))
                    .collect(),
            });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn apartment_count_includes_shared_locations_and_excludes_occupied_roots() {
        let a = HouseType::Apartment;
        let catalog = Arc::new(Catalog {
            revision: 1,
            roots: vec![
                (a, 1, 101),
                (a, 2, 101),
                (HouseType::Cottage, 3, 103),
                (a, 4, 103),
                (a, 5, 105),
            ],
        });
        let report = catalog.available(a, &[4]).unwrap();
        assert_eq!((report.locations, report.total), (vec![101, 105], 3));
        assert!(kind(0).is_err());
        assert!(kind(u32::MAX).is_err());
    }

    #[test]
    #[ignore = "requires the accepted native pack"]
    fn authored_house_finder_catalog_has_all_categories() {
        let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let g = bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap();
        let catalog = Arc::new(Catalog::build(&g).unwrap());
        for n in 1..=4 {
            let report = catalog.clone().available(kind(n).unwrap(), &[]).unwrap();
            assert!(!report.locations.is_empty());
            assert!(report.locations.iter().all(|cell| cell & 1 == 1));
            assert!(report.total >= report.locations.len() as i32);
        }
    }
}
