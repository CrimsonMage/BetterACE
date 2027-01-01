//! Pinned complete release and approved local DAT. No client assets are stored here.
use bace_content::WorldRecordV1;
use bace_gameplay_api::{CharacterBinding, SessionId};
use bace_magic::{SpellEffect, Vital};
use bace_runtime::{
    region_activation::RegionAssetManifest,
    server_magic_assets::{ServerMagicAssets, ServerMagicWork},
    staff_native_magic::{StaffNativeMagicAssets, StaffNativeMagicWork},
};
use bace_storage_codec::{PackKey, PackLookup};
use bace_types::{AccountId, EntityId};
use std::{path::PathBuf, sync::Arc};

#[test]
#[ignore = "requires the pinned full BACE_WORLD_MANIFEST and approved BACE_DAT_DIRECTORY"]
fn complete_transfer_tables_prepare_for_server_and_player_casting() {
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let mut pack = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    // Zero is a valid initial generation, including for the server cast worker.
    pack.generation = 0;
    let generation = Arc::new(
        pack.open(path.parent().unwrap(), Default::default())
            .unwrap(),
    );
    let dat = PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let manifest = RegionAssetManifest {
        portal: dat.join("client_portal.dat"),
        cell: dat.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    };
    let record = |namespace, id| {
        let PackLookup::Record(record) = generation.lookup(PackKey { namespace, id }).unwrap()
        else {
            panic!("missing {namespace}/{id}")
        };
        record
    };
    let source = Arc::new(bace_content_tools::decode(record(1, 1).bytes()).unwrap());
    let mut server = ServerMagicAssets::open(&manifest).unwrap();
    let mut player = StaffNativeMagicAssets::open(&manifest, generation.clone()).unwrap();
    let mut portal = bace_dat::DatArchive::open(&manifest.portal).unwrap();
    let table =
        bace_dat::SpellTable::decode(&portal.read(bace_dat::SpellTable::RECORD_ID).unwrap())
            .unwrap();
    let mut counts = [0; 3];
    for (&id, base) in table.spells.iter().filter(|(_, s)| s.meta_type == 4) {
        let WorldRecordV1::Spell(row) =
            bace_content_tools::decode_world_record(record(38, u64::from(id)).bytes()).unwrap()
        else {
            panic!("spell row")
        };
        let work = ServerMagicWork {
            token: 1,
            actor: EntityId(2),
            source_revision: 0,
            source: source.clone(),
            generation: generation.clone(),
            spell: id,
            instant: true,
            motion: None,
        };
        let definition = server.prepare(&work).unwrap().spell.definition;
        let SpellEffect::Transfer {
            source: vital,
            destination,
            source_is_caster,
            destination_is_caster,
            proportion,
            loss,
            cap,
        } = definition.spell.spell.effect
        else {
            panic!("wrong effect for {id}")
        };
        counts[0] += 1;
        if loss < 0. {
            counts[1] += 1;
        }
        if !source_is_caster && destination_is_caster {
            counts[2] += 1;
            assert_eq!(vital, destination);
            if id == 1237 {
                assert_eq!(
                    (vital, proportion, loss, cap),
                    (Vital::Health, 0.25, -1., 60)
                );
            }
            let animated = server
                .prepare(&ServerMagicWork {
                    instant: false,
                    motion: Some(bace_motion::SourceMotionState {
                        style: 0x80000049,
                        substate: 0x41000003,
                        speed: 1.,
                    }),
                    ..work
                })
                .unwrap();
            assert_eq!(animated.spell.definition.spell.gestures.len(), 1);
            assert_eq!(
                animated.spell.definition.spell.spell,
                definition.spell.spell
            );
            if !base.formula.is_empty() {
                let program = player
                    .prepare(&StaffNativeMagicWork {
                        token: 1,
                        binding: CharacterBinding {
                            actor: EntityId(1),
                            account: AccountId(1),
                            session: SessionId(1),
                        },
                        expected_character_revision: 1,
                        source: source.clone(),
                        account_cp1252: b"drain-fixture".to_vec(),
                        top_level_templates: vec![],
                        row: Arc::from(row),
                    })
                    .unwrap();
                assert_eq!(program.definition.spell.spell, definition.spell.spell);
                assert!(!program.definition.spell.gestures.is_empty());
            }
        }
    }
    assert_eq!(counts, [149, 103, 28]);
}
