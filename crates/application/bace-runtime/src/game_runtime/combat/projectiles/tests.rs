use super::*;
use crate::visibility_service::tests::{description, projectiles::launch};
use bace_db_sqlite::PROJECTILE_QUARANTINE;
use bace_gameplay_api::weapon_combat::PhysicalLaunchProposal;
use bace_types::ObjectGuid;

#[tokio::test]
async fn projectile_reuse_holds_effects_and_old_ingress_before_refill() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    let claims = runtime.claim_projectiles(1).await.unwrap();
    let id = runtime
        .visibility
        .service
        .issue_projectiles(claims)
        .unwrap()[0];
    let epoch = runtime.bootstrap.world_owner.epoch();
    let guid = ObjectGuid(1 << 63 | epoch << 32 | 42);
    let mut event_id = [0; 16];
    event_id[..8].copy_from_slice(&epoch.to_le_bytes());
    let mut snapshot = (*launch()).clone();
    snapshot.view.entity = id;
    let peer = SessionKey {
        id: 1,
        generation: 1,
    };
    let binding = snapshot.observers[0].binding;
    let view = snapshot.view.clone();
    let event = P::ProjectileCreated {
        guid,
        tick: 1,
        launch: Arc::new(snapshot),
        appearance: None,
        proposal: PhysicalLaunchProposal {
            operation: 1,
            flight: None,
            event_id,
            actor: 1,
            credited_owner: 1,
            target: 2,
            projectile: id.0,
            ammunition: 3,
            ammunition_revision: 1,
            expected_count: 1,
            consumed: 1,
            profile_revision: 1,
            content_hash: [1; 32],
        },
    };
    runtime.combat.projectiles.blueprints.insert(
        id,
        PreparedVisibilityObject {
            incarnation: epoch,
            revision: 1,
            description: description(id.0),
            children: vec![],
        },
    );
    assert!(runtime.project_physical_projectile(&event).unwrap());
    let remove = P::ProjectileRemoved {
        actor: id,
        guid,
        tick: 3,
    };
    assert!(!runtime.project_physical_projectile(&remove).unwrap());
    runtime.poll_observer_outputs().unwrap();
    let service = &mut runtime.visibility.service;
    service.bind(peer, binding).unwrap();
    service
        .test_stage_accepted_nonplayer(peer, 2, view)
        .unwrap();
    let (receipt, _) = service.test_submit_reliable(peer).unwrap();
    assert!(service.reliable_admission(peer, receipt, true).unwrap());
    assert!(runtime.project_physical_projectile(&remove).unwrap());
    assert_eq!(runtime.status().quarantined_projectile_ids, 1);
    runtime.visibility.service.unbind(peer);
    // A queued client request naming only the old 32-bit object still exists.
    let bytes = bace_wire::GameActionEnvelope {
        sequence: 1,
        action: bace_wire::opcode::GameActionType::IdentifyObject,
        payload: &id.0.to_le_bytes(),
    }
    .encode(1024)
    .unwrap();
    runtime.input_bytes = bytes.len();
    runtime.input.push_back(NetworkEvent::Message {
        key: peer,
        message: bace_transport::ReceivedMessage {
            sequence: 1,
            id: 1,
            queue: 3,
            bytes,
        },
    });
    runtime.last_elapsed = PROJECTILE_QUARANTINE;
    let fresh = runtime.claim_projectiles(1).await.unwrap();
    assert_ne!(fresh[0].alias(), id);
    runtime.poll_ingress().unwrap();
    assert_eq!(runtime.input_bytes, 0);
    assert!(runtime.input.is_empty());
    let claims = runtime.claim_projectiles(32).await.unwrap();
    assert_eq!(claims[0].instance(), 1);
    assert_eq!(
        runtime
            .visibility
            .service
            .issue_projectiles(claims)
            .unwrap(),
        [id]
    );
    assert_eq!(runtime.status().quarantined_projectile_ids, 0);
    assert_eq!(runtime.status().reissued_projectile_ids, 1);
    assert!(runtime.project_physical_projectile(&event).is_err());
    assert!(runtime.project_physical_projectile(&remove).is_err());
}
