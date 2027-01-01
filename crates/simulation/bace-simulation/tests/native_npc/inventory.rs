use super::*;
use bace_inventory::{InventoryItem, ItemPlace};
fn item() -> InventoryItem {
    InventoryItem {
        structure: None,
        id: EntityId(10),
        revision: 1,
        template: 100,
        stack_key: 1,
        place: ItemPlace::Contained {
            container: EntityId(1),
            slot: 0,
            equipped: 0,
        },
        stack: 10,
        maximum_stack: 100,
        unit_burden: 1,
        unit_value: 1,
        pack_slot: false,
        is_container: false,
        attuned: false,
        trade_reserved: false,
        active_pet: false,
        unique: false,
        quest_allowed: true,
        valid_wield: 1,
        incompatible_wield: 0,
        wield_requirements_met: true,
    }
}
fn take_kernel() -> Kernel {
    install_take(xp_kernel())
}
fn install_take(mut k: Kernel) -> Kernel {
    k.register_inventory_item(item()).unwrap();
    install(
        &mut k,
        vec![set(
            7,
            None,
            vec![EmoteAction {
                r#type: 74,
                weenie_class_id: Some(100),
                stack_size: Some(3),
                ..Default::default()
            }],
        )],
    );
    assert!(k.step().unwrap().is_empty());
    k
}
fn receipt(ticket: &bace_simulation::NpcInventoryTicket) -> bace_simulation::InventoryReceipt {
    bace_simulation::InventoryReceipt {
        operation: ticket.inventory.operation,
        revisions: ticket
            .inventory
            .proposal
            .changes
            .iter()
            .map(|c| (c.after.id, c.after.revision))
            .collect(),
    }
}
#[test]
fn take_items_is_reserved_until_exact_joint_receipt_and_recovery_does_not_repeat() {
    let mut k = take_kernel();
    let npc = k.take_npc_proposal().unwrap();
    let ticket = k.prepare_npc_inventory(&npc, None).unwrap();
    let accepted = receipt(&ticket);
    assert!(
        k.take_inventory_proposal().is_none(),
        "joint NPC stage owns this proposal"
    );
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10);
    assert!(k.confirm_inventory_committed(&accepted).is_err());
    assert!(k.reject_inventory(ticket.inventory.operation).is_err());
    assert!(
        k.complete_npc_service(
            &npc,
            bace_gameplay_api::NpcCompletion::Applied { post_delay: 0.0 }
        )
        .is_err()
    );
    let mut wrong = accepted.clone();
    wrong.revisions[0].1 += 1;
    assert!(k.confirm_npc_inventory_committed(&ticket, &wrong).is_err());
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10);
    let now = k.checkpoint_npc_source(EntityId(2)).unwrap().logical_now;
    let checkpoint = k
        .preview_npc_committed_checkpoint(
            &npc,
            bace_gameplay_api::NpcCompletion::Applied { post_delay: 0.0 },
            now,
        )
        .unwrap();
    k.confirm_npc_inventory_committed(&ticket, &accepted)
        .unwrap();
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 7);
    assert!(
        k.confirm_npc_inventory_committed(&ticket, &accepted)
            .is_err()
    );
    k.restore_npc_source(checkpoint).unwrap();
    assert!(k.step().unwrap().is_empty());
    assert!(
        !k.checkpoint_npc_source(EntityId(2))
            .unwrap()
            .pending
            .is_empty()
    );
    k.acknowledge_npc_recovery_ready(EntityId(2)).unwrap();
    assert!(k.step().unwrap().is_empty());
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 7);
    assert!(
        k.checkpoint_npc_source(EntityId(2))
            .unwrap()
            .pending
            .is_empty()
    );
}
#[test]
fn rejected_take_releases_only_inventory_and_retains_authored_row() {
    let mut k = take_kernel();
    let npc = k.take_npc_proposal().unwrap();
    let ticket = k.prepare_npc_inventory(&npc, None).unwrap();
    k.reject_npc_inventory(&ticket).unwrap();
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10);
    assert_eq!(k.npc_pending_service(npc.ticket), Some(&npc));
    let retry = k.prepare_npc_inventory(&npc, None).unwrap();
    assert_ne!(ticket.inventory.operation, retry.inventory.operation);
    k.confirm_npc_inventory_committed(&retry, &receipt(&retry))
        .unwrap();
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 7);
}
#[test]
fn give_requires_source_detachment_and_exact_prepared_template() {
    let mut k = xp_kernel();
    install(
        &mut k,
        vec![set(
            7,
            None,
            vec![EmoteAction {
                r#type: 3,
                weenie_class_id: Some(100),
                stack_size: Some(10),
                ..Default::default()
            }],
        )],
    );
    k.step().unwrap();
    let npc = k.take_npc_proposal().unwrap();
    let mut prepared = item();
    prepared.id = EntityId(0x80000010);
    assert!(matches!(
        k.prepare_npc_inventory(&npc, Some(prepared.clone())),
        Err(NpcFailure::DurabilityPending)
    ));
    k.detach_npc_service(&npc, 0.0).unwrap();
    let mut wrong = prepared.clone();
    wrong.template = 101;
    assert!(k.prepare_npc_inventory(&npc, Some(wrong)).is_err());
    assert!(k.inventory_item(prepared.id).is_none());
    let ticket = k.prepare_npc_inventory(&npc, Some(prepared)).unwrap();
    k.confirm_npc_inventory_committed(&ticket, &receipt(&ticket))
        .unwrap();
    assert_eq!(k.inventory_item(EntityId(0x80000010)).unwrap().stack, 10);
}

fn handin_kernel() -> Kernel {
    let mut k = xp_kernel();
    k.register_inventory_item(item()).unwrap();
    let mut give = set(
        6,
        None,
        vec![EmoteAction {
            r#type: 47,
            amount: Some(2),
            ..Default::default()
        }],
    );
    give.weenie_class_id = Some(100);
    k.register_native_npc(
        EntityId(2),
        Arc::new(NativeProgram::prepare(vec![give], NativeLimits::default()).unwrap()),
        3.0,
    )
    .unwrap();
    k
}
fn handin_request() -> bace_simulation::NpcHandInRequest {
    bace_simulation::NpcHandInRequest {
        context: bace_gameplay_api::ActionContext {
            actor: EntityId(1),
            account: AccountId(1),
            session: SessionId(1),
            sequence: 1,
        },
        source: EntityId(2),
        item: EntityId(10),
        item_attunement: Some((1, 0)),
        contents: Default::default(),
        count: 3,
        event: [55; 16],
        operation: 77,
    }
}
#[test]
fn handin_consumption_commits_before_give_row_and_recovery_never_reconsumes() {
    let mut k = handin_kernel();
    let ticket = k.prepare_npc_handin(handin_request()).unwrap();
    let accepted = bace_simulation::InventoryReceipt {
        operation: ticket.inventory.operation,
        revisions: ticket
            .inventory
            .proposal
            .changes
            .iter()
            .map(|c| (c.after.id, c.after.revision))
            .collect(),
    };
    assert!(k.validate_npc_handin_snapshot(
        ticket.inventory.operation,
        EntityId(1),
        k.character(EntityId(1)).unwrap().revision()
    ));
    assert!(!k.validate_npc_handin_snapshot(
        ticket.inventory.operation + 1,
        EntityId(1),
        k.character(EntityId(1)).unwrap().revision()
    ));
    assert!(!k.validate_npc_handin_snapshot(ticket.inventory.operation, EntityId(2), 0));
    assert!(!k.validate_npc_handin_snapshot(ticket.inventory.operation, EntityId(1), 999));
    for _ in 0..5 {
        k.step().unwrap();
        assert!(k.take_npc_proposal().is_none());
    }
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10);
    assert!(k.confirm_inventory_committed(&accepted).is_err());
    assert!(k.reject_inventory(ticket.inventory.operation).is_err());
    assert!(matches!(
        k.take_player_state(binding()),
        Err(CharacterRegistrationError::DurabilityPending)
    ));
    let mut wrong = accepted.clone();
    wrong.revisions[0].1 += 1;
    assert!(k.confirm_npc_handin_committed(&ticket, &wrong).is_err());
    k.confirm_npc_handin_committed(&ticket, &accepted).unwrap();
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 9);
    assert!(k.confirm_npc_handin_committed(&ticket, &accepted).is_err());
    assert!(k.take_npc_proposal().is_none());
    k.step().unwrap();
    let reward = k.take_npc_proposal().unwrap();
    assert!(matches!(
        reward.effect,
        NpcEffect::Service(bace_gameplay_api::NpcOperation::Reward {
            kind: bace_gameplay_api::NpcRewardKind::TrainingCredits,
            amount: 2,
            ..
        })
    ));
    assert_eq!(
        k.character(EntityId(1)).unwrap().available_skill_credits(),
        Some(5),
        "later reward is an independent durable stage"
    );
    // Restart loads the accepted consumed stack, then the same initial workflow.
    let mut recovered = handin_kernel();
    let take = recovered
        .propose_item_take(EntityId(1), EntityId(10), 1)
        .unwrap();
    let inventory = recovered.take_inventory_proposal().unwrap();
    recovered
        .confirm_inventory_committed(&bace_simulation::InventoryReceipt {
            operation: take,
            revisions: inventory
                .proposal
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect(),
        })
        .unwrap();
    recovered.restore_npc_source(ticket.checkpoint).unwrap();
    recovered.step().unwrap();
    assert!(recovered.take_npc_proposal().is_none());
    recovered
        .acknowledge_npc_recovery_ready(EntityId(2))
        .unwrap();
    recovered.step().unwrap();
    assert!(recovered.take_npc_proposal().is_some());
    assert_eq!(recovered.inventory_item(EntityId(10)).unwrap().stack, 9);
}
#[test]
fn failed_handin_and_wrong_identity_preserve_item_and_do_not_enqueue_give() {
    let mut k = handin_kernel();
    let mut wrong = handin_request();
    wrong.context.account = AccountId(7);
    assert!(k.prepare_npc_handin(wrong).is_err());
    let ticket = k.prepare_npc_handin(handin_request()).unwrap();
    k.reject_npc_handin(&ticket).unwrap();
    k.step().unwrap();
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10);
    assert!(k.take_npc_proposal().is_none());
    let mut retry = handin_request();
    retry.context.sequence = 2;
    assert!(k.prepare_npc_handin(retry).is_ok());
}

#[test]
fn source_refuse_precedes_give_and_commits_inspection_without_consuming() {
    let mut k = xp_kernel();
    k.register_inventory_item(item()).unwrap();
    let mut give = set(
        6,
        None,
        vec![EmoteAction {
            r#type: 47,
            amount: Some(2),
            ..Default::default()
        }],
    );
    give.weenie_class_id = Some(100);
    let mut refuse = set(
        1,
        None,
        vec![EmoteAction {
            r#type: 8,
            message: Some("No thanks".into()),
            ..Default::default()
        }],
    );
    refuse.weenie_class_id = Some(100);
    k.register_native_npc(
        EntityId(2),
        Arc::new(NativeProgram::prepare(vec![give, refuse], NativeLimits::default()).unwrap()),
        3.,
    )
    .unwrap();
    let ticket = k.prepare_npc_handin(handin_request()).unwrap();
    assert_eq!(ticket.category, 1);
    assert_eq!(ticket.accepted_count, 0);
    assert!(ticket.inventory.proposal.changes.is_empty());
    for _ in 0..5 {
        k.step().unwrap();
    }
    assert!(k.take_npc_notification().is_none());
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10);
    let receipt = bace_simulation::InventoryReceipt {
        operation: ticket.inventory.operation,
        revisions: vec![],
    };
    assert!(k.confirm_inventory_committed(&receipt).is_err());
    k.confirm_npc_handin_committed(&ticket, &receipt).unwrap();
    k.step().unwrap();
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10);
    assert!(k.take_npc_proposal().is_none());
    let message = k.take_npc_notification().unwrap();
    assert!(
        matches!(message.operation,bace_gameplay_api::NpcOperation::Text{text,..}if text=="No thanks")
    );
}

#[test]
fn create_treasure_cannot_be_fulfilled_by_an_arbitrary_give_item() {
    let mut k = xp_kernel();
    install(
        &mut k,
        vec![set(
            7,
            None,
            vec![EmoteAction {
                r#type: 56,
                wealth_rating: Some(1),
                treasure_type: Some(1),
                treasure_class: Some(3),
                ..Default::default()
            }],
        )],
    );
    assert!(k.step().unwrap().is_empty());
    let npc = k.take_npc_proposal().unwrap();
    let mut fake = item();
    fake.id = EntityId(0x80000001);
    fake.template = 622;
    fake.stack = 1;
    assert!(matches!(
        k.prepare_npc_inventory(&npc, Some(fake)),
        Err(bace_gameplay_api::NpcFailure::InvalidInput)
    ));
    assert!(k.inventory_item(EntityId(0x80000001)).is_none());
    assert!(k.take_inventory_proposal().is_none());
}

#[test]
fn npc_take_items_ignores_unrelated_loaded_containers() {
    let mut k = kernel(2048);
    // The per-operation graph admits 1024 containers. Register a full
    // unrelated graph and one more root for the customer.
    for id in std::iter::once(1).chain(1000..2024) {
        k.register_inventory_container(bace_inventory::InventoryContainer {
            id: EntityId(id),
            revision: 0,
            root_owner: Some(EntityId(id)),
            slots: 8,
            pack_slots: 2,
            burden_limit: 1000,
            accessible: true,
            open: false,
            generation: 0,
        })
        .unwrap();
    }
    let mut other = item();
    other.id = EntityId(11);
    other.place = ItemPlace::Contained {
        container: EntityId(1000),
        slot: 0,
        equipped: 0,
    };
    k.register_inventory_item(other).unwrap();
    let mut k = install_take(k);
    let npc = k.take_npc_proposal().unwrap();
    let ticket = k.prepare_npc_inventory(&npc, None).unwrap();
    k.confirm_npc_inventory_committed(&ticket, &receipt(&ticket))
        .unwrap();
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 7);
    assert_eq!(k.inventory_item(EntityId(11)).unwrap().stack, 10);
}

#[test]
fn barber_notification_is_private_and_waits_for_one_paid_note() {
    let mut k = xp_kernel();
    k.register_character_ui(
        binding(),
        bace_simulation::OwnedUiState {
            state: Default::default(),
            known_spells: vec![],
            component_templates: vec![],
            entered: true,
        },
    )
    .unwrap();
    let mut note = item();
    note.template = 20630;
    k.register_inventory_item(note).unwrap();
    // The accepted MMDyesno branch pays before action 101. Omit the
    // cosmetic turn and tell here so the receipt boundary is explicit.
    install(
        &mut k,
        vec![set(
            7,
            None,
            vec![
                EmoteAction {
                    r#type: 74,
                    weenie_class_id: Some(20630),
                    stack_size: Some(1),
                    ..Default::default()
                },
                EmoteAction {
                    r#type: 101,
                    ..Default::default()
                },
            ],
        )],
    );
    k.step().unwrap();
    let npc = k.take_npc_proposal().unwrap();
    let ticket = k.prepare_npc_inventory(&npc, None).unwrap();
    k.step().unwrap();
    assert!(k.take_npc_notification().is_none());
    k.confirm_npc_inventory_committed(&ticket, &receipt(&ticket))
        .unwrap();
    k.step().unwrap();
    assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 9);
    let notice = k.take_npc_notification().unwrap();
    assert_eq!(notice.operation, bace_gameplay_api::NpcOperation::Barber);
    assert_eq!(notice.audience.as_deref(), Some([binding()].as_slice()));
    assert!(k.take_npc_notification().is_none());
}

// ACE 47edade3 Player_Inventory.cs:3417-3448 and WorldObject.cs:1064-1066.
// Bool79 overrides Refuse unless Int114 >= 2. The authored Give branch still
// checks Bool8 and consumes one even when the requested count is three.
fn auto_handin(
    level: i32,
    allow_give: bool,
    categories: &[i32],
) -> (Kernel, bace_simulation::NpcHandInRequest) {
    handin_fixture(level, allow_give, categories, false)
}

fn handin_fixture(
    level: i32,
    allow_give: bool,
    categories: &[i32],
    pack: bool,
) -> (Kernel, bace_simulation::NpcHandInRequest) {
    let k = kernel_with_handin_flags(2048, true, 0., 2., [10; 3], (allow_give, true, None));
    install_handin_fixture(k, level, categories, pack)
}

fn install_handin_fixture(
    mut k: Kernel,
    level: i32,
    categories: &[i32],
    pack: bool,
) -> (Kernel, bace_simulation::NpcHandInRequest) {
    k.register_inventory_container(bace_inventory::InventoryContainer {
        id: EntityId(1),
        revision: 0,
        root_owner: Some(EntityId(1)),
        slots: 8,
        pack_slots: 2,
        burden_limit: 1000,
        accessible: true,
        open: false,
        generation: 0,
    })
    .unwrap();
    let mut stack = item();
    stack.attuned = level > 0;
    if pack {
        for (id, parent) in [(10, 1), (11, 10)] {
            k.register_inventory_item(InventoryItem {
                id: EntityId(id),
                is_container: true,
                pack_slot: true,
                stack: 1,
                maximum_stack: 1,
                place: ItemPlace::Contained {
                    container: EntityId(parent),
                    slot: 0,
                    equipped: 0,
                },
                ..item()
            })
            .unwrap();
            k.register_inventory_container(bace_inventory::InventoryContainer {
                id: EntityId(id),
                revision: 1,
                root_owner: Some(EntityId(1)),
                slots: 8,
                pack_slots: 2,
                burden_limit: 1000,
                accessible: true,
                open: false,
                generation: 0,
            })
            .unwrap();
        }
        stack.id = EntityId(12);
        stack.place = ItemPlace::Contained {
            container: EntityId(11),
            slot: 0,
            equipped: 0,
        };
    }
    k.register_inventory_item(stack).unwrap();
    let program = categories
        .iter()
        .map(|&category| {
            let mut row = set(
                category,
                None,
                vec![EmoteAction {
                    r#type: 8,
                    message: Some("script".into()),
                    ..Default::default()
                }],
            );
            row.weenie_class_id = Some(100);
            row
        })
        .collect();
    k.register_native_npc(
        EntityId(2),
        Arc::new(NativeProgram::prepare(program, NativeLimits::default()).unwrap()),
        3.,
    )
    .unwrap();
    let mut request = handin_request();
    if pack {
        request.count = 1;
        request.contents = Arc::from([(EntityId(11), 1, 0), (EntityId(12), 1, level)]);
    } else {
        request.item_attunement = Some((1, level));
    }
    (k, request)
}

#[test]
fn handin_ace_auto_accept_and_scripted_sticky_outcomes() {
    for (level, allow, categories, category, count) in [
        (0, false, &[][..], 6, 3),
        (1, false, &[], 6, 3),
        (1, false, &[6], 6, 3),
        (1, false, &[1, 6], 1, 3),
        (2, true, &[6], 6, 1),
        (2, true, &[6, 1], 1, 0),
        (2, false, &[1], 1, 0),
    ] {
        let (mut k, request) = auto_handin(level, allow, categories);
        let ticket = k.prepare_npc_handin(request).unwrap();
        assert_eq!((ticket.category, ticket.accepted_count), (category, count));
        assert_eq!(
            ticket.checkpoint.vm.work.len(),
            usize::from(!categories.is_empty())
        );
        assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10);
        let receipt = bace_simulation::InventoryReceipt {
            operation: ticket.inventory.operation,
            revisions: ticket
                .inventory
                .proposal
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect(),
        };
        k.confirm_npc_handin_committed(&ticket, &receipt).unwrap();
        assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10 - count);
    }
}

#[test]
fn handin_never_auto_accepts_sticky_or_unverified_instances() {
    for (level, allow, categories, evidence, failure) in [
        (2, true, &[][..], Some((1, 2)), NpcFailure::MissingContent),
        (3, true, &[], Some((1, 3)), NpcFailure::MissingContent),
        (2, false, &[6], Some((1, 2)), NpcFailure::InvalidInput),
        (1, true, &[], None, NpcFailure::MissingContent),
        (1, true, &[], Some((2, 1)), NpcFailure::Conflict),
        (2, true, &[], Some((1, 0)), NpcFailure::Conflict),
    ] {
        let (mut k, mut request) = auto_handin(level, allow, categories);
        request.item_attunement = evidence;
        assert_eq!(k.prepare_npc_handin(request).unwrap_err(), failure);
        assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10);
        assert!(k.take_inventory_proposal().is_none());
        k.step().unwrap();
        assert!(k.take_npc_proposal().is_none());
    }
}

// ACE 47edade3 Player_Inventory.cs:3417–3448 and WorldObject.cs:837–853.
#[test]
fn npc_nested_handin_sticky_disables_auto_only_and_consumption_requires_exact_receipt() {
    for (level, allow, categories, category, count) in [
        (0, false, &[][..], 6, 1),
        (1, false, &[1], 1, 1),
        (2, true, &[6], 6, 1),
        (2, true, &[6, 1], 1, 0),
    ] {
        let (mut k, request) = handin_fixture(level, allow, categories, true);
        let ticket = k.prepare_npc_handin(request).unwrap();
        assert_eq!((ticket.category, ticket.accepted_count), (category, count));
        let proposal = &ticket.inventory.proposal;
        for id in 10..=12 {
            assert!(proposal.participants.contains(&(EntityId(id), 1)));
        }
        assert_eq!(proposal.changes.len(), 3 * count as usize);
        assert_eq!(proposal.actor_burden, if count == 0 { 12 } else { 0 });
        let receipt = bace_simulation::InventoryReceipt {
            operation: ticket.inventory.operation,
            revisions: proposal
                .changes
                .iter()
                .map(|c| (c.after.id, c.after.revision))
                .collect(),
        };
        if count != 0 {
            let mut short = receipt.clone();
            short.revisions.pop();
            assert!(k.confirm_npc_handin_committed(&ticket, &short).is_err());
        }
        assert_eq!(k.inventory_item(EntityId(12)).unwrap().stack, 10);
        k.confirm_npc_handin_committed(&ticket, &receipt).unwrap();
        for id in 10..=12 {
            assert_eq!(k.inventory_item(EntityId(id)).is_some(), count == 0);
            if id != 12 {
                assert_eq!(k.inventory_container(EntityId(id)).is_some(), count == 0);
            }
        }
    }
}

#[test]
fn npc_nested_handin_rejects_sticky_auto_and_incomplete_or_stale_evidence() {
    let (mut k, request) = handin_fixture(2, false, &[], true);
    assert!(k.prepare_npc_handin(request).is_err());
    let (mut k, request) = handin_fixture(1, false, &[], true);
    let mut stale = request.clone();
    Arc::make_mut(&mut stale.contents)[1].1 += 1;
    assert!(k.prepare_npc_handin(stale).is_err());
    let mut short = request.clone();
    short.contents = Arc::from(&short.contents[..1]);
    assert!(k.prepare_npc_handin(short).is_err());
    let ticket = k.prepare_npc_handin(request).unwrap();
    k.reject_npc_handin(&ticket).unwrap();
    assert!(k.inventory_container(EntityId(10)).is_some());
    assert_eq!(k.inventory_item(EntityId(12)).unwrap().stack, 10);
}

#[test]
fn npc_handin_and_inspection_ignore_other_actors_containers() {
    for (level, categories, pack) in [(0, &[][..], false), (2, &[1], false), (0, &[], true)] {
        let (mut k, request) = handin_fixture(level, false, categories, pack);
        for id in 1000..2024 {
            k.register_inventory_container(bace_inventory::InventoryContainer {
                id: EntityId(id),
                revision: 0,
                root_owner: Some(EntityId(id)),
                slots: 8,
                pack_slots: 2,
                burden_limit: 1000,
                accessible: true,
                open: false,
                generation: 0,
            })
            .unwrap();
        }
        let ticket = k.prepare_npc_handin(request).unwrap();
        assert!(
            ticket
                .inventory
                .proposal
                .participants
                .iter()
                .all(|(id, _)| id.0 < 1000)
        );
        k.reject_npc_handin(&ticket).unwrap();
    }
}

// ACE Player_Inventory:3224–3229,3451–3455,3475–3476. A gameplay
// refusal carries its reason to replication without admitting any work.
#[test]
fn npc_handin_dispatch_distinguishes_refusals_from_internal_conflicts() {
    use bace_simulation::{
        NpcHandInRejection as Rejection, NpcServiceAction, NpcServiceCommand, NpcServiceResult,
    };
    for (level, categories, count, expected) in [
        (2, &[][..], 1, Rejection::NotWanted),
        (2, &[6], 1, Rejection::GiveDisabled),
        (0, &[], 2, Rejection::InvalidAmount),
    ] {
        let (mut k, mut request) = handin_fixture(level, false, categories, true);
        request.count = count;
        let action = NpcServiceAction::PrepareHandIn { request };
        let outcome = k.dispatch_npc_service(NpcServiceCommand {
            correlation: 19,
            action,
        });
        assert!(
            matches!(outcome.result, Ok(NpcServiceResult::HandInRejected(actual)) if actual == expected)
        );
        assert_eq!(k.inventory_item(EntityId(12)).unwrap().stack, 10);
        assert!(k.take_inventory_proposal().is_none());
        assert!(k.take_npc_proposal().is_none());
    }
}

// ACE 47edade3 Player_Inventory.cs:3232–3257. Only MoveTo success may
// enter GiveObjectToNPC. Keep the exact server-held bag graph across polls.
#[test]
fn npc_give_walks_before_reservation_and_polls_only_the_original_operation() {
    use bace_simulation::{NpcServiceAction as A, NpcServiceCommand, NpcServiceResult as R};
    let k = kernel_with_handin_flags(128, true, 3., 7., [10; 3], (true, true, None));
    let (mut k, request) = install_handin_fixture(k, 1, &[6], true);
    let actor = request.context.actor;
    let source = request.source;
    let dispatch = |k: &mut Kernel, action| {
        k.dispatch_npc_service(NpcServiceCommand {
            correlation: 19,
            action,
        })
        .result
    };
    let mut stale = request.clone();
    stale.contents = Arc::from([(EntityId(11), 1, 0), (EntityId(12), 2, 1)]);
    assert!(matches!(
        dispatch(&mut k, A::PrepareHandIn { request: stale }),
        Err(NpcFailure::Conflict)
    ));
    assert!(k.world().body(actor).unwrap().server_move().is_none());
    assert!(matches!(
        dispatch(
            &mut k,
            A::PrepareHandIn {
                request: request.clone()
            }
        ),
        Ok(R::MovementProgress(false))
    ));
    assert!(k.world().body(actor).unwrap().server_move().is_some());
    assert!(matches!(
        dispatch(&mut k, A::PollUse { actor, source }),
        Err(NpcFailure::Conflict)
    ));
    let poll = |operation, cancel| A::PollHandIn {
        actor,
        source,
        operation,
        cancel,
    };
    assert!(matches!(
        dispatch(&mut k, poll(request.operation + 1, true)),
        Err(NpcFailure::Conflict)
    ));
    for _ in 0..300 {
        assert!(k.take_npc_proposal().is_none());
        assert!(k.take_inventory_proposal().is_none());
        assert_eq!(k.inventory_item(EntityId(12)).unwrap().stack, 10);
        k.step().unwrap();
        match dispatch(&mut k, poll(request.operation, false)).unwrap() {
            R::MovementProgress(false) => continue,
            R::HandIn(ticket) => {
                assert_eq!(ticket.request, request);
                assert_eq!(ticket.inventory.proposal.changes.len(), 3);
                assert!(k.world().body(actor).unwrap().server_move().is_none());
                assert_eq!(k.inventory_item(EntityId(12)).unwrap().stack, 10);
                k.reject_npc_handin(&ticket).unwrap();
                return;
            }
            result => panic!("unexpected hand-in result {result:?}"),
        }
    }
    panic!("NPC Give never arrived");
}

#[test]
fn npc_give_cancellation_stops_approach_without_spending_or_replaying() {
    use bace_simulation::{
        NpcHandInRejection as Reject, NpcServiceAction as A, NpcServiceCommand,
        NpcServiceResult as R,
    };
    let k = kernel_with_handin_flags(128, true, 3., 7., [10; 3], (true, true, None));
    let (mut k, request) = install_handin_fixture(k, 0, &[6], false);
    let actor = request.context.actor;
    let dispatch = |k: &mut Kernel, action| {
        k.dispatch_npc_service(NpcServiceCommand {
            correlation: 19,
            action,
        })
        .result
    };
    assert!(matches!(
        dispatch(
            &mut k,
            A::PrepareHandIn {
                request: request.clone()
            }
        ),
        Ok(R::MovementProgress(false))
    ));
    let cancel = A::PollHandIn {
        actor,
        source: request.source,
        operation: request.operation,
        cancel: true,
    };
    assert!(matches!(
        dispatch(&mut k, cancel),
        Ok(R::HandInRejected(Reject::Cancelled))
    ));
    assert!(k.world().body(actor).unwrap().server_move().is_none());
    assert_eq!(k.inventory_item(request.item).unwrap().stack, 10);
    assert!(matches!(
        dispatch(&mut k, A::PrepareHandIn { request }),
        Err(NpcFailure::InvalidInput)
    ));
    assert!(k.take_inventory_proposal().is_none());
    assert!(k.take_npc_proposal().is_none());
}

// ACE Player.cs:171 and Player_Inventory.cs:3397–3402 distinguish the
// player's heritage from the recipient's CreatureType (Int 2, Olthoi = 1).
#[test]
fn npc_give_olthoi_heritage_only_accepts_olthoi_recipients() {
    use bace_simulation::{
        NpcHandInRejection as Reject, NpcServiceAction as A, NpcServiceCommand,
        NpcServiceResult as R,
    };
    for (olthoi, creature_type, cowers) in [
        (true, None, true),
        (true, Some(31), true),
        (true, Some(1), false),
        (false, Some(1), false),
        (false, Some(31), false),
    ] {
        let k = kernel_with_handin_flags(128, true, 3., 2., [10; 3], (true, true, creature_type));
        let (mut k, request) = install_handin_fixture(k, 0, &[6], false);
        register_presence_as(&mut k, olthoi);
        let result = k
            .dispatch_npc_service(NpcServiceCommand {
                correlation: 1,
                action: A::PrepareHandIn { request },
            })
            .result
            .unwrap();
        if cowers {
            assert!(matches!(result, R::HandInRejected(Reject::Cowers)));
            assert_eq!(k.inventory_item(EntityId(10)).unwrap().stack, 10);
            assert!(k.take_inventory_proposal().is_none());
            assert!(k.take_npc_proposal().is_none());
        } else {
            assert!(matches!(result, R::HandIn(_)));
        }
    }
}
