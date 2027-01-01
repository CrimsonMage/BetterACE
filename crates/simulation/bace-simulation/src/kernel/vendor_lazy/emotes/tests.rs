//! Vendor.CheckClose at 47edade3 watches the most recent customer every
//! 1.5 seconds, even when the previous visitor is already out of range.
use super::*;
use bace_character::{CharacterProgression, ProgressionTables, RankTable};
use bace_content::{Emote, EmoteAction};
use bace_emotes::{NativeLimits, NativeProgram};
use bace_gameplay_api::SessionId;
use bace_geometry::Vec3;
use bace_types::{AccountId, CellId};

const SHOP: EntityId = EntityId(3);

fn customer(id: u32) -> CharacterBinding {
    CharacterBinding {
        actor: EntityId(id),
        session: SessionId(id.into()),
        account: AccountId(id.into()),
    }
}

fn shop() -> Kernel {
    let mut k = crate::synthetic_scenario(2, 1).unwrap();
    k.bind_transient_epoch(2).unwrap();
    k.seed_npc_ticket_epoch(2).unwrap();
    k.configure_npc_services_without_catalogs(
        Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
        1000,
    )
    .unwrap();
    for id in 1..=2 {
        let ranks = RankTable::new(&[0, 10]).unwrap();
        k.register_character(
            customer(id),
            CharacterProgression::new(
                &[],
                Arc::new(ProgressionTables {
                    attributes: ranks.clone(),
                    vitals: ranks.clone(),
                    trained_skills: ranks.clone(),
                    specialized_skills: ranks,
                }),
                0,
                0,
            )
            .unwrap(),
        )
        .unwrap();
        k.register_character_ui(
            customer(id),
            crate::OwnedUiState {
                state: Default::default(),
                known_spells: vec![],
                component_templates: vec![],
                entered: true,
            },
        )
        .unwrap();
    }
    k.register_vendor_stock(SHOP, 10).unwrap();
    let rows = vec![Emote {
        category: 2,
        vendor_type: Some(2),
        probability: 1.,
        actions: vec![EmoteAction {
            r#type: 10,
            message: Some("Safe travels.".into()),
            ..Default::default()
        }],
        ..Default::default()
    }];
    k.register_native_npc(
        SHOP,
        Arc::new(NativeProgram::prepare(rows, NativeLimits::default()).unwrap()),
        0.,
    )
    .unwrap();
    k
}

fn visit(k: &mut Kernel, id: u32) {
    k.adopt_vendor_cue(
        VendorCue {
            vendor: SHOP,
            customer: customer(id),
            visit: Visit::Open,
        },
        &VendorDecision::Confirmed,
    );
}
fn departure(k: &mut Kernel, tick: u64) -> Option<EntityId> {
    k.tick = tick;
    let mut rejected = vec![];
    k.check_vendor_departures(&mut rejected);
    assert!(rejected.is_empty(), "{rejected:?}");
    let failures = k.step_native_npcs();
    assert!(failures.is_empty(), "{failures:?}");
    k.take_npc_notification().map(|n| {
        assert_eq!(n.context.source, SHOP);
        n.context.target.unwrap()
    })
}

#[test]
fn last_visitor_keeps_original_deadline_and_closes_once_after_leaving_range() {
    let mut k = shop();
    visit(&mut k, 1);
    k.tick = 42;
    k.world
        .teleport(
            customer(2).actor,
            CellId(0x10001),
            Vec3::new(-497.2, -500., 0.5),
        )
        .unwrap();
    visit(&mut k, 2);
    assert_eq!(departure(&mut k, 44), None);
    assert_eq!(departure(&mut k, 45), None);
    assert_eq!(k.vendor_visits.due, BTreeSet::from([(90, SHOP)]));
    k.world
        .teleport(
            customer(2).actor,
            CellId(0x10001),
            Vec3::new(-510., -500., 0.5),
        )
        .unwrap();
    assert_eq!(departure(&mut k, 89), None);
    assert_eq!(departure(&mut k, 90), Some(customer(2).actor));
    assert!(k.vendor_visits.latest.is_empty());
    assert_eq!(departure(&mut k, 135), None);
}

#[test]
fn stale_session_and_retired_shop_cannot_retain_or_redirect_a_departure() {
    let mut k = shop();
    visit(&mut k, 1);
    k.detach_vendor_customer(customer(2));
    assert_eq!(k.vendor_visits.latest.len(), 1);
    k.detach_vendor_customer(customer(1));
    assert!(k.vendor_visits.latest.is_empty());
    assert!(k.vendor_visits.due.is_empty());
    visit(&mut k, 2);
    k.remove_vendor_shop(SHOP);
    assert!(k.vendor_visits.latest.is_empty());
    assert!(k.vendor_visits.due.is_empty());
    assert_eq!(departure(&mut k, 45), None);
}

#[test]
fn delayed_open_belongs_to_the_first_exact_receipt_only() {
    let mut k = shop();
    let batch = PreparedVendorLazyStock {
        vendor: SHOP,
        vendor_expected_version: 1,
        marker: EntityId(0x8000_2001),
        operation_id: "vendor-emote-open".into(),
        source_revision: 1,
        source_hash: [7; 32],
        expected_stock_revision: 0,
        entries: vec![],
    };
    let receipt = VendorLazyStockReceipt {
        vendor: SHOP,
        marker: batch.marker,
        operation_id: batch.operation_id.clone(),
        marker_version: 1,
        items: vec![],
    };
    let ticket = k.reserve_vendor_lazy_stock(batch).unwrap();
    k.adopt_vendor_cue(
        VendorCue {
            vendor: SHOP,
            customer: customer(1),
            visit: Visit::Open,
        },
        &VendorDecision::Reserved(ticket),
    );
    assert!(k.vendor_visits.latest.is_empty());
    let confirm = |receipt| VendorCommand {
        correlation: 1,
        action: VendorAction::Confirm(receipt),
    };
    let mut stale = receipt.clone();
    stale.marker_version = 2;
    assert!(k.vendor_command(confirm(stale)).result.is_err());
    assert!(k.vendor_visits.latest.is_empty());
    assert!(k.vendor_command(confirm(receipt.clone())).result.is_ok());
    assert_eq!(k.vendor_visits.latest[&SHOP], (customer(1), 45));
    k.detach_vendor_customer(customer(1));
    assert!(k.vendor_command(confirm(receipt)).result.is_ok());
    assert!(k.vendor_visits.latest.is_empty());
}
