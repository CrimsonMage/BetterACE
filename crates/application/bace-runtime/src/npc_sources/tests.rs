use super::requires_source;

fn bare(kind: u32) -> bace_content::WeenieV1 {
    bace_content::WeenieV1 {
        schema_version: 1,
        weenie_id: 50,
        class_name: "source_registration_probe".into(),
        weenie_type: kind,
        last_modified: None,
        properties: Default::default(),
    }
}

#[test]
fn unscripted_shop_still_requires_canonical_npc_source() {
    // Pinned ACE WorldObjectFactory.CreateWorldObject switches directly on
    // WeenieType.Vendor. No emote or Bool79 is required to construct a Shop.
    assert!(requires_source(&bare(12)));
    assert!(!requires_source(&bare(1)));

    let mut marked = bare(1);
    marked.properties.bools.push(bace_content::Property {
        id: 79,
        value: true,
    });
    assert!(requires_source(&marked));
}

#[test]
fn activation_only_controllers_bind_their_properties_without_requiring_an_emote() {
    for (kind, flags, expected) in [
        (26, 0x10, true),
        (26, 0x10010, true),
        (24, 0x10010, true),
        (1, 0x12, true),
        (26, 0x1000, false),
        (20, 0x10010, false),
        (19, 0x10, false),
    ] {
        let mut source = bare(kind);
        source.properties.ints.push(bace_content::Property {
            id: 83,
            value: flags,
        });
        assert_eq!(requires_source(&source), expected);
    }
}

#[test]
#[ignore = "requires the accepted BACE_WORLD_MANIFEST"]
fn compound_controllers_bind_the_authored_response_and_talk() {
    use bace_entity::{PropertyFamily as F, PropertyValue as V};
    use std::sync::Arc;
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = Arc::new(
        bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap(),
    );
    for (id, flags, talk, profiles) in [
        (
            34572,
            65554,
            Some("The fragile statue, crafted of pure shadow, begins to fade as you touch it."),
            4,
        ),
        (
            34775,
            18,
            Some("The door is locked and cannot be picked."),
            0,
        ),
        (
            11556,
            65552,
            Some("The cultists' altar has been defiled!"),
            12,
        ),
        (70090, 65552, None, 1),
    ] {
        let registration = super::prepare_registration(
            bace_types::EntityId(7),
            1,
            1,
            [1; 32],
            generation.clone(),
            id,
        )
        .unwrap();
        let w = &registration.source.authored;
        assert!(requires_source(w));
        assert_eq!(w.properties.generators.len(), profiles);
        let properties = &registration.source.properties;
        assert_eq!(properties.get(F::Int, 83), Some(&V::Int(flags)));
        assert_eq!(
            properties.get(F::String, 17),
            talk.map(|s| V::String(s.into())).as_ref()
        );
    }
}
