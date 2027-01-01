//! Native transfer path, including the accepted player/monster resource phases.
//! Values from pinned GDLE DoTransferSpell, with ACE-World v0.9.295 rates.
mod magic_common;
use bace_gameplay_api::{CastOrigin, CastRejection};
use bace_magic::{MagicDamageProfile, Vital};
use bace_simulation::CombatEvent;
use magic_common::*;

fn drain(vital: Vital, proportion: f32, loss: f32, cap: u32) -> PreparedMagicSpell {
    let mut result = spell(
        100,
        SpellEffect::Transfer {
            source: vital,
            destination: vital,
            source_is_caster: false,
            destination_is_caster: true,
            proportion,
            loss,
            cap,
        },
    );
    result.spell.harmful = true;
    result
}
fn setup(spell: PreparedMagicSpell) -> Kernel {
    let mut k = kernel_with_two_monsters();
    for id in 1..=3 {
        let mut profile = MagicDamageProfile::neutral(id == 1);
        // Only the player gets natural resistance from these attributes.
        profile.base_strength = 300;
        profile.base_endurance = 300;
        if id == 3 {
            profile.resistances[8].quality.raw = 0.75;
        }
        k.register_magic_damage_profile(EntityId(id), profile)
            .unwrap();
    }
    k.register_magic_spell(spell).unwrap();
    k
}
fn start(k: &mut Kernel, actor: u32, target: u32) {
    let request = CastRequest::Targeted {
        target: EntityId(target),
        spell: 100,
    };
    if actor == 1 {
        k.enqueue(Command::Cast {
            context: context(1),
            request,
        })
        .unwrap();
    } else {
        k.cast_from_server(
            CastOrigin::Monster {
                actor: EntityId(actor),
                event: 1,
            },
            request,
        )
        .unwrap();
    }
}
fn current(k: &Kernel, id: u32, v: EntityVital) -> u32 {
    k.world().vital(EntityId(id), v).unwrap().current
}
#[test]
fn drain_health_uses_the_victims_current_pool_and_resistance_once() {
    // Drain Health Other I (1237). Truncate before doubling, then credit
    // only the damage actually dealt. NPCs never inherit natural protection.
    for (actor, target, taken) in [(1, 2, 12), (2, 3, 9), (2, 1, 6)] {
        let mut k = setup(drain(Vital::Health, 0.25, -1., 60));
        start(&mut k, actor, target);
        for _ in 0..90 {
            step(&mut k);
        }
        assert_eq!(current(&k, target, EntityVital::Health), 50 - taken);
        assert_eq!(current(&k, actor, EntityVital::Health), 50 + 2 * taken);
        assert_eq!(current(&k, actor, EntityVital::Mana), 90);
        assert_eq!(current(&k, target, EntityVital::Mana), 100);
        let mut hits = vec![];
        while let Some(event) = k.take_combat_event() {
            if let CombatEvent::Damage {
                attacker,
                target,
                amount,
                ..
            } = event
            {
                hits.push((attacker, target, amount));
            }
        }
        assert_eq!(hits, [(Some(EntityId(actor)), EntityId(target), taken)]);
    }
}
#[test]
fn drain_mana_respects_post_cost_room_and_full_stamina_cannot_drain() {
    for (actor, target) in [(1, 2), (2, 3)] {
        // Drain Mana Other I (1260) offers 20, but only ten are missing.
        // Player pays on release and monster on admission.
        let mut k = setup(drain(Vital::Mana, 0.1, -1., 60));
        start(&mut k, actor, target);
        assert_eq!(
            current(&k, actor, EntityVital::Mana),
            if actor == 1 { 100 } else { 90 }
        );
        for _ in 0..30 {
            step(&mut k);
        }
        assert_eq!(current(&k, actor, EntityVital::Mana), 100);
        assert_eq!(current(&k, target, EntityVital::Mana), 95);
        let mut k = setup(drain(Vital::Stamina, 0.1, -1., 60));
        start(&mut k, actor, target);
        for _ in 0..30 {
            step(&mut k);
        }
        assert_eq!(current(&k, actor, EntityVital::Mana), 90);
        assert_eq!(current(&k, actor, EntityVital::Stamina), 100);
        assert_eq!(current(&k, target, EntityVital::Stamina), 100);
    }
}
#[test]
fn same_pool_drain_cannot_create_health_even_when_the_target_is_omitted() {
    for request in [
        CastRequest::Targeted {
            target: EntityId(1),
            spell: 100,
        },
        CastRequest::Untargeted { spell: 100 },
    ] {
        let mut k = setup(drain(Vital::Health, 0.25, -1., 60));
        k.enqueue(Command::Cast {
            context: context(1),
            request,
        })
        .unwrap();
        step(&mut k);
        assert_eq!(
            k.take_cast_outcome().unwrap().result,
            Err(CastRejection::InvalidTarget)
        );
        assert_eq!(current(&k, 1, EntityVital::Health), 50);
        assert_eq!(current(&k, 1, EntityVital::Mana), 100);
    }
}

#[test]
fn signed_self_conversion_between_different_vitals_remains_valid() {
    let mut k = kernel(64);
    k.register_magic_damage_profile(EntityId(1), MagicDamageProfile::neutral(true))
        .unwrap();
    k.register_magic_spell(spell(
        100,
        SpellEffect::Transfer {
            source: Vital::Stamina,
            destination: Vital::Health,
            source_is_caster: true,
            destination_is_caster: true,
            proportion: 0.5,
            loss: -1.,
            cap: 0,
        },
    ))
    .unwrap();
    start(&mut k, 1, 1);
    for _ in 0..30 {
        step(&mut k);
    }
    assert_eq!(current(&k, 1, EntityVital::Mana), 90);
    assert_eq!(current(&k, 1, EntityVital::Stamina), 75);
    assert_eq!(current(&k, 1, EntityVital::Health), 100);
}

#[test]
fn live_drain_protection_uses_the_enchanted_float_before_truncation() {
    let mut k = setup(drain(Vital::Health, 0.25, -1., 60));
    let mut victim = MagicDamageProfile::neutral(false);
    victim.resistances[8].quality.raw = 0.8;
    k.register_magic_damage_profile(EntityId(2), victim)
        .unwrap();
    k.register_magic_spell(spell(
        101,
        SpellEffect::Enchantment(bace_magic::EnchantmentSpec {
            category: 900,
            power: 100,
            duration: 30.,
            layer: 1,
            stat_type: 0x5008,
            stat_key: 125,
            value: 0.7,
            beneficial: true,
            set_id: None,
        }),
    ))
    .unwrap();
    k.register_enchantment_metadata(101, Default::default())
        .unwrap();
    start(&mut k, 1, 2);
    step(&mut k);
    k.cast_from_server(
        CastOrigin::Emote {
            actor: EntityId(2),
            event: 1,
            instant: true,
        },
        CastRequest::Targeted {
            target: EntityId(2),
            spell: 101,
        },
    )
    .unwrap();
    for _ in 0..30 {
        step(&mut k);
    }
    // GDLE Qualities.cpp EnchantFloat gives 0.5600000023841858. Using
    // the f64 detail multipliers would truncate the debit to six.
    assert_eq!(current(&k, 2, EntityVital::Health), 43);
    assert_eq!(current(&k, 1, EntityVital::Health), 64);
}

#[test]
fn dead_creature_cannot_supply_mana_even_if_it_dies_during_windup() {
    for during_windup in [false, true] {
        let mut k = setup(drain(Vital::Mana, 0.1, -1., 60));
        let mut lethal = drain(Vital::Health, 1., 0., 0);
        lethal.spell.id = 101;
        k.register_magic_spell(lethal).unwrap();
        if during_windup {
            start(&mut k, 1, 2);
            step(&mut k);
        }
        k.cast_from_server(
            CastOrigin::Emote {
                actor: EntityId(3),
                event: 1,
                instant: true,
            },
            CastRequest::Targeted {
                target: EntityId(2),
                spell: 101,
            },
        )
        .unwrap();
        assert_eq!(current(&k, 2, EntityVital::Health), 0);
        if !during_windup {
            start(&mut k, 1, 2);
        }
        for _ in 0..30 {
            step(&mut k);
        }
        assert_eq!(current(&k, 2, EntityVital::Mana), 100);
        assert_eq!(current(&k, 1, EntityVital::Mana), 100);
    }
}
