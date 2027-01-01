//! ACE Creature_Magic.CalculateManaUsage and Player_Magic.CalculateManaUsage.
mod magic_common;
use bace_gameplay_api::{CastChange, CastRejection};
use magic_common::*;
fn cast(mut k: Kernel, base: u32, wand: Option<(u32, u32)>) -> Result<u32, CastRejection> {
    let mut profile = bace_magic::MagicDamageProfile::neutral(true);
    profile.wand_spell_cost = wand;
    k.register_magic_damage_profile(EntityId(1), profile)
        .unwrap();
    let mut prepared = spell(
        100,
        SpellEffect::Boost {
            vital: bace_magic::Vital::Stamina,
            minimum: 1,
            maximum: 1,
        },
    );
    prepared.spell.base_mana = base;
    k.register_magic_spell(prepared).unwrap();
    k.enqueue(Command::Cast {
        context: context(1),
        request: CastRequest::Targeted {
            target: EntityId(1),
            spell: 100,
        },
    })
    .unwrap();
    for _ in 0..60 {
        step(&mut k);
    }
    let result = std::iter::from_fn(|| k.take_cast_outcome())
        .last()
        .unwrap()
        .result?;
    assert!(matches!(result, CastChange::Completed { .. }));
    Ok(k.world()
        .vital(EntityId(1), EntityVital::Mana)
        .unwrap()
        .current)
}
#[test]
fn held_wand_cost_controls_admission_and_release() {
    // This is an ordinary learned spell. A matching held SpellDID overrides
    // only the price. Player_Magic.DoCastSpell_Inner charges the player.
    assert_eq!(cast(kernel(64), 150, Some((100, 7))), Ok(93));
    assert_eq!(
        cast(kernel(64), 150, None),
        Err(CastRejection::InsufficientMana)
    );
    assert_eq!(
        cast(kernel(64), 7, Some((100, 150))),
        Err(CastRejection::InsufficientMana)
    );
    assert_eq!(cast(kernel(64), 7, Some((101, 150))), Ok(93));
}
#[test]
fn matching_wand_without_item_mana_cost_uses_zero_before_conversion() {
    // Creature_Magic.CalculateManaUsage returns zero before conversion.
    // Trained GetManaCost applies the minimum of one even to a zero base.
    assert_eq!(cast(kernel(64), 150, Some((100, 0))), Ok(100));
    assert_eq!(
        cast(
            kernel_with_school_values(64, [1000; 5]),
            150,
            Some((100, 0))
        ),
        Ok(99)
    );
}
#[test]
fn trained_conversion_can_make_an_unaffordable_spell_castable() {
    let mana = cast(kernel_with_school_values(64, [1000; 5]), 101, None).unwrap();
    assert!((1..100).contains(&mana), "remaining {mana}");
}
