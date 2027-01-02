//! Patches v0.9.295 ordered cookbook with the pinned ACE target masks.
use super::*;

#[test]
#[ignore = "requires the pinned v0.9.295 complete BACE_WORLD_MANIFEST"]
fn equipment_recipe_catalog_verifies_24_in_place_upgrades() {
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let manifest = bace_storage_codec::load_manifest(&path, Default::default()).unwrap();
    let generation = manifest
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let catalog = Catalog::load(&generation).unwrap();
    let selected = [
        3977, 4426, 6798, 6799, 8003, 8527, 8528, 8751, 8752, 8753, 8754, 8755, 8934, 9069, 9070,
        9125, 9127, 9128, 9129, 9131, 9132, 9231, 9232, 9233,
    ];
    let mut templates = std::collections::BTreeMap::new();
    let mut admitted = std::collections::BTreeSet::new();
    let (mut valid, mut missing, mut incompatible) = (0, 0, 0);
    for (&(source, target), &id) in &catalog.cookbook {
        if !selected.contains(&id) {
            continue;
        }
        for wcid in [source, target] {
            templates.entry(wcid).or_insert_with(|| {
                let bace_storage_codec::PackLookup::Record(record) = generation
                    .lookup(bace_storage_codec::PackKey {
                        namespace: 1,
                        id: wcid.into(),
                    })
                    .unwrap()
                else {
                    return None;
                };
                Some(bace_content_tools::decode(record.bytes()).unwrap())
            });
        }
        let (Some(tool), Some(item)) = (&templates[&source], &templates[&target]) else {
            missing += 1;
            continue;
        };
        // The three armor rows include 15 clothing targets each, which
        // Player_Use rejects because the tool targets armor only.
        if matches!(id, 9231..=9233)
            && item
                .properties
                .ints
                .iter()
                .any(|p| p.id == 1 && p.value == 4)
        {
            assert!(catalog.prepare(tool, item).is_err());
            incompatible += 1;
            continue;
        }
        let native = catalog
            .prepare(tool, item)
            .unwrap_or_else(|err| panic!("recipe {id}, tool {source}, target {target}: {err}"));
        let recipe = &native.recipe;
        assert_eq!(native.source.id, id);
        assert!(!recipe.is_tinkering() && !recipe.has_difficulty());
        assert!(recipe.trade.as_ref().unwrap().selected(true).is_empty());
        assert_eq!(
            recipe.success.consume_source,
            u32::from(!matches!(id, 9069 | 9070))
        );
        assert!(!recipe.success.mutations.is_empty());
        admitted.insert(id);
        valid += 1;
    }
    assert_eq!(admitted.len(), selected.len());
    assert_eq!((valid, missing, incompatible), (10506, 123, 45));
}
