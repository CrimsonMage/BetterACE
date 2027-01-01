use super::*;
use bace_auth::{
    AccountName, AccountRepository, CreateAccountOutcome, NewAccount, PasswordService,
};
use bace_content::WeenieV1;
use bace_gameplay_api::{ActionContext, SessionId};
use bace_persistence::{CharacterLease, OwnershipState};
use bace_simulation::{PetError, PetOutcome};
use bace_storage_codec::{EntitySaveV1, PlayerSaveV1, PlayerSaveV2, PlayerSaveV6};
use bace_types::{AccountId, EntityId};

fn pending(phase: use_action::Phase) -> use_action::PendingPetUse {
    use_action::PendingPetUse {
        key: SessionKey {
            id: 1,
            generation: 1,
        },
        context: ActionContext {
            actor: EntityId(1),
            account: AccountId(1),
            session: SessionId(1),
            sequence: 1,
        },
        device: EntityId(10),
        device_name: "fixture essence".into(),
        phase,
        prepared: None,
        pet: Some(EntityId(0x8000_0001)),
        identity: PetOperationId::new([1; 16]).unwrap(),
        item_output: false,
    }
}

#[test]
fn unrelated_pet_outcome_is_returned_and_rejected_use_stays_owned() {
    let mut runtime = PetRuntime::new();
    runtime.use_pending = Some(pending(use_action::Phase::Submitted(7)));
    let unrelated = PetOutcome {
        correlation: 8,
        result: Err(PetError::Geometry),
    };
    assert_eq!(
        runtime
            .accept_use_outcome(unrelated)
            .unwrap_err()
            .correlation,
        8
    );
    assert!(matches!(
        runtime.use_pending.as_ref().unwrap().phase,
        use_action::Phase::Submitted(7)
    ));
    runtime
        .accept_use_outcome(PetOutcome {
            correlation: 7,
            result: Err(PetError::Geometry),
        })
        .unwrap();
    assert!(runtime.has_pending());
    assert!(matches!(
        runtime.use_pending.as_ref().unwrap().phase,
        use_action::Phase::Rejected(PetError::Geometry)
    ));
}
#[test]
fn passive_stow_outcome_retains_exact_release_operation() {
    let mut runtime = PetRuntime::new();
    runtime.use_pending = Some(pending(use_action::Phase::Submitted(7)));
    runtime
        .accept_use_outcome(PetOutcome {
            correlation: 7,
            result: Ok(bace_simulation::PetDecision::Stowing {
                operation: Some(55),
            }),
        })
        .unwrap();
    let pending = runtime.use_pending.as_ref().unwrap();
    assert!(matches!(pending.phase, use_action::Phase::WaitingStow(55)));
    assert!(pending.pet.is_none());
    assert!(pending.prepared.is_none());
}

#[tokio::test]
async fn disconnected_passive_stow_drains_committed_completion_and_despawn() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    runtime.pets.use_pending = Some(pending(use_action::Phase::WaitingStow(55)));
    runtime.pets.publications.push_back(PetEvent::Despawned {
        pet: EntityId(0x8000_0001),
        owner: EntityId(1),
    });
    runtime.pets.completions.push_back(PetCompletion {
        ticket: bace_simulation::InventoryTicket {
            operation: 55,
            actor: EntityId(1),
            proposal: bace_inventory::InventoryProposal {
                changes: vec![],
                participants: vec![],
                actor_burden: 0,
                requires_pickup_motion: false,
            },
        },
        summon: false,
        committed: true,
        snapshots: vec![],
    });
    runtime.project_pet_output().unwrap();
    assert!(runtime.pets.publications.is_empty());
    assert!(runtime.pets.completions.is_empty());
    assert!(runtime.pets.use_pending.is_none());
    assert!(runtime.network_output.is_empty());
}

#[tokio::test]
async fn disconnected_rejected_summon_releases_only_matching_use_owner() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    runtime.pets.use_pending = Some(pending(use_action::Phase::Saving));
    let mut device = bace_inventory::InventoryItem {
        structure: Some(3),
        id: EntityId(11),
        revision: 2,
        template: 70,
        stack_key: 1,
        place: bace_inventory::ItemPlace::Contained {
            container: EntityId(1),
            slot: 0,
            equipped: 0,
        },
        stack: 1,
        maximum_stack: 1,
        unit_burden: 1,
        unit_value: 1,
        pack_slot: false,
        is_container: false,
        attuned: false,
        trade_reserved: false,
        active_pet: true,
        unique: false,
        quest_allowed: true,
        valid_wield: 0,
        incompatible_wield: 0,
        wield_requirements_met: true,
    };
    runtime.pets.completions.push_back(PetCompletion {
        ticket: bace_simulation::InventoryTicket {
            operation: 55,
            actor: EntityId(1),
            proposal: bace_inventory::InventoryProposal {
                changes: vec![bace_inventory::ItemChange {
                    before: None,
                    after: device.clone(),
                }],
                participants: vec![],
                actor_burden: 0,
                requires_pickup_motion: false,
            },
        },
        summon: true,
        committed: false,
        snapshots: vec![],
    });
    assert!(runtime.project_pet_output().is_err());
    assert!(runtime.pets.has_pending());
    assert!(runtime.network_output.is_empty());
    device.id = EntityId(10);
    runtime
        .pets
        .completions
        .front_mut()
        .unwrap()
        .ticket
        .proposal
        .changes[0]
        .after = device;
    runtime.project_pet_output().unwrap();
    assert!(!runtime.pets.has_pending());
    assert!(runtime.network_output.is_empty());
}

#[test]
fn unsupported_spawn_publication_remains_queued() {
    let mut runtime = PetRuntime::new();
    runtime.publications.push_back(PetEvent::Spawned {
        pet: EntityId(0x8000_0001),
        owner: EntityId(1),
        device: EntityId(10),
    });
    assert!(runtime.has_pending());
    assert_eq!(runtime.publications.len(), 1);
}

#[test]
fn use_capture_cannot_be_claimed_by_pet_receipt_owner() {
    let mut runtime = PetRuntime::new();
    runtime.use_pending = Some(pending(use_action::Phase::Capturing(17)));
    let outcome = bace_simulation::PlayerSnapshotOutcome {
        correlation: 17,
        result: Err(bace_simulation::CharacterRegistrationError::MissingActor),
    };
    assert!(!runtime.service.owns_capture(&outcome));
    assert!(runtime.owns_capture(&outcome));
    runtime.accept_capture(outcome).unwrap();
    assert!(matches!(
        runtime.use_pending.as_ref().unwrap().phase,
        use_action::Phase::CaptureReady
    ));
}

#[tokio::test]
async fn disconnected_rejection_releases_use_owner_without_private_output() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    runtime.pets.use_pending = Some(pending(use_action::Phase::Rejected(PetError::Geometry)));
    runtime.project_pet_output().unwrap();
    assert!(runtime.pets.use_pending.is_none());
    assert!(runtime.network_output.is_empty());
}

#[tokio::test]
async fn disconnected_snapshot_capture_remains_owned_until_result_arrives() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    runtime.pets.use_pending = Some(pending(use_action::Phase::Capturing(17)));
    runtime.poll_pet_use().unwrap();
    assert!(matches!(
        runtime.pets.use_pending.as_ref().unwrap().phase,
        use_action::Phase::Capturing(17)
    ));
}

#[tokio::test]
async fn no_charges_uses_source_chat_then_use_done() {
    let (_cluster, _directory, mut runtime) =
        Box::pin(crate::game_runtime::tests::fixture::fixture()).await;
    let CreateAccountOutcome::Created(account) = runtime
        .bootstrap
        .store
        .create(NewAccount {
            name: AccountName::parse("pet-rejection-output").unwrap(),
            password_hash: PasswordService::new(1)
                .unwrap()
                .hash(b"synthetic-password")
                .unwrap(),
        })
        .await
        .unwrap()
    else {
        panic!("new account")
    };
    let key = SessionKey {
        id: 1,
        generation: 7,
    };
    runtime.players.authenticated(key, &account).unwrap();
    let actor = EntityId(0x5000_0001);
    let binding = bace_gameplay_api::CharacterBinding {
        actor,
        account: account.id,
        session: SessionId(7),
    };
    let player = PlayerSaveV6::migrate_v2(
        PlayerSaveV2::migrate_v1(PlayerSaveV1 {
            entity: EntitySaveV1 {
                object_id: actor.0,
                template_revision: 1,
                mutation_revision: 4,
                state: WeenieV1 {
                    schema_version: 1,
                    weenie_id: 1,
                    class_name: "test_player".into(),
                    weenie_type: 1,
                    last_modified: None,
                    properties: Default::default(),
                },
            },
            account_id: account.id.0,
            name: "Test Player".into(),
            metadata: Default::default(),
            quests: vec![],
        })
        .unwrap(),
    )
    .unwrap();
    runtime
        .players
        .test_admit_replication(
            key,
            Arc::new(crate::game_login::LoadedPlayer {
                is_plussed: false,
                key,
                binding,
                identity: crate::game_login::fixture_identity(actor),
                lease: CharacterLease {
                    character_id: actor.0,
                    epoch: 1,
                    state: OwnershipState::Online,
                },
                persisted_version: 1,
                player,
                cached_experience: 0,
                inventory: vec![],
            }),
        )
        .unwrap();
    runtime.sessions.insert(
        key,
        Session {
            account,
            connected: true,
            closing: false,
            terminated: false,
            disconnected: false,
            loading: None,
            failure: None,
        },
    );
    let mut use_pending = pending(use_action::Phase::Rejected(PetError::Use(
        bace_simulation::PetUseError::NoCharges,
    )));
    use_pending.key = key;
    use_pending.context.actor = actor;
    use_pending.context.account = binding.account;
    use_pending.context.session = binding.session;
    runtime.pets.use_pending = Some(use_pending);
    runtime.project_pet_output().unwrap();
    let NetworkCommand::SendOrderedBatch { messages, .. } =
        runtime.network_output.pop_front().unwrap()
    else {
        panic!("pet output batch")
    };
    assert_eq!(messages.len(), 2);
    assert_eq!(
        u32::from_le_bytes(messages[0].1[..4].try_into().unwrap()),
        0xf7e0
    );
    assert_eq!(
        u32::from_le_bytes(messages[1].1[12..16].try_into().unwrap()),
        0x1c7
    );
    assert!(runtime.pets.use_pending.is_none());
}

#[test]
#[ignore = "requires approved DATs and the complete ACE-World 0.9.295 pack"]
fn approved_passive_devices_resolve_their_actual_owner_enchantments() {
    use bace_storage_codec::{PackKey, PackLookup};
    use std::path::PathBuf;
    let path = PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = Arc::new(
        bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap(),
    );
    let dat =
        PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").expect("approved DAT directory"));
    let mut assets = crate::region_activation::RegionAssetManifest {
        portal: dat.join("client_portal.dat"),
        cell: dat.join("client_cell_1.dat"),
        portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4".into(),
        cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
        store: None,
    };
    let portal =
        bace_dat::DatArchive::open_verified(&assets.portal, &assets.portal_sha256).unwrap();
    let cell = bace_dat::DatArchive::open_verified(&assets.cell, &assets.cell_sha256).unwrap();
    let language = bace_dat::DatArchive::open_verified(
        dat.join("client_local_English.dat"),
        "e85c820280c88fac7df6c8043f5e24596e9c8774193af4123d756546f78fb2bb",
    )
    .unwrap();
    assets.store = Some(Arc::new(
        bace_dat::DatStore::new(portal, cell, language).unwrap(),
    ));
    let world =
        crate::region_activation::startup::load_startup_world_index(&generation, 1).unwrap();
    assert!(
        world
            .quests
            .iter()
            .any(|(quest, timer)| quest == "PetGolemCastSpellOnOwner"
                && timer.minimum_delta_seconds == 30
                && timer.maximum_solves == -1)
    );
    let policy = crate::generator_preparation::CreatureAdmissionPolicy {
        corpse_template: world.corpse_template,
        think_interval: 30,
        corpse_decay_ticks: 900,
    };
    for (device, template, spell) in [
        (34917, 87711, 4047),
        (34918, 34900, 4048),
        (34919, 34901, 4049),
        (34920, 34902, 4050),
        (34925, 87713, 4051),
        (87717, 34908, 4052),
        (34927, 87718, 4053),
        (34928, 87719, 4054),
        (34921, 87712, 4055),
        (87715, 87716, 4056),
        (34923, 87714, 4057),
        (87720, 34906, 4058),
        (46023, 46024, 5973),
    ] {
        let PackLookup::Record(row) = generation
            .lookup(PackKey {
                namespace: 1,
                id: device,
            })
            .unwrap()
        else {
            panic!("missing device {device}")
        };
        let w = bace_content_tools::decode(row.bytes()).unwrap();
        let prepared = preparation::prepare(
            generation.clone(),
            assets.clone(),
            policy,
            w,
            EntityId(0x80000005),
        )
        .unwrap_or_else(|e| panic!("device {device} {e}"));
        let preparation::PreparedPetProfile::Passive(profile) = prepared.profile else {
            panic!("expected passive pet")
        };
        assert_eq!(profile.template, template);
        let owner_spell = profile.owner_spell.as_ref().unwrap();
        assert_eq!(owner_spell.spell_id(), spell);
        assert_eq!(
            owner_spell.give_message(),
            (template == 46024).then_some("Mouf takes the cookie and chomps it down!")
        );
    }
}
