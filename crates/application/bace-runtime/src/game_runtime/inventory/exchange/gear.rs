//! Retain the original Give or mutual trade ticket through every wearer
//! capture. No intermediate move to the sender's pack is authorized.
use super::*;
use bace_simulation::{
    InventoryMotion, InventoryOperation, PlayerReadSnapshot, PlayerSnapshotOperation,
    PlayerSnapshotOutcome, PlayerSnapshotRequest, PreparedEquipmentEffectInputs,
    PreparedEquipmentPhysical,
};
use bace_storage_codec::{ItemPlacementV2, ItemSaveV2, ItemSaveV3, ItemSaveV4};

pub(super) struct Gear {
    ticket: InventoryTicket,
    transfers: Vec<(EntityId, EntityId)>,
    burden: [u64; 2],
    remaining: Vec<(EntityId, u64)>,
    capture: Option<u64>,
    captured: Option<Result<(Arc<PlayerReadSnapshot>, u64), String>>,
    cold: Option<Job<Result<Sources, String>>>,
    physical: Option<Job<Result<Vec<PreparedEquipmentPhysical>, String>>>,
    pub wearers: Vec<Wearer>,
    pub motions: Vec<InventoryMotion>,
}

pub(super) struct Wearer {
    pub snapshot: Arc<PlayerReadSnapshot>,
    pub unix: u64,
    pub sources: Sources,
    pub work: Option<InventoryWork>,
}
pub(in crate::game_runtime) struct Sources {
    pub effects: PreparedEquipmentEffectInputs,
    pub unwield_source: Option<bace_content::WeenieV1>,
    pub dat: Arc<crate::player_assets::PreparedAvatarDat>,
    pub appearance: crate::player_entry::PreparedEntryAppearanceAssets,
}

impl Runtime {
    pub(in crate::game_runtime::inventory) fn owns_capture(
        &self,
        outcome: &PlayerSnapshotOutcome,
    ) -> bool {
        self.pending.as_ref().and_then(|w| w.gear.as_ref()?.capture) == Some(outcome.correlation)
    }
    pub(in crate::game_runtime::inventory) fn accept_capture(
        &mut self,
        outcome: PlayerSnapshotOutcome,
        unix: u64,
    ) {
        let gear = self
            .pending
            .as_mut()
            .and_then(|w| w.gear.as_mut())
            .expect("matched exchange capture");
        gear.capture = None;
        gear.captured = Some(
            outcome
                .result
                .map(|snapshot| (snapshot, unix))
                .map_err(|e| format!("exchange wearer capture: {e:?}")),
        );
    }
}
impl Gear {
    pub(super) fn new(
        ticket: InventoryTicket,
        transfers: Vec<(EntityId, EntityId)>,
        burden: [u64; 2],
        mut remaining: Vec<(EntityId, u64)>,
    ) -> Self {
        remaining.reverse();
        Self {
            ticket,
            transfers,
            burden,
            remaining,
            capture: None,
            captured: None,
            cold: None,
            physical: None,
            wearers: vec![],
            motions: vec![],
        }
    }
    pub(super) fn operation(&self) -> u64 {
        self.ticket.operation
    }
    fn match_work(
        &self,
        world_epoch: u64,
        operations: Vec<InventoryOperation>,
    ) -> Result<Vec<InventoryWork>, String> {
        if operations.len() != self.wearers.len() {
            return Err("exchange wearer count mismatch".into());
        }
        self.wearers
            .iter()
            .zip(operations)
            .map(|(wearer, operation)| {
                let binding = wearer.snapshot.binding();
                if binding != operation.binding
                    || operation.ticket.operation != self.operation()
                    || operation.equipment.is_none()
                {
                    return Err("exchange wearer operation mismatch".into());
                }
                Ok(InventoryWork {
                    binding,
                    operation,
                    external: vec![],
                    fresh: None,
                    storage_views: vec![],
                    world_epoch,
                })
            })
            .collect()
    }
}
impl GameRuntime {
    pub(super) fn prepare_exchange_physical(
        &self,
        gear: &mut Gear,
        operations: Vec<InventoryOperation>,
    ) -> Result<(), String> {
        let works = gear.match_work(self.bootstrap.world_owner.epoch(), operations)?;
        let mut jobs = Vec::new();
        for (wearer, work) in gear.wearers.iter().zip(works) {
            jobs.push(self.equipment_physical_job(
                &work,
                &wearer.snapshot,
                wearer.unix,
                wearer.sources.dat.clone(),
            )?);
        }
        gear.physical = Some(Box::pin(async move {
            let mut prepared = Vec::new();
            for job in jobs {
                prepared.push(job.await?)
            }
            Ok(prepared)
        }));
        Ok(())
    }
    pub(super) fn finish_exchange_physical(
        &self,
        w: &mut Work,
        operations: Vec<InventoryOperation>,
    ) -> Result<Settlement, String> {
        let gear = w.gear.as_mut().ok_or("missing exchange gear")?;
        let works = gear.match_work(self.bootstrap.world_owner.epoch(), operations)?;
        for (wearer, work) in gear.wearers.iter_mut().zip(works) {
            let mut work = work;
            if matches!(
                work.operation.request,
                InventoryRequest::SplitToContainer { .. }
            ) {
                work.fresh = w.prepared.as_ref().and_then(|p| p.fresh.clone());
            }
            wearer.work = Some(work);
        }
        let ticket = gear.ticket.clone();
        let transfers = std::mem::take(&mut gear.transfers);
        let burden = gear.burden;
        self.freeze_exchange(w, ticket, transfers, burden)
    }
    pub(super) fn poll_exchange_gear(
        &mut self,
        pair: Pair,
        gear: &mut Gear,
    ) -> Result<Option<A>, String> {
        if gear.capture.is_some() {
            return Ok(None);
        }
        if (0..2).any(|i| !self.endpoint_online(pair, i)) {
            return Err("wearer disconnected".into());
        }
        let operation = gear.operation();
        if gear.physical.is_some() {
            return ready(&mut gear.physical)
                .map(|r| {
                    r.map(|prepared| A::PreparePhysical {
                        operation,
                        prepared,
                    })
                })
                .transpose();
        }
        if gear.cold.is_some() {
            let Some(result) = ready(&mut gear.cold) else {
                return Ok(None);
            };
            let (snapshot, unix) = gear.captured.take().ok_or("missing gear snapshot")??;
            gear.wearers.push(Wearer {
                snapshot,
                unix,
                sources: result?,
                work: None,
            });
            gear.remaining.pop();
        }
        let Some(&(actor, revision)) = gear.remaining.last() else {
            let inputs = gear
                .wearers
                .iter()
                .map(|w| w.sources.effects.clone())
                .collect();
            return Ok(Some(A::PrepareEffects { operation, inputs }));
        };
        let binding = *pair
            .parties
            .iter()
            .find(|b| b.actor == actor)
            .ok_or("invalid exchange wearer")?;
        if let Some(result) = &gear.captured {
            let (snapshot, unix) = result.as_ref().map_err(Clone::clone)?;
            if snapshot.binding() != binding {
                return Err("exchange capture session mismatch".into());
            }
            gear.cold = Some(self.transfer_gear_sources(
                PlayerSnapshotOperation::Inventory(gear.operation()),
                &gear.transfers,
                revision,
                snapshot,
                *unix,
            )?);
        } else {
            let correlation = self.token()?;
            let request = Command::PlayerSnapshot(PlayerSnapshotRequest {
                binding,
                correlation,
                operation: Some((PlayerSnapshotOperation::Inventory(operation), revision)),
            });
            match self.simulation.input().try_submit(request) {
                Ok(()) => gear.capture = Some(correlation),
                Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Disconnected(_)) => {
                    return Err("exchange capture owner closed".into());
                }
            }
        }
        Ok(None)
    }
    pub(in crate::game_runtime) fn transfer_gear_sources(
        &self,
        operation: PlayerSnapshotOperation,
        transfers: &[(EntityId, EntityId)],
        revision: u64,
        snapshot: &Arc<PlayerReadSnapshot>,
        unix: u64,
    ) -> Result<Job<Result<Sources, String>>, String> {
        let actor = snapshot.binding().actor;
        let player = crate::player_saves::freeze_player_operation_baseline(
            self.online_saves
                .baseline(actor.0)
                .ok_or("missing exchange actor")?
                .0,
            snapshot,
            operation,
            revision,
            unix,
        )
        .map_err(|e| e.to_string())?;
        let items: Vec<_> = self
            .online_saves
            .operation_inventory_baselines(snapshot)?
            .into_iter()
            .filter_map(|i| match i.placement {
                Some(placement @ ItemPlacementV2::Contained { equipped, .. }) if equipped != 0 => {
                    Some(ItemSaveV4 {
                        previous: ItemSaveV3 {
                            previous: ItemSaveV2 {
                                entity: i.entity,
                                placement,
                            },
                            enchantments: i.enchantments,
                        },
                        construction: i.construction,
                    })
                }
                _ => None,
            })
            .collect();
        let speeches = self.equipment_speeches(
            items
                .iter()
                .filter(|item| transfers.contains(&(EntityId(item.entity.object_id), actor))),
        )?;
        let unwield_source = if matches!(operation, PlayerSnapshotOperation::NpcHandIn { .. }) {
            items
                .iter()
                .find(|i| transfers.contains(&(EntityId(i.entity.object_id), actor)))
                .map(|i| i.entity.state.clone())
        } else {
            None
        };
        let experience = snapshot.item_experience().to_vec();
        let manifest = self.bootstrap.assets.clone();
        let rows = self.assets.spell_rows.clone();
        Ok(Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let mut assets = crate::region_activation::VerifiedRegionAssets::open(&manifest)?;
                let source = &player.player.entity.state;
                let dat = Arc::new(assets.prepare_avatar_dat(source)?);
                let mut effects = crate::equipment_effects::prepare_equipment_effect_inputs(
                    actor,
                    revision,
                    &items,
                    &experience,
                    &dat.spells,
                    &rows,
                )?;
                super::super::equipment::attach_speeches(
                    &mut effects,
                    speeches,
                    &items,
                    &dat.spells,
                    &rows,
                )?;
                let appearance = assets.prepare_entry_appearance(
                    &std::iter::once(source)
                        .chain(items.iter().map(|i| &i.entity.state))
                        .collect::<Vec<_>>(),
                )?;
                Ok(Sources {
                    unwield_source,
                    effects,
                    dat,
                    appearance,
                })
            })
            .await
            .map_err(|e| e.to_string())?
        }))
    }
}
