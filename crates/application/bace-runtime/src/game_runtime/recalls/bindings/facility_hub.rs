//! Direct inventory Use. Reuse the bounded Sanctuary motion lane, retaining
//! the original item revision while preparing the sending and destination.
use super::*;
use bace_simulation::{FacilityHubError as E, PreparedFacilityHubGem as Gem};
use bace_storage_codec::{PackGeneration, PackKey, PackLookup};
use bace_wire::{SimpleGameEvent as Simple, WeenieError as Error};

pub(super) struct Source {
    pub revision: u64,
    pub program: Option<Gem>,
}
pub(super) type Preparation = Job<(SessionKey, Result<Gem, String>)>;

fn resolve(
    generation: &PackGeneration,
    spells: &bace_dat::SpellTable,
    source: &bace_content::WeenieV1,
    revision: u64,
) -> Result<Gem, String> {
    let PackLookup::Record(record) = generation
        .lookup(PackKey {
            namespace: 38,
            id: 5175,
        })
        .map_err(|e| e.to_string())?
    else {
        return Err("Facility Hub spell row missing".into());
    };
    if record.schema() != 1 || record.bytes().len() > 64 * 1024 {
        return Err("invalid Facility Hub spell row".into());
    }
    let bace_content::WorldRecordV1::Spell(row) =
        bace_content_tools::decode_world_record(record.bytes())?
    else {
        return Err("invalid Facility Hub spell record".into());
    };
    let base = spells
        .spells
        .get(&5175)
        .ok_or("Facility Hub spell DAT entry missing")?;
    if base.target_effect != 16 || base.caster_effect != 0 || base.formula.first() != Some(&3) {
        return Err("unsupported Facility Hub spell effects".into());
    }
    let native =
        crate::native_magic_assets::prepare_instant_native_magic_spell(5175, base, &row, None)?;
    Gem::prepare(
        source,
        revision,
        &crate::player_assets::prepare_item_activation_requirements(source)?,
        &native.definition,
    )
    .ok_or_else(|| "unsupported Facility Hub item program".into())
}

impl BindingRuntime {
    pub(super) fn receive_gem(&mut self) -> Result<(), String> {
        if let Some((key, result)) = ready(&mut self.gem_job) {
            let pending = self
                .pending
                .get_mut(&key)
                .ok_or("portal gem owner missing")?;
            let gem = pending.gem.as_mut().ok_or("portal gem intent missing")?;
            match result {
                Ok(program) => {
                    gem.program = Some(program);
                    pending.phase = BindingPhase::GemRegion;
                }
                Err(reason) => pending.phase = BindingPhase::Failed(reason),
            }
        }
        Ok(())
    }

    pub(in crate::game_runtime::recalls) fn gem_region_failed(
        &mut self,
        key: SessionKey,
        reason: &str,
    ) -> bool {
        if let Some(p) = self.pending.get_mut(&key)
            && matches!(p.phase, BindingPhase::GemRegion)
        {
            p.phase = BindingPhase::Failed(reason.to_owned());
            return true;
        }
        false
    }
}

impl GameRuntime {
    pub(super) fn advance_hub_gem(&mut self, key: SessionKey) -> Result<(), String> {
        let token = self.token()?;
        let owner = &mut self.recalls.bindings;
        let p = owner
            .pending
            .get_mut(&key)
            .ok_or("portal gem owner missing")?;
        let gem = p.gem.as_ref().ok_or("portal gem intent missing")?;
        match &p.phase {
            BindingPhase::GemPrepare if owner.gem_job.is_none() => {
                let Some(item) = self
                    .online_saves
                    .inventory_baseline(p.binding.actor.0, p.object.0)
                    .filter(|item| item.entity.mutation_revision == gem.revision)
                else {
                    p.phase = BindingPhase::Failed("stale Facility Hub inventory source".into());
                    return Ok(());
                };
                let Some(spells) = self
                    .sessions
                    .get(&key)
                    .and_then(|s| s.loading.as_ref())
                    .and_then(|l| l.spell_table.clone())
                else {
                    p.phase = BindingPhase::Failed("Facility Hub spell table missing".into());
                    return Ok(());
                };
                let generation = self.bootstrap.pack.generation.clone();
                let source = item.entity.state.clone();
                let revision = gem.revision;
                owner.gem_job = Some(Box::pin(async move {
                    let result = tokio::task::spawn_blocking(move || {
                        resolve(&generation, &spells, &source, revision)
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|res| res);
                    (key, result)
                }));
                p.phase = BindingPhase::GemPreparing;
            }
            BindingPhase::GemRegion => {
                if self.recalls.regions.values().any(|session| *session == key) {
                    return Ok(());
                }
                let Some(world) = self.world.as_ref() else {
                    return Ok(());
                };
                let block = gem.program.ok_or("portal gem spell missing")?.landblock();
                if world.regions.prepared_region(block).is_some() {
                    p.phase = BindingPhase::Capture;
                } else {
                    match self.simulation.input().try_submit(Command::Generator(
                        bace_simulation::GeneratorCommand {
                            correlation: token,
                            action: bace_simulation::GeneratorAction::RequestRegion {
                                landblock: block,
                                permanent: false,
                            },
                        },
                    )) {
                        Ok(()) => {
                            self.request_regions.insert(token, (key, block));
                            self.recalls.regions.insert(token, key);
                        }
                        Err(TrySendError::Full(_)) => {}
                        Err(TrySendError::Disconnected(_)) => {
                            return Err("portal gem region channel closed".into());
                        }
                    }
                }
            }
            BindingPhase::Failed(reason) => {
                let binding = p.binding;
                let failure = reason.clone();
                if self.publish_hub_result(binding, Err(E::Invalid))? {
                    self.recalls.bindings.failures.insert(key, failure);
                    self.recalls.bindings.pending.remove(&key);
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(in crate::game_runtime) fn publish_hub_result(
        &mut self,
        binding: CharacterBinding,
        result: Result<(), E>,
    ) -> Result<bool, String> {
        let Some(r) = self.players.replication(binding.actor) else {
            return Ok(true);
        };
        if r.binding != binding
            || self
                .sessions
                .get(&r.key)
                .is_none_or(|s| s.disconnected || s.terminated)
        {
            return Ok(true);
        }
        if self.network_output.len() >= self.limits.messages {
            return Ok(false);
        }
        let batch = r
            .events
            .project_inventory(
                binding,
                &result_steps(result),
                &mut r.item_properties,
                binding_objects(self.limits.message_bytes),
                binding_limits(self.limits.message_bytes),
            )
            .map_err(|e| format!("portal gem result: {e:?}"))?;
        self.network_output.push_back(
            crate::game_messages::session_batch_command(r.key, batch).map_err(|e| e.to_string())?,
        );
        Ok(true)
    }
}

pub(super) fn result_steps(result: Result<(), E>) -> [P<'static>; 2] {
    let error = |code: Error| P::Simple(Simple::WeenieError(code as u32));
    let message = match result {
        Ok(()) => P::System {
            text: "You have been teleported.",
            chat_type: 7,
        },
        Err(E::Level) => P::Social(bace_wire::SocialEvent::Transient(
            "You are not high enough level to use that!",
        )),
        Err(E::Cooldown) => P::Social(bace_wire::SocialEvent::Transient(
            "You have used this item too recently",
        )),
        Err(E::ArcaneLore) => P::Group(bace_wire::GroupEvent::ErrorWithString {
            code: bace_wire::WeenieErrorWithString::YourIsTooLowToUseItemMagic as u32,
            text: "Arcane Lore",
        }),
        Err(E::Busy) => error(Error::YoureTooBusy),
        Err(E::Airborne) => error(Error::YouCantDoThatWhileInTheAir),
        Err(E::RecentPk) => error(Error::YouHaveBeenInPKBattleTooRecently),
        Err(E::Invalid) => error(Error::YouFailToTeleport),
    };
    [message, P::Simple(Simple::UseDone(0))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facility_hub_ace_feedback_is_private_and_finishes_the_action() {
        assert!(matches!(
            result_steps(Ok(())),
            [
                P::System {
                    text: "You have been teleported.",
                    chat_type: 7
                },
                P::Simple(Simple::UseDone(0)),
            ]
        ));
        for (failure, text) in [
            (E::Level, "You are not high enough level to use that!"),
            (E::Cooldown, "You have used this item too recently"),
        ] {
            assert!(matches!(result_steps(Err(failure)), [
                P::Social(bace_wire::SocialEvent::Transient(message)),
                P::Simple(Simple::UseDone(0)),
            ] if message==text));
        }
        assert!(matches!(
            result_steps(Err(E::ArcaneLore)),
            [
                P::Group(bace_wire::GroupEvent::ErrorWithString {
                    code: 0x4c9,
                    text: "Arcane Lore"
                }),
                P::Simple(Simple::UseDone(0)),
            ]
        ));
        for (failure, code) in [(E::RecentPk, 0x4cc), (E::Airborne, 0x4eb), (E::Busy, 0x1d)] {
            assert!(matches!(result_steps(Err(failure)), [
                P::Simple(Simple::WeenieError(actual)),
                P::Simple(Simple::UseDone(0)),
            ] if actual==code));
        }
    }

    #[test]
    #[ignore = "requires approved retail DAT and accepted world pack"]
    fn facility_hub_native_program_requires_complete_use_and_failure_branches() {
        use std::path::PathBuf;
        let directory = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
        let mut dat = bace_dat::DatArchive::open(directory.join("client_portal.dat")).unwrap();
        let spells =
            bace_dat::SpellTable::decode(&dat.read(bace_dat::SpellTable::RECORD_ID).unwrap())
                .unwrap();
        let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let pack = bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap();
        let PackLookup::Record(record) = pack
            .lookup(PackKey {
                namespace: 1,
                id: 49563,
            })
            .unwrap()
        else {
            panic!("missing accepted Facility Hub gem")
        };
        let gem = bace_content_tools::decode(record.bytes()).unwrap();
        let program = resolve(&pack, &spells, &gem, 1).unwrap();
        assert_eq!(program.landblock(), 0x8a02);
        for case in 0..8 {
            let mut wrong = gem.clone();
            let p = &mut wrong.properties;
            match case {
                0 => p.emotes.retain(|row| row.category != 13),
                1 => p.emotes[0].actions[0].message = Some("FacilityHubFound_1111".into()),
                2 => p.bools.retain(|v| v.id != 63),
                3 => p.ints.retain(|v| v.id != 109),
                4 => p.ints.retain(|v| v.id != 369),
                5 => p.ints.retain(|v| v.id != 280),
                6 => p.data_ids.retain(|v| v.id != 27),
                _ => p.floats.retain(|v| v.id != 167),
            }
            assert!(
                resolve(&pack, &spells, &wrong, 1).is_err(),
                "altered gem case {case}"
            );
        }
    }
}
