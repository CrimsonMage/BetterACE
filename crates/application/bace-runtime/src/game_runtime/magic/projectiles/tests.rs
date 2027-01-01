use super::*;
use crate::player_entry::EntryAppearanceAssets;
use crate::visibility_assets::PreparedProjectileVisibilityTemplate;
use bace_content::{Property, WeenieV1};
use bace_geometry::Vec3;
use bace_types::ObjectGuid;

#[tokio::test]
async fn spell_projectile_reuse_rejects_old_launch_explosion_and_removal() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    let mut source = WeenieV1 {
        schema_version: 1,
        weenie_id: 1,
        class_name: "spell_projectile".into(),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    };
    source.properties.data_ids.push(Property {
        id: 8,
        value: 0x06000001,
    });
    let assets = EntryAppearanceAssets {
        chargen: &bace_dat::CharGen {
            reserved: 0,
            starter_areas: vec![],
            heritage_marker: 0,
            heritage_groups: Default::default(),
        },
        clothing: &BTreeMap::new(),
        palettes: &BTreeMap::new(),
        setups: &BTreeMap::new(),
    };
    let template =
        PreparedProjectileVisibilityTemplate::prepare_spell(Arc::new(source), &assets).unwrap();
    Arc::make_mut(&mut runtime.assets.projectile_visibility).insert(1, Arc::new(template));
    let leases = runtime.claim_projectiles(1).await.unwrap();
    let actor = runtime
        .visibility
        .service
        .issue_projectiles(leases)
        .unwrap()[0];
    let mut launch = crate::visibility_service::tests::projectiles::launch();
    Arc::make_mut(&mut launch).view.entity = actor;
    let created = |guid| MagicEvent::ProjectileCreated {
        guid,
        actor,
        launch: Some(launch.clone()),
        effect_intensity: 1.,
        source: EntityId(1),
        spell: 10,
        template: 1,
        position: Vec3::new(12., 4., 2.),
        velocity: Vec3::new(20., 0., 3.),
    };
    let removed = |guid| MagicEvent::ProjectileRemoved {
        guid,
        actor,
        tick: 3,
    };
    let old = ObjectGuid(0x8000_0001_0000_0001);
    let new = ObjectGuid(old.0 + 1);
    assert!(runtime.project_magic_observer(&created(old)).unwrap());
    assert!(!runtime.project_magic_observer(&removed(old)).unwrap());
    runtime.poll_observer_outputs().unwrap();
    assert!(runtime.project_magic_observer(&removed(old)).unwrap());
    runtime.last_elapsed = Duration::from_secs(10_800);
    let leases = runtime.claim_projectiles(1).await.unwrap();
    assert_eq!(
        runtime
            .visibility
            .service
            .issue_projectiles(leases)
            .unwrap(),
        [actor]
    );
    assert!(runtime.project_magic_observer(&created(old)).is_err());
    assert!(runtime.project_magic_observer(&created(new)).unwrap());
    assert!(runtime.project_magic_observer(&removed(old)).is_err());
    assert!(
        runtime
            .project_magic_observer(&MagicEvent::ProjectileExploded {
                guid: old,
                actor,
                tick: 2,
                spell: 10,
            })
            .is_err()
    );
    let state = &runtime.magic.projectiles[&actor].prepared;
    assert_eq!(state.incarnation, new.0);
    assert_eq!(state.description.physics.sequences.instance, 1);
    assert_eq!(state.revision, 1);
    runtime.poll_observer_outputs().unwrap();
    assert!(runtime.project_magic_observer(&removed(new)).unwrap());
}
