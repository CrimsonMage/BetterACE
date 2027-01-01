//! Food.cs ApplyConsumable / CastSpell. Resolve the built-in spell on the
//! bounded cold worker; publication belongs to the durable item receipt.
use crate::region_activation::RegionAssetManifest;
use crate::server_magic_assets::{ServerMagicAssets, ServerMagicWork};
use bace_content::WeenieV1;
use bace_magic::SpellEffect;
use bace_replication::InventoryProjection;
use bace_simulation::{HealingKitTicket, MagicEvent, PreparedMagicDefinition};
use bace_storage_codec::PackGeneration;
use bace_types::EntityId;
use std::sync::Arc;

pub(super) fn prepare(
    manifest: &RegionAssetManifest,
    generation: &Arc<PackGeneration>,
    item: &WeenieV1,
    actor: EntityId,
) -> Result<Option<Arc<PreparedMagicDefinition>>, String> {
    let Some(spell) = item.properties.data_ids.iter().find(|p| p.id == 28) else {
        return Ok(None);
    };
    if item.weenie_type != 18 || spell.value == 0 {
        return Err("invalid food spell source".into());
    }
    prepare_with_assets(
        &mut ServerMagicAssets::open(manifest)?,
        generation,
        item,
        actor,
        spell.value,
    )
    .map(Some)
}

fn prepare_with_assets(
    assets: &mut ServerMagicAssets,
    generation: &Arc<PackGeneration>,
    item: &WeenieV1,
    actor: EntityId,
    spell: u32,
) -> Result<Arc<PreparedMagicDefinition>, String> {
    let prepared = assets.prepare(&ServerMagicWork {
        token: 1,
        actor,
        source_revision: 0,
        source: Arc::new(item.clone()),
        generation: generation.clone(),
        spell,
        instant: true,
        motion: None,
    })?;
    let definition = prepared.spell.definition;
    match &definition.spell.spell.effect {
        SpellEffect::Enchantment(spec) if definition.metadata.is_some() && spec.duration > 0. => {}
        SpellEffect::Dispel(_) => {}
        _ => return Err(format!("unsupported food spell {spell}")),
    }
    Ok(Arc::new(definition))
}

#[derive(Default)]
pub(in crate::game_runtime) struct Output {
    update: Option<bace_wire::Enchantment>,
    dispels: Vec<(u16, u16)>,
}

impl Output {
    pub(super) fn append<'a>(
        &'a mut self,
        ticket: &HealingKitTicket,
        steps: &mut Vec<InventoryProjection<'a>>,
    ) -> Result<(), String> {
        let Some(change) = &ticket.spell_change else {
            return Ok(());
        };
        self.append_registry(ticket.context.actor, change, steps)
    }

    pub(in crate::game_runtime) fn append_registry<'a>(
        &'a mut self,
        actor: EntityId,
        change: &bace_simulation::ItemExperienceRegistryChange,
        steps: &mut Vec<InventoryProjection<'a>>,
    ) -> Result<(), String> {
        if change.actor != actor {
            return Err("spell recipient mismatch".into());
        }
        let event = match change.events.as_slice() {
            [MagicEvent::Enchantment { actor, entry }] if *actor == change.actor => {
                // The proposal retains the native spell definition as charged.
                // Do not resolve a new catalog generation during output retries.
                let definition = crate::enchantment_saves::EnchantmentDefinition {
                    school: entry.school,
                    is_set_spell: entry.is_set_spell,
                    is_level8_aura: entry.is_level8_aura,
                    category: entry.spec.category,
                    power: entry.spec.power,
                    degrade_modifier: entry.metadata.degrade_modifier,
                    degrade_limit: entry.metadata.degrade_limit,
                    stat_type: entry.spec.stat_type,
                    stat_key: entry.spec.stat_key,
                    beneficial: entry.spec.beneficial,
                };
                let projection = crate::enchantment_saves::prepare_enchantment_projection(
                    entry,
                    Some(definition),
                )
                .map_err(|e| e.to_string())?;
                let projected = bace_replication::project_enchantments(&[projection], 1)
                    .map_err(|e| format!("food enchantment {e:?}"))?;
                let update = projected
                    .additive
                    .into_iter()
                    .chain(projected.multiplicative)
                    .chain(projected.cooldown)
                    .next()
                    .ok_or("empty food spell projection")?;
                bace_wire::MagicEvent::UpdateEnchantment(self.update.insert(update))
            }
            [MagicEvent::EnchantmentsRemoved { actor, entries }] if *actor == change.actor => {
                if entries.is_empty() {
                    return Ok(());
                }
                self.dispels = entries
                    .iter()
                    .map(|&(spell, layer)| {
                        Ok((
                            u16::try_from(spell).map_err(|_| "food dispel spell width")?,
                            layer,
                        ))
                    })
                    .collect::<Result<_, String>>()?;
                bace_wire::MagicEvent::DispelMultiple(&self.dispels)
            }
            _ => return Err("invalid food spell output".into()),
        };
        steps.push(InventoryProjection::Magic(event));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_storage_codec::{PackKey, PackLookup};
    use std::path::PathBuf;

    #[test]
    #[ignore = "requires approved DATs and accepted full native pack"]
    fn every_food_with_a_spell_resolves_and_can_be_projected() {
        let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let pack = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
        let generation = Arc::new(
            pack.open(path.parent().unwrap(), Default::default())
                .unwrap(),
        );
        let dat = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
        let mut assets = ServerMagicAssets::open(&RegionAssetManifest {
            portal: dat.join("client_portal.dat"),
            cell: dat.join("client_cell_1.dat"),
            portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4"
                .into(),
            cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
            store: None,
        })
        .unwrap();
        let actor = EntityId(1);
        let mut cursor = Some(PackKey {
            namespace: 0,
            id: u64::MAX,
        });
        let mut enchantments = std::collections::BTreeSet::new();
        let mut dispels = Vec::new();
        let mut foods = 0;
        'scan: loop {
            let batch = generation.scan(cursor, 256).unwrap();
            if batch.is_empty() {
                break;
            }
            for (key, lookup) in batch {
                cursor = Some(key);
                if key.namespace != 1 {
                    break 'scan;
                }
                let PackLookup::Record(record) = lookup else {
                    continue;
                };
                let item = bace_content_tools::decode(record.bytes()).unwrap();
                if item.weenie_type != 18 {
                    continue;
                }
                let Some(spell) = item
                    .properties
                    .data_ids
                    .iter()
                    .find(|p| p.id == 28)
                    .map(|p| p.value)
                else {
                    continue;
                };
                foods += 1;
                let def = prepare_with_assets(&mut assets, &generation, &item, actor, spell)
                    .unwrap_or_else(|e| panic!("food {} spell {spell} {e}", item.weenie_id));
                let source = &def.spell.spell;
                assert_eq!(source.id, spell);
                match &source.effect {
                    SpellEffect::Enchantment(spec) => {
                        assert!(spec.set_id.is_none());
                        let mut registry = bace_magic::EnchantmentRegistry::new(8).unwrap();
                        let entry = registry
                            .add(
                                bace_magic::EnchantmentEntry {
                                    spell,
                                    caster: 10,
                                    school: source.school,
                                    spec: spec.clone(),
                                    start_time: 0.,
                                    is_set_spell: false,
                                    is_level8_aura: false,
                                    metadata: def.metadata.unwrap(),
                                },
                                1.,
                                false,
                            )
                            .unwrap()
                            .entry;
                        crate::enchantment_saves::freeze_enchantment(&entry).unwrap();
                        let change = bace_simulation::ItemExperienceRegistryChange {
                            actor,
                            capacity: 8,
                            before_revision: 0,
                            before: vec![],
                            after_revision: registry.revision(),
                            after: registry.into_entries(),
                            events: vec![MagicEvent::Enchantment { actor, entry }],
                        };
                        let ticket = HealingKitTicket {
                            operation: 1,
                            context: bace_gameplay_api::ActionContext {
                                actor,
                                account: bace_types::AccountId(1),
                                session: bace_gameplay_api::SessionId(1),
                                sequence: 1,
                            },
                            target: actor,
                            patient: None,
                            unlock: None,
                            learned_spell: None,
                            contract: None,
                            inventory: None,
                            actor_revision: 1,
                            vitals: vec![],
                            spell_change: Some(Arc::new(change)),
                            proficiency: None,
                            success: true,
                            critical: false,
                            heal_amount: 0,
                            stamina_cost: 0,
                        };
                        let mut output = Output::default();
                        let mut steps = Vec::new();
                        output.append(&ticket, &mut steps).unwrap();
                        assert!(matches!(
                            steps.as_slice(),
                            [InventoryProjection::Magic(
                                bace_wire::MagicEvent::UpdateEnchantment(_)
                            )]
                        ));
                        enchantments.insert(spell);
                    }
                    SpellEffect::Dispel(spec) => {
                        assert_eq!((spec.minimum_power, spec.maximum_power), (0, 335));
                        assert_eq!((spec.minimum_count, spec.maximum_count), (1, 3));
                        assert!(spec.harmful && !spec.beneficial && spec.school.is_none());
                        dispels.push(spell);
                    }
                    _ => panic!("unsupported food spell {spell}"),
                }
            }
        }
        assert_eq!(foods, 18);
        assert_eq!(enchantments.len(), 14);
        assert_eq!(dispels, [4206, 4206]);
    }
}
