//! Bounded cold avatar/entry preparation. The worker owns verified DAT archives;
//! gameplay and canonical session sequence owners remain outside this thread.
mod lane;
#[cfg(test)]
mod tests;
use crate::{
    character_assets::PreparedCharacterAssets,
    game_login::LoadedPlayer,
    player_assets::{PlayerColdAssets, PlayerColdPolicy, PreparedAvatarDat, prepare_loaded_avatar},
    player_entry::PreparedEntryAppearanceAssets,
    region_activation::{RegionAssetManifest, VerifiedRegionAssets},
};
use bace_gameplay_api::{ActionContext, CharacterBinding, EnchantmentProjection};
use bace_session::SessionKey;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    thread,
};

// A source avatar's DAT closure is immutable for the lifetime of this worker.
// Reusing the decoded motion, animation, spell and character tables avoids
// rebuilding the same closure for every login. Keep only a few distinct source
// variants: one closure may contain up to 64 MiB of admitted DAT bytes.
const AVATAR_CACHE_ENTRIES: usize = 4;
pub(crate) const MAX_PLAYER_PREPARATION_JOBS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct AvatarKey {
    setup: u32,
    motions: u32,
    maneuvers: u32,
    scale_bits: u32,
}

impl AvatarKey {
    fn from_source(source: &bace_content::WeenieV1) -> Result<Self, String> {
        let did = |id| {
            source
                .properties
                .data_ids
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.value)
                .ok_or("missing avatar DAT reference".to_owned())
        };
        let scale = source
            .properties
            .floats
            .iter()
            .find(|p| p.id == 39)
            .map_or(1.0, |p| p.value) as f32;
        Ok(Self {
            setup: did(1)?,
            motions: did(2)?,
            maneuvers: did(4)?,
            scale_bits: scale.to_bits(),
        })
    }
}

#[derive(Default)]
struct AvatarCache {
    entries: BTreeMap<AvatarKey, Arc<PreparedAvatarDat>>,
    order: VecDeque<AvatarKey>,
}

impl AvatarCache {
    fn get_or_prepare(
        &mut self,
        assets: &mut VerifiedRegionAssets,
        source: &bace_content::WeenieV1,
    ) -> Result<Arc<PreparedAvatarDat>, String> {
        let key = AvatarKey::from_source(source)?;
        if let Some(cached) = self.entries.get(&key) {
            self.order.retain(|old| *old != key);
            self.order.push_back(key);
            return Ok(cached.clone());
        }
        let prepared = Arc::new(assets.prepare_avatar_dat(source)?);
        if self.entries.len() == AVATAR_CACHE_ENTRIES
            && let Some(oldest) = self.order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        self.entries.insert(key, prepared.clone());
        self.order.push_back(key);
        Ok(prepared)
    }
}

pub struct PlayerPreparationRequest {
    pub generation: Arc<bace_storage_codec::PackGeneration>,
    pub correlation: u64,
    pub loaded: Arc<LoadedPlayer>,
    /// Exact immutable geometry retained by the caller's region activation fence.
    pub geometry: Arc<bace_physics::GeometryRegion>,
    pub spell_rows: Arc<BTreeMap<u32, bace_content::SpellRowV1>>,
    pub component_templates: Arc<[u32]>,
    pub projectile_shapes: Arc<BTreeMap<u32, Arc<bace_physics::CollisionShape>>>,
    pub policy: PlayerColdPolicy,
    pub now_unix_millis: u64,
}
pub struct PreparedPlayerCold {
    pub admission: bace_simulation::PreparedPlayerAdmission,
    pub appearance: PreparedEntryAppearanceAssets,
    pub character_assets: Arc<PreparedCharacterAssets>,
    pub spell_table: Arc<bace_dat::SpellTable>,
    pub enchantments: Vec<EnchantmentProjection>,
}
pub struct PlayerPreparationCompletion {
    pub correlation: u64,
    pub key: SessionKey,
    pub binding: CharacterBinding,
    pub result: Result<PreparedPlayerCold, String>,
}
pub struct BindingMotionPreparationRequest {
    pub kind: bace_interactions::BindingKind,
    pub correlation: u64,
    pub context: ActionContext,
    pub before_revision: u64,
    pub source: bace_content::WeenieV1,
    pub source_object: bace_types::EntityId,
    pub current: bace_motion::SourceMotionState,
}
pub struct BindingMotionPreparationCompletion {
    pub correlation: u64,
    pub context: ActionContext,
    pub before_revision: u64,
    pub result: Result<PreparedBindingMotionData, String>,
}
pub struct PreparedBindingMotionData {
    pub style: Option<Arc<bace_motion::PreparedMotionChain>>,
    pub motion: Arc<bace_motion::PreparedMotionChain>,
    pub seconds: f64,
}
enum PreparationJob {
    Admission(PlayerPreparationRequest),
    BindingMotion(Box<BindingMotionPreparationRequest>),
}
pub enum PlayerPreparationResult {
    Admission(Box<PlayerPreparationCompletion>),
    BindingMotion(BindingMotionPreparationCompletion),
}
pub struct PlayerPreparationWorker {
    lane: lane::Lane<PreparationJob, PlayerPreparationResult>,
    admission_waiting: bool,
    capacity: usize,
}
impl PlayerPreparationWorker {
    /// Capacity includes queued, executing, and completed-but-unclaimed work.
    /// Each existing avatar/appearance decoder enforces its 64 MiB source closure;
    /// immutable shared region/spell inputs are never copied into a second owner.
    pub fn start(manifest: RegionAssetManifest, capacity: usize) -> Result<Self, String> {
        let mut assets = None;
        let mut avatar_cache = AvatarCache::default();
        let lane = lane::Lane::start(capacity, move |request: PreparationJob| {
            let assets = assets.get_or_insert_with(|| VerifiedRegionAssets::open(&manifest));
            match request {
                PreparationJob::Admission(request) => {
                    let correlation = request.correlation;
                    let key = request.loaded.key;
                    let binding = request.loaded.binding;
                    let result = assets
                        .as_mut()
                        .map_err(|e| e.clone())
                        .and_then(|assets| prepare(assets, &mut avatar_cache, request));
                    PlayerPreparationResult::Admission(Box::new(PlayerPreparationCompletion {
                        correlation,
                        key,
                        binding,
                        result,
                    }))
                }
                PreparationJob::BindingMotion(request) => {
                    let result = assets
                        .as_mut()
                        .map_err(|e| e.clone())
                        .and_then(|assets| {
                            assets.prepare_binding_action(
                                &request.source,
                                request.current,
                                request.kind,
                            )
                        })
                        .map(|prepared| PreparedBindingMotionData {
                            style: prepared.style,
                            motion: prepared.motion,
                            seconds: prepared.seconds,
                        });
                    PlayerPreparationResult::BindingMotion(BindingMotionPreparationCompletion {
                        correlation: request.correlation,
                        context: request.context,
                        before_revision: request.before_revision,
                        result,
                    })
                }
            }
        })?;
        Ok(Self {
            lane,
            admission_waiting: false,
            capacity,
        })
    }
    pub fn try_submit(
        &mut self,
        request: PlayerPreparationRequest,
    ) -> Result<(), Box<PlayerPreparationRequest>> {
        if request.loaded.inventory.len() > 1023
            || request.component_templates.len() > 4096
            || request.spell_rows.len() > 65536
            || request.projectile_shapes.len() > 1024
            || request.policy.staff.binding != request.loaded.binding
            || request.loaded.binding.actor.0 != request.loaded.player.player.entity.object_id
        {
            return Err(Box::new(request));
        }
        if self.pending() >= self.capacity {
            self.admission_waiting = true;
            return Err(Box::new(request));
        }
        match self
            .lane
            .try_submit(request.correlation, PreparationJob::Admission(request))
        {
            Ok(()) => {
                self.admission_waiting = false;
                Ok(())
            }
            Err(PreparationJob::Admission(request)) => {
                self.admission_waiting = true;
                Err(Box::new(request))
            }
            Err(PreparationJob::BindingMotion(_)) => unreachable!("admission job identity"),
        }
    }
    pub fn try_submit_binding(
        &mut self,
        request: BindingMotionPreparationRequest,
    ) -> Result<(), Box<BindingMotionPreparationRequest>> {
        if request.correlation == 0
            || request.source_object != request.context.actor
            || self.admission_waiting
            || self.pending() >= self.capacity.saturating_sub(1).max(1)
        {
            return Err(Box::new(request));
        }
        match self.lane.try_submit(
            request.correlation,
            PreparationJob::BindingMotion(Box::new(request)),
        ) {
            Ok(()) => Ok(()),
            Err(PreparationJob::BindingMotion(request)) => Err(request),
            Err(PreparationJob::Admission(_)) => unreachable!("binding job identity"),
        }
    }
    pub fn try_recv(&mut self) -> Result<Option<PlayerPreparationResult>, String> {
        self.lane.try_recv()
    }
    pub fn pending(&self) -> usize {
        self.lane.pending()
    }
    /// Only after all completions are claimed. Join this handle on blocking capacity.
    pub fn try_shutdown(self) -> Result<thread::JoinHandle<()>, Box<Self>> {
        match self.lane.try_shutdown() {
            Ok(thread) => Ok(thread),
            Err(lane) => Err(Box::new(Self {
                lane: *lane,
                admission_waiting: self.admission_waiting,
                capacity: self.capacity,
            })),
        }
    }
}
fn prepare(
    assets: &mut VerifiedRegionAssets,
    avatar_cache: &mut AvatarCache,
    request: PlayerPreparationRequest,
) -> Result<PreparedPlayerCold, String> {
    request
        .loaded
        .player
        .validate()
        .map_err(|e| e.to_string())?;
    let avatar = avatar_cache.get_or_prepare(assets, &request.loaded.player.player.entity.state)?;
    // Startup caches spell projectiles. Restore equipped physical
    // projectiles from their actual saved setup and scale on this cold lane.
    let mut shapes = request.projectile_shapes;
    for slot in [0x0040_0000, 0x0080_0000] {
        let Some(item) = request.loaded.inventory.iter().find(|item| {
            matches!(item.placement, bace_storage_codec::ItemPlacementV2::Contained {
                container, equipped, ..
            } if container == request.loaded.binding.actor.0 && equipped == slot)
        }) else {
            continue;
        };
        let state = &item.entity.state;
        if slot == 0x0040_0000
            && !state
                .properties
                .ints
                .iter()
                .any(|p| p.id == 46 && matches!(p.value, 0x80 | 0x800))
        {
            continue;
        }
        let shape = assets.prepare_world_item_shape(state)?;
        Arc::make_mut(&mut shapes).insert(state.weenie_id, shape);
    }
    let mut admission = prepare_loaded_avatar(
        &request.loaded,
        PlayerColdAssets {
            avatar: &avatar,
            geometry: &request.geometry,
            spell_rows: &request.spell_rows,
            component_templates: &request.component_templates,
            projectile_shapes: &shapes,
        },
        request.policy,
        request.now_unix_millis,
    )?;
    admission.server_magic = assets
        .prepare_proc_magic(
            &request.generation,
            &avatar.spells,
            &admission.magic_damage,
            &admission.physical,
        )?
        .batch;
    let sources: Vec<_> = std::iter::once(&request.loaded.player.player.entity.state)
        .chain(
            request
                .loaded
                .inventory
                .iter()
                .map(|item| &item.entity.state),
        )
        .collect();
    let appearance = assets.prepare_entry_appearance(&sources)?;
    let enchantments = admission
        .state
        .enchantments
        .as_ref()
        .ok_or("prepared avatar has no registry")?
        .entries()
        .iter()
        .map(|entry| {
            crate::enchantment_saves::prepare_enchantment_projection(
                entry,
                crate::player_assets::player_enchantment_definition(
                    entry.spell,
                    &avatar.spells,
                    &request.spell_rows,
                ),
            )
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(PreparedPlayerCold {
        admission,
        appearance,
        character_assets: avatar.character.clone(),
        spell_table: avatar.spells.clone(),
        enchantments,
    })
}
