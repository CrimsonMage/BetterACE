//! Pinned ACE Container.SendInventory, Storage.CheckUseRequirements and
//! Hook.CheckUseRequirements. Reuse the normal sequence owners for every
//! visible child, including after an item has moved out of a player's pack.
use super::*;
use crate::player_entry::{
    PreparedEntryAppearanceAssets, prepare_entry_object, prepare_item_model,
};
use crate::region_unload_saves::RegionItemSource;
use bace_replication::{InventoryProjection as P, Sequences};
use bace_simulation::{HouseContainer, HouseContainerKind};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV2, ItemSaveV3, ItemSaveV4, PackGeneration};
use bace_wire::{ContainerEntry, InventoryEvent, SimpleGameEvent};

pub(super) async fn load_source(
    generation: Arc<PackGeneration>,
    target: EntityId,
) -> Result<(source::Source, HouseContainer), String> {
    let block = ((target.0 >> 12) & 0xffff) as u16;
    tokio::task::spawn_blocking(move || {
        let region = crate::world_content::prepare(&generation, block)?;
        let child = region
            .instances
            .iter()
            .find(|i| i.source.guid == target.0 && i.source.is_link_child)
            .ok_or("missing authored housing container")?;
        let mut parents = region.instances.iter().filter(|i| {
            i.template.weenie_type == 53
                && !i.source.is_link_child
                && i.links.iter().any(|link| link.child_guid == target.0)
        });
        let house = parents.next().ok_or("missing container house link")?;
        if parents.next().is_some() {
            return Err("ambiguous house container link".into());
        }
        let root = EntityId(house.source.guid);
        let template = &child.template;
        let kind = match template.weenie_type {
            57 => HouseContainerKind::Storage,
            56 => HouseContainerKind::Hook {
                hook_type: source::int(template, 151) as u32,
                item_types: source::int(template, 152) as u32,
            },
            _ => return Err("unsupported house child".into()),
        };
        let radius = template
            .properties
            .floats
            .iter()
            .find(|p| p.id == 54)
            .map_or(0.6, |p| p.value);
        if !radius.is_finite() || !(0.001..=50.0).contains(&radius) {
            return Err("invalid housing container use radius".into());
        }
        let source = source::Source::from_region(&region, root, generation, false)?
            .ok_or("missing housing controller")?;
        Ok((
            source,
            HouseContainer {
                id: target,
                house: root,
                template: template.weenie_id,
                use_radius_mm: (radius * 1000.) as u16,
                kind,
            },
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(in crate::game_runtime) struct Panel {
    pub(super) children: Vec<RegionItemSource>,
    appearance: Option<PreparedEntryAppearanceAssets>,
}
impl Panel {
    pub(in crate::game_runtime) fn capture(
        runtime: &GameRuntime,
        id: EntityId,
    ) -> Result<Self, String> {
        let regions = &runtime
            .world
            .as_ref()
            .ok_or("housing world unavailable")?
            .regions;
        let mut children = regions.container_children(id)?;
        let direct = children.len();
        for i in 0..direct {
            if children[i].item.entity.state.weenie_type == 21 {
                let parent = EntityId(children[i].item.entity.object_id);
                children.extend(regions.container_children(parent)?);
            }
            if children.len() > 1023 {
                return Err("housing contents capacity".into());
            }
        }
        Ok(Self {
            children,
            appearance: None,
        })
    }

    pub(in crate::game_runtime) async fn prepare(
        mut self,
        manifest: crate::region_activation::RegionAssetManifest,
    ) -> Result<Self, String> {
        if self.children.is_empty() {
            return Ok(self);
        }
        tokio::task::spawn_blocking(move || {
            let mut assets = crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
            let sources = self
                .children
                .iter()
                .map(|r| &r.item.entity.state)
                .collect::<Vec<_>>();
            self.appearance = Some(assets.prepare_entry_appearance(&sources)?);
            Ok(self)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    fn entries(&self, parent: u32) -> Vec<ContainerEntry> {
        self.children
            .iter()
            .filter(|r| {
                matches!(r.item.placement,
            Some(ItemPlacementV2::Contained {container,..}) if container==parent)
            })
            .map(|r| {
                let state = &r.item.entity.state;
                ContainerEntry {
                    object_id: r.item.entity.object_id,
                    container_type: if state.weenie_type == 21 {
                        1
                    } else if state.properties.bools.iter().any(|b| b.id == 81 && b.value) {
                        2
                    } else {
                        0
                    },
                }
            })
            .collect()
    }
}

pub(super) fn render(
    work: &Pending,
    events: &mut bace_replication::EventSequencer,
    props: &mut Sequences,
    items: &mut BTreeMap<EntityId, Sequences>,
    chargen: Option<&bace_dat::CharGen>,
    max: usize,
) -> Result<bace_replication::SessionBatch, String> {
    let Mode::Container(id, close_only, _) = work.mode else {
        return Err("unexpected housing panel".into());
    };
    let denial = if !close_only && work.container_open.is_none() {
        denied_use(work)
    } else {
        None
    };
    ContainerOutput {
        activation_talk: None,
        id,
        close_only,
        binding: work.binding,
        open: work.container_open,
        panel: work.prepared.as_ref().and_then(|p| p.contents.as_ref()),
    }
    .render_response(events, props, items, chargen, max, denial.as_ref())
}

enum Denial<'a> {
    Error(bace_wire::WeenieError),
    Named(bace_wire::WeenieErrorWithString, &'a str),
    Storage(String),
}

// ACE Hook.CheckUseRequirements, Hooker.CheckUseRequirements and
// Storage.CheckUseRequirements. Never return item detail on a stale view,
// unknown object, rejected sequence or failed range check.
fn denied_use(work: &Pending) -> Option<Denial<'_>> {
    use bace_gameplay_api::HousingRejection;
    use bace_wire::{WeenieError as Error, WeenieErrorWithString as Named};
    match work.rejection? {
        HousingRejection::Olthoi => {
            return Some(Denial::Error(Error::OlthoiCannotInteractWithThat));
        }
        HousingRejection::AccessDenied => {}
        _ => return None,
    }
    let name = work.container_name.as_deref()?;
    let prepared = work.prepared.as_ref()?;
    let mounted = match &prepared.entry.interaction {
        HousingInteraction::HiddenHook { source, .. } => source.weenie_type,
        HousingInteraction::Container(container, _) => {
            if container.kind == HouseContainerKind::Storage {
                return Some(Denial::Storage(format!(
                    "You do not have permission to access {name}"
                )));
            }
            let Some(child) = prepared.contents.as_ref()?.children.first() else {
                return Some(Denial::Error(Error::HookItemNotUsableCannotOpen));
            };
            child.item.entity.state.weenie_type
        }
        _ => return None,
    };
    if mounted == 64 {
        return Some(Denial::Error(Error::YouAreNotPermittedToUseThatHook));
    }
    let code = if prepared.entry.registration.owner_account == Some(work.binding.account.0) {
        Named::ItemUnusableOnHookCanOpen
    } else {
        Named::ItemUnusableOnHookCannotOpen
    };
    Some(Denial::Named(code, name))
}

pub(in crate::game_runtime) struct ContainerOutput<'a> {
    pub(in crate::game_runtime) activation_talk: Option<&'a str>,
    pub(in crate::game_runtime) id: EntityId,
    pub(in crate::game_runtime) close_only: bool,
    pub(in crate::game_runtime) binding: CharacterBinding,
    pub(in crate::game_runtime) open: Option<bool>,
    pub(in crate::game_runtime) panel: Option<&'a Panel>,
}

impl ContainerOutput<'_> {
    pub(in crate::game_runtime) fn render(
        self,
        events: &mut bace_replication::EventSequencer,
        props: &mut Sequences,
        items: &mut BTreeMap<EntityId, Sequences>,
        chargen: Option<&bace_dat::CharGen>,
        max: usize,
    ) -> Result<bace_replication::SessionBatch, String> {
        self.render_response(events, props, items, chargen, max, None)
    }

    fn render_response(
        self,
        events: &mut bace_replication::EventSequencer,
        props: &mut Sequences,
        items: &mut BTreeMap<EntityId, Sequences>,
        chargen: Option<&bace_dat::CharGen>,
        max: usize,
        denial: Option<&Denial<'_>>,
    ) -> Result<bace_replication::SessionBatch, String> {
        let Self {
            activation_talk,
            id,
            close_only,
            binding,
            open,
            panel,
        } = self;
        let mut steps = Vec::new();
        let mut objects = Vec::new();
        let entries;
        let subentries;
        match open {
            Some(true) => {
                let panel = panel.ok_or("missing container contents")?;
                entries = panel.entries(id.0);
                subentries = entries
                    .iter()
                    .filter(|e| e.container_type == 1)
                    .map(|e| (e.object_id, panel.entries(e.object_id)))
                    .collect::<Vec<_>>();
                if !panel.children.is_empty() {
                    let assets = panel
                        .appearance
                        .as_ref()
                        .ok_or("missing container appearance")?
                        .borrowed(chargen.ok_or("missing container chargen")?);
                    for child in &panel.children {
                        let saved = ItemSaveV4 {
                            previous: ItemSaveV3 {
                                previous: ItemSaveV2 {
                                    entity: child.item.entity.clone(),
                                    placement: child
                                        .item
                                        .placement
                                        .clone()
                                        .ok_or("missing container placement")?,
                                },
                                enchantments: child.item.enchantments.clone(),
                            },
                            construction: child.item.construction.clone(),
                        };
                        let object = EntityId(saved.entity.object_id);
                        if items.len() >= 1023 && !items.contains_key(&object) {
                            return Err("container sequence capacity".into());
                        }
                        let owner = items.entry(object).or_insert(
                            Sequences::new(256)
                                .map_err(|e| format!("container sequences: {e:?}"))?,
                        );
                        objects.push(prepare_entry_object(
                            object.0,
                            &saved.entity.state,
                            prepare_item_model(&saved.entity.state, &assets)?,
                            crate::game_runtime::inventory::output::committed_state(&saved, owner)?,
                        )?);
                    }
                }
                steps.push(P::Event(InventoryEvent::ViewContents {
                    container_id: id.0,
                    items: &entries,
                }));
                for (container, children) in &subentries {
                    steps.push(P::Event(InventoryEvent::ViewContents {
                        container_id: *container,
                        items: children,
                    }));
                }
                steps.extend(objects.iter().map(P::Create));
            }
            Some(false) => steps.push(P::Event(InventoryEvent::CloseContainer {
                container_id: id.0,
            })),
            None if close_only => steps.push(P::Event(InventoryEvent::CloseContainer {
                container_id: id.0,
            })),
            None => match denial {
                Some(Denial::Storage(text)) => {
                    steps.push(P::Social(bace_wire::SocialEvent::Transient(text)));
                    steps.push(P::Effect(bace_wire::CombatEffect::Sound {
                        object_id: id.0,
                        sound_id: 0x94, // ACE.Entity/Enum/Sound.OpenFailDueToLock
                        volume: 1.,
                    }));
                }
                Some(Denial::Error(error)) => steps.push(P::Simple(SimpleGameEvent::WeenieError(error.value()))),
                Some(Denial::Named(code, text)) => steps.push(P::Group(bace_wire::GroupEvent::ErrorWithString {code: code.value(), text})),
                None => steps.push(P::System {
                    text: "You do not have permission to access this container, or it is unavailable.",
                    chat_type: 0,
                }),
            },
        }
        if !close_only {
            if open == Some(true)
                && let Some(text) = activation_talk
            {
                steps.push(P::System {
                    text,
                    chat_type: bace_wire::ChatMessageType::Broadcast as u32,
                });
            }
            steps.push(P::Simple(SimpleGameEvent::UseDone(0)));
        }
        events
            .project_inventory_with_actor(
                binding,
                &steps,
                items,
                Some(props),
                bace_wire::ObjectCodecLimits {
                    max_message_bytes: max,
                    max_model_entries: 255,
                    max_children: 128,
                    max_restrictions: 1024,
                    max_motion_commands: 32,
                    max_string_bytes: 4096,
                },
                bace_replication::BatchLimits {
                    max_messages: 2048,
                    max_bytes: max.saturating_mul(8),
                    max_message_bytes: max,
                    max_string_bytes: 4096,
                },
            )
            .map_err(|e| format!("housing container output: {e:?}"))
    }
}

#[cfg(test)]
pub(in crate::game_runtime) mod tests;

#[cfg(test)]
mod talk_tests;
