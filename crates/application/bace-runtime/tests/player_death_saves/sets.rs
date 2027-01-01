use super::*;
use bace_runtime::enchantment_saves::freeze_enchantment;
use bace_simulation::DeathSetEffect;

#[test]
fn committed_set_tier_has_only_surviving_casters_and_matches_the_private_transcript() {
    let (mut player, mut ticket, mut items, positions) = fixture();
    let survivor = EntityId(ITEM.0 + 4);
    ticket.inventory.proposal.changes[0]
        .before
        .as_mut()
        .unwrap()
        .place = ItemPlace::Contained {
        container: PLAYER,
        slot: 0,
        equipped: 1,
    };
    items[0]
        .entity
        .state
        .properties
        .ints
        .push(Property { id: 265, value: 5 });
    items[0].placement = Some(ItemPlacementV2::Contained {
        container: PLAYER.0,
        slot: 0,
        equipped: 1,
        pack_slot: false,
    });
    let mut peer = items[0].clone();
    peer.entity.object_id = survivor.0;
    peer.placement = Some(ItemPlacementV2::Contained {
        container: PLAYER.0,
        slot: 0,
        equipped: 2,
        pack_slot: false,
    });
    items[0]
        .entity
        .state
        .properties
        .ints
        .push(Property { id: 379, value: 20 });
    peer.entity
        .state
        .properties
        .ints
        .push(Property { id: 379, value: 5 });
    player
        .player
        .entity
        .state
        .properties
        .ints
        .push(Property { id: 379, value: 25 });
    items.push(peer);
    let mut old = entry(2572);
    old.spec.duration = -1.;
    old.is_set_spell = true;
    old.caster = survivor.0;
    old.spec.set_id = Some(5);
    old.metadata.has_spell_set_id = true;
    old.metadata.spell_set_id = 5;
    player.enchantments.push(freeze_enchantment(&old).unwrap());
    ticket.before_enchantments.push(old.clone());
    let mut lower = old;
    lower.spell = 2579;
    ticket.enchantments.push(lower.clone());
    ticket.set_effects = vec![
        (
            ITEM,
            DeathSetEffect::Remove {
                spell: 2572,
                layer: 1,
            },
        ),
        (ITEM, DeathSetEffect::Update(lower.clone())),
    ];
    assert!(freeze(&player, &ticket, &items, &positions).is_err());
    ticket.gear_health = Some(5);
    let saved = freeze(&player, &ticket, &items, &positions).unwrap();
    let row = saved
        .operation
        .snapshots
        .iter()
        .find(|row| row.object_id == PLAYER.0)
        .unwrap();
    let restored = PlayerSaveV6::decode_or_migrate(&row.bytes).unwrap();
    assert!(
        restored
            .player
            .entity
            .state
            .properties
            .ints
            .iter()
            .any(|p| p.id == 379 && p.value == 5)
    );
    assert_eq!(
        restored.enchantments,
        [
            freeze_enchantment(&entry(666)).unwrap(),
            freeze_enchantment(&lower).unwrap()
        ]
    );
    items[2].entity.state.properties.ints[0].value = 6;
    assert!(freeze(&player, &ticket, &items, &positions).is_err());
    items[2].entity.state.properties.ints[0].value = 5;
    ticket.set_effects.pop();
    assert!(freeze(&player, &ticket, &items, &positions).is_err());
    lower.caster = ITEM.0;
    ticket.enchantments[1] = lower.clone();
    ticket
        .set_effects
        .push((ITEM, DeathSetEffect::Update(lower)));
    assert!(freeze(&player, &ticket, &items, &positions).is_err());
}
