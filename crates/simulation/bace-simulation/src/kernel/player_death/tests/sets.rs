//! ACE 47edade3 Player_Spells.DequipItemFromSet and WorldObject_Set.GetSpellSet.
//! IDs for tiers 2–4 are from retail SpellTable set 5. Synthetic modifiers
//! make any use of the stale tier in the health calculation observable.
use super::*;
use crate::kernel::player_death::sets::dequip_set;
use crate::{
    DeathSetEffect, PreparedGeneratorEnchantment, PreparedItemExperience, PreparedItemSet,
};

fn spell(spell: u32, caster: u32, duration: f64) -> EnchantmentEntry {
    let mut effect = entry(spell, duration);
    effect.caster = caster;
    effect.spec.category = spell as u16;
    effect.is_set_spell = true;
    effect.spec.set_id = Some(5);
    effect.metadata.has_spell_set_id = true;
    effect.metadata.spell_set_id = 5;
    if spell == 2579 {
        effect.spec.stat_type = 2 | 0x1000 | 0x8000;
        effect.spec.stat_key = 1;
        effect.spec.value = 20.;
    }
    effect
}

fn member(id: u32, order: u64) -> PreparedItemExperience {
    let tiers = [
        (2, vec![2575]),
        (3, vec![2575, 2579]),
        (4, vec![2575, 2572]),
    ]
    .into_iter()
    .map(|(n, ids)| {
        (
            n,
            ids.into_iter()
                .map(|s| PreparedGeneratorEnchantment {
                    target: ACTOR,
                    entry: spell(s, id, 60.),
                })
                .collect(),
        )
    })
    .collect();
    PreparedItemExperience {
        item: EntityId(id),
        actor: ACTOR,
        name: format!("Armor {id}"),
        experience: None,
        set: Some(PreparedItemSet { id: 5, tiers }),
        set_uses_item_levels: false,
        equipment_order: order,
    }
}

#[test]
fn ranked_loss_dispels_surviving_casters_obsolete_tier_and_applies_lower_before_maxima() {
    let mut k = fixture_with_entry(Some(spell(2572, 23, -1.)));
    let mut items = Vec::new();
    for (id, order, mask, bonded) in [(22, 7, 1, 1), (23, 1, 2, 1), (24, 8, 4, 0), (25, 3, 8, 1)] {
        items.push(add(&mut k, id, 0, mask, 1, bonded));
        k.register_item_experience(member(id, order)).unwrap();
    }
    let mut p = prepare(&mut k);
    p.possessions[0].bonded = 1;
    p.possessions.extend(items);
    p.equipped_health
        .extend((22..=25).map(|id| (EntityId(id), 0)));
    k.prepare_player_death(p).map_err(|e| e.0).unwrap();
    let t = k.take_player_death_proposal().unwrap();
    assert_eq!(t.corpse_items, [EntityId(24)]);
    assert_eq!(t.post_death_maxima, [115, 95, 95]);
    assert!(
        matches!(&t.set_effects[..],[(EntityId(24),DeathSetEffect::Remove{spell:2572,layer:1}),(EntityId(24),DeathSetEffect::Update(e))] if e.caster==22 && e.spell==2579 && e.spec.duration == -1.)
    );
    assert!(
        k.magic
            .registry(ACTOR)
            .unwrap()
            .entries()
            .iter()
            .any(|e| e.spell == 2572)
    );
    commit(&mut k, &t);
    assert!(k.item_experience(EntityId(24)).is_none());
    assert!(k.item_experience(EntityId(22)).is_some());
    assert_eq!(k.magic.registry(ACTOR).unwrap().entries(), t.enchantments);
}

#[test]
fn shared_spell_rebinds_twice_in_destroy_then_slippery_order() {
    let mut k = fixture_with_entry(Some(spell(2575, 25, -1.)));
    let mut items = Vec::new();
    for (id, order, mask, bonded) in [(22, 1, 1, 1), (23, 2, 2, 1), (24, 3, 4, -1), (25, 4, 8, -2)]
    {
        items.push(add(&mut k, id, 0, mask, 1, bonded));
        k.register_item_experience(member(id, order)).unwrap();
    }
    let mut p = prepare(&mut k);
    p.possessions[0].bonded = 1;
    p.possessions.extend(items);
    p.equipped_health
        .extend((22..=25).map(|id| (EntityId(id), 0)));
    k.prepare_player_death(p).map_err(|e| e.0).unwrap();
    let t = k.take_player_death_proposal().unwrap();
    assert!(matches!(&t.set_effects[..],[
        (EntityId(25),DeathSetEffect::Update(e)),
        (EntityId(25),DeathSetEffect::Update(temp)),
        (EntityId(24),DeathSetEffect::Remove{spell:2579,layer:1}),
        (EntityId(24),DeathSetEffect::Update(last))
    ] if (e.spell,e.caster)==(2575,24) && temp.spell==2579 && (last.spell,last.caster,last.spec.layer)==(2575,23,1)));
    assert_eq!(t.post_death_maxima, [95; 3]);
    assert_eq!(
        t.enchantments
            .iter()
            .filter(|e| e.spec.set_id == Some(5))
            .collect::<Vec<_>>(),
        [&spell(2575, 23, -1.)]
    );
    commit(&mut k, &t);
    assert_eq!(k.magic.registry(ACTOR).unwrap().entries(), t.enchantments);
}

#[test]
fn level_based_set_loses_its_last_active_tier_and_does_not_dispel_another_set() {
    let changed = member(21, 3);
    let mut equipped = member(22, 1);
    equipped.set_uses_item_levels = true;
    equipped.experience = Some(bace_character::ItemExperience {
        total: 1,
        base: 1,
        maximum_level: 6,
        style: bace_character::ItemExperienceStyle::Fixed,
        revision: 1,
    });
    let mut other = spell(2575, 27, -1.);
    other.spec.set_id = Some(6);
    other.metadata.spell_set_id = 6;
    other.spec.layer = 2;
    let mut registry = EnchantmentRegistry::restore(
        64,
        1,
        vec![spell(2575, 22, -1.), spell(2579, 21, -1.), other.clone()],
    )
    .unwrap();
    let mut changed = changed;
    changed.experience = equipped.experience;
    changed.experience.as_mut().unwrap().total = 2;
    let events = dequip_set(ACTOR, &changed, &[&equipped], &mut registry, 0.).unwrap();
    assert_eq!(
        events,
        [
            DeathSetEffect::Remove {
                spell: 2575,
                layer: 1
            },
            DeathSetEffect::Remove {
                spell: 2579,
                layer: 1
            }
        ]
    );
    assert_eq!(registry.entries(), [other]);
}

#[test]
fn dequip_removes_player_spellbook_entries_but_retains_unrelated_timed_casts_and_procs() {
    use crate::kernel::player_death::sets::remove_worn_spells;
    use bace_content::{Property, WeenieV1};
    let mut source = WeenieV1 {
        schema_version: 1,
        weenie_id: 100,
        class_name: "worn".into(),
        weenie_type: 2,
        last_modified: None,
        properties: Default::default(),
    };
    source
        .properties
        .data_ids
        .push(Property { id: 55, value: 103 });
    source.properties.spell_book = [101, 103, 104, 105, 106]
        .into_iter()
        .map(|id| Property { id, value: 1. })
        .collect();
    let mut entries = (101..=106)
        .map(|id| {
            let mut row = entry(id, if id == 101 || id == 104 { -1. } else { 120. });
            row.caster = 22;
            row
        })
        .collect::<Vec<_>>();
    entries[3].school = MagicSchool::Item;
    entries[3].spec.category = 152;
    entries[4].caster = 23;
    entries[5].school = MagicSchool::Item;
    entries[5].spec.category = 1;
    let mut registry = EnchantmentRegistry::restore(64, 1, entries.clone()).unwrap();
    remove_worn_spells(&mut registry, EntityId(22), Some(&source), false).unwrap();
    // 102 is an independent beneficial click effect, 103 is a proc,
    // 105 belongs to a different caster and 106 targets the item only.
    assert_eq!(
        registry
            .entries()
            .iter()
            .map(|e| e.spell)
            .collect::<Vec<_>>(),
        [102, 103, 105, 106]
    );
    let mut legacy = EnchantmentRegistry::restore(64, 1, entries).unwrap();
    remove_worn_spells(&mut legacy, EntityId(22), None, false).unwrap();
    assert_eq!(legacy.entries(), registry.entries());
}

#[test]
fn item_registry_stages_only_its_own_worn_spells_until_exact_reservation() {
    use crate::kernel::player_death::item_spells::local_patch;
    use bace_content::{Property, WeenieV1};
    let item = EntityId(22);
    let mut source = WeenieV1 {
        schema_version: 1,
        weenie_id: 800,
        class_name: "worn".into(),
        weenie_type: 2,
        last_modified: None,
        properties: Default::default(),
    };
    source
        .properties
        .data_ids
        .push(Property { id: 55, value: 103 });
    source.properties.spell_book = [101, 103, 104, 105, 106]
        .into_iter()
        .map(|id| Property { id, value: 1. })
        .collect();
    let mut entries = (101..=106)
        .map(|id| {
            let mut row = entry(id, -1.);
            row.caster = item.0;
            row.school = MagicSchool::Item;
            row.spec.category = 1;
            row
        })
        .collect::<Vec<_>>();
    entries[3].spec.category = 152; // actor aura
    entries[4].caster = 23; // external enchantment
    let registry = EnchantmentRegistry::restore(64, 1, entries.clone()).unwrap();
    let patch = local_patch(item, &registry, &source).unwrap().unwrap();
    assert_eq!(patch.before, entries);
    assert_eq!(patch.after_revision, 2);
    assert_eq!(
        patch.after.iter().map(|e| e.spell).collect::<Vec<_>>(),
        [102, 103, 104, 105]
    );
    let mut magic = crate::magic::Magic::new(64);
    magic.register_registry(item, registry, false, 0.).unwrap();
    let patches = [patch];
    assert!(magic.validate_equipment_registries(&patches).is_err());
    magic.reserve_registry(item, true, 0.).unwrap();
    let mut stale = patches.clone();
    stale[0].before_revision += 1;
    assert!(magic.validate_equipment_registries(&stale).is_err());
    assert_eq!(magic.registry(item).unwrap().entries(), entries);
    magic.validate_equipment_registries(&patches).unwrap();
    magic.adopt_equipment_registries(&patches);
    assert_eq!(magic.registry(item).unwrap().entries(), patches[0].after);
}
