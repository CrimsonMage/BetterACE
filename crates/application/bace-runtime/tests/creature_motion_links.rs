//! Golden cases from ACE 47edade3 Monster_Melee.cs:267–308,
//! MotionCommand.cs:438–532 and Monster_Combat.cs:154–157.
use bace_runtime::{
    generator_preparation::CreatureAdmissionPolicy,
    region_activation::{RegionAssetManifest, VerifiedRegionAssets},
};
use bace_storage_codec::{PackKey, PackLookup};
use std::path::PathBuf;

#[test]
#[ignore = "requires approved DATs and accepted full native pack"]
fn affected_monsters_keep_authored_attack_and_death_links() {
    let directory = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let mut assets = VerifiedRegionAssets::open(&RegionAssetManifest {
        portal: directory.join("client_portal.dat"),
        cell: directory.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    })
    .unwrap();
    let policy = CreatureAdmissionPolicy {
        corpse_template: 1,
        think_interval: 30,
        corpse_decay_ticks: 900,
    };
    for id in [
        228u32, 231, 233, 4253, 4254, 5710, 5711, 5712, 7092, 7124, 8405, 10806, 10807, 10808,
        12037, 21551, 22909, 23564, 23566, 23617, 24319, 24320, 24325, 24326, 31572, 36031, 36032,
        36036, 43269, 44043, 44297, 44347, 49516, 52290,
    ] {
        let PackLookup::Record(record) = generation
            .lookup(PackKey {
                namespace: 1,
                id: id.into(),
            })
            .unwrap()
        else {
            panic!("WCID {id} absent")
        };
        let mut source = bace_content_tools::decode(record.bytes()).unwrap();
        let physical = assets.prepare_template(&source).unwrap();
        let creature = assets
            .prepare_creature(&source, &physical, policy)
            .unwrap_or_else(|e| panic!("WCID {id}: {e}"));
        let profile = creature.physical.as_ref().unwrap();
        if id == 49516 {
            // ACE Creature.IsNPC (Creature.cs:146). Primalist is a passive
            // object with only HandCombat Ready in DAT motion table 09000032.
            assert!(!profile.attackable && profile.maneuvers.is_empty());
            assert!(creature.physical_motions.is_empty() && creature.death_motions.is_empty());
            assert_eq!(creature.geometry.locomotion.profile.style, 0x8000003c);
            assert!(std::sync::Arc::ptr_eq(
                &creature.geometry.locomotion,
                physical.locomotion.as_ref().unwrap()
            ));
            let mut loadout = bace_runtime::generator_equipment::prepare_creature_loadout(
                bace_types::EntityId(0x8000_0001),
                &source,
                &[],
                &creature,
                &Default::default(),
            )
            .unwrap();
            assets
                .prepare_npc_loadout_motions(&source, &mut loadout, &[], &generation)
                .unwrap();
            assert!(!loadout.profile.attackable && loadout.profile.maneuvers.is_empty());
            assert!(loadout.physical_motions.is_empty() && loadout.death_motions.is_empty());
            assert_eq!(loadout.locomotion_styles[0].profile.style, 0x8000003c);
            assert_eq!(creature.blueprint.capabilities.speed, 0.0);
            continue;
        }
        assert!(creature.blueprint.death_animation_ticks > 0);
        assert!(!creature.death_motions.is_empty());
        assert!(!creature.physical_motions.is_empty());
        if id == 52290 {
            // The Desert Cactus has a body and can die. Its CMT's six
            // attacks have no matching animation and NeverAttack is set.
            assert!(profile.attackable);
            assert!(profile.maneuvers.is_empty());
            assert!(creature.blueprint.combat.strike_offsets.is_empty());
            assert_eq!(creature.blueprint.capabilities.speed, 0.);
            assert_eq!(creature.geometry.maximum_turn_rate, 0.);
            let mut loadout = bace_runtime::generator_equipment::prepare_creature_loadout(
                bace_types::EntityId(0x8000_0001),
                &source,
                &[],
                &creature,
                &Default::default(),
            )
            .unwrap();
            assets
                .prepare_npc_loadout_motions(&source, &mut loadout, &[], &generation)
                .unwrap();
            assert_eq!(loadout.profile.style, profile.style);
            assert!(loadout.profile.attackable && loadout.profile.maneuvers.is_empty());
            assert_eq!(loadout.death_motions.len(), creature.death_motions.len());
            assert_eq!(loadout.locomotion_styles[0].server_run_speed(), 0.0);
            source.properties.bools.retain(|row| row.id != 118);
            assert!(assets.prepare_creature(&source, &physical, policy).is_err());
            continue;
        }
        let hand: Vec<_> = profile
            .maneuvers
            .iter()
            .filter(|m| m.style == 0x8000_003c)
            .map(|m| m.motion)
            .collect();
        assert!(!hand.is_empty());
        assert!(profile.maneuvers.iter().all(|m| !m.hooks.is_empty()));
        match id {
            // Keep duplicate entries when ACE reduces a subsequent attack.
            36036 => assert_eq!(
                hand,
                [
                    0x10000062, 0x10000062, 0x10000063, 0x10000063, 0x10000064, 0x10000064
                ]
            ),
            44297 => assert_eq!(hand, [0x10000062, 0x10000063, 0x10000063, 0x10000064]),
            44043 => {
                assert_eq!(hand.len(), 9);
                assert!(!profile.maneuvers.iter().any(|m| m.style == 0x80000046));
                // TripleSlashHigh resolves to SlashHigh on this body.
                assert!(profile.maneuvers.iter().any(|m| m.style == 0x8000003e
                    && m.attack_type == 0x40
                    && m.height == 1
                    && m.motion == 0x1000005b));
            }
            _ => {}
        }
    }
}
