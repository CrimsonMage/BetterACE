use bace_housing::*;
use bace_types::EntityId as Id;
fn state() -> HousingState {
    HousingState {
        house: Id(0x70000001),
        revision: 1,
        owner: None,
        allegiance_monarch: None,
        generation: 1,
        purchased_at: 0,
        period_start: 0,
        rent_due: 0,
        interval_seconds: 30 * 86400,
        maintenance_free: false,
        open: false,
        storage_open: false,
        hooks_visible: true,
        guests: vec![],
        rent: vec![HousePayment {
            template: 273,
            required: 10,
            paid: 0,
        }],
    }
}
fn actor() -> HousingActor {
    HousingActor {
        actor: Id(0x50000001),
        account: 1,
        level: 100,
        monarch: true,
        allegiance_rank: 6,
        account_age_seconds: 30 * 86400,
        previous_purchase: 0,
        owns_house: false,
        in_range: true,
    }
}
fn rules() -> PurchaseRules {
    PurchaseRules {
        minimum_level: 20,
        requires_monarch: false,
        minimum_rank: 0,
        account_age_seconds: 15 * 86400,
        cooldown_seconds: 30 * 86400,
        apartment: false,
        buy: vec![HousePayment {
            template: 273,
            required: 100,
            paid: 0,
        }],
    }
}
fn coins(count: u32) -> PaymentItem {
    PaymentItem {
        item: Id(0x80000001),
        template: 273,
        revision: 1,
        count,
        currency_value: 1,
        trade_note: false,
    }
}
#[test]
fn purchase_and_partial_rent_are_proposals_with_exact_payment_counts() {
    let input = state();
    let purchase = propose_purchase(&input, actor(), &rules(), &[coins(150)], 100).unwrap();
    assert_eq!(purchase.payments[0].count, 100);
    assert!(input.owner.is_none());
    let paid = propose_rent(&purchase.after, actor().actor, &[coins(4)]).unwrap();
    assert_eq!(paid.after.rent[0].paid, 4);
    let paid = propose_rent(&paid.after, actor().actor, &[coins(6)]).unwrap();
    let due = propose_due_rent(&paid.after, paid.after.rent_due + 1, true, true)
        .unwrap()
        .unwrap();
    assert_eq!(due.after.owner, Some(actor().actor));
    assert_eq!(due.after.rent[0].paid, 0);
    assert_eq!(due.after.rent_due, 100 + 60 * 86400);
}
#[test]
fn eviction_retains_contents_by_omitting_deletions_and_invalidates_every_old_view() {
    let owned = propose_purchase(&state(), actor(), &rules(), &[coins(100)], 100)
        .unwrap()
        .after;
    let view = owned.open_view(actor().actor, true).unwrap();
    let evicted = propose_due_rent(&owned, owned.rent_due + 1, true, true)
        .unwrap()
        .unwrap();
    assert!(evicted.after.owner.is_none());
    assert!(!evicted.after.permits(actor().actor, true));
    assert!(evicted.after.validate_view(view).is_err());
    let next = HousingActor {
        actor: Id(0x50000002),
        ..actor()
    };
    let inherited = propose_purchase(
        &evicted.after,
        next,
        &rules(),
        &[coins(100)],
        owned.rent_due + 100,
    )
    .unwrap();
    assert!(inherited.after.permits(next.actor, true));
    assert!(!inherited.after.permits(actor().actor, true));
}
#[test]
fn rent_disabled_and_maintenance_free_advance_without_eviction_offline() {
    let owned = propose_purchase(&state(), actor(), &rules(), &[coins(100)], 100)
        .unwrap()
        .after;
    let advanced = propose_due_rent(&owned, 100 + 100 * 86400, false, false)
        .unwrap()
        .unwrap();
    assert!(advanced.after.owner.is_some());
    assert_eq!(advanced.after.rent_due, 100 + 120 * 86400);
    assert!(
        propose_due_rent(&owned, owned.rent_due, true, true)
            .unwrap()
            .is_none()
    );
}
#[test]
fn permission_revocation_fences_open_storage_and_due_failures_keep_deadlines() {
    let mut owned = propose_purchase(&state(), actor(), &rules(), &[coins(100)], 100)
        .unwrap()
        .after;
    owned = propose_permission(
        &owned,
        actor().actor,
        PermissionChange::Guest {
            player: Id(0x50000002),
            storage: true,
        },
    )
    .unwrap()
    .after;
    let view = owned.open_view(Id(0x50000002), true).unwrap();
    let denied = propose_permission(&owned, actor().actor, PermissionChange::ClearStorage).unwrap();
    assert!(denied.after.validate_view(view).is_err());
    let mut queue = RentScheduler::new(2).unwrap();
    queue.schedule(owned.house, 50).unwrap();
    let ticket = queue.next_due(51).unwrap();
    assert_eq!(queue.next_due(1000), Some(ticket));
    assert!(queue.acknowledge(ticket));
    assert!(queue.next_due(1000).is_none());
}

#[test]
fn guests_and_storage_end_with_ownership_even_when_the_contents_remain() {
    let owner = actor().actor;
    let guest = Id(0x50000002);
    let mut owned = propose_purchase(&state(), actor(), &rules(), &[coins(100)], 100)
        .unwrap()
        .after;
    for change in [
        PermissionChange::Guest {
            player: guest,
            storage: true,
        },
        PermissionChange::Open(true),
        PermissionChange::HooksVisible(false),
    ] {
        owned = propose_permission(&owned, owner, change).unwrap().after;
    }
    let old_view = owned.open_view(guest, true).unwrap();
    for vacant in [
        propose_abandon(&owned, owner).unwrap().after,
        propose_eviction(&owned).unwrap().after,
    ] {
        assert!(!vacant.open && vacant.hooks_visible && vacant.guests.is_empty());
        assert!(!vacant.permits(guest, false) && !vacant.permits(guest, true));
        assert!(propose_permission(&vacant, owner, PermissionChange::Open(true)).is_err());
        let bought = propose_purchase(&vacant, actor(), &rules(), &[coins(100)], 200)
            .unwrap()
            .after;
        assert!(!bought.permits(guest, false) && !bought.permits(guest, true));
        assert!(bought.validate_view(old_view).is_err());
    }
}

#[test]
fn house_max_guests_limits_additions_without_blocking_revocation() {
    let mut owned = propose_purchase(&state(), actor(), &rules(), &[coins(100)], 100)
        .unwrap()
        .after;
    let next = |id| PermissionChange::Guest {
        player: Id(id),
        storage: false,
    };
    for i in 2..130 {
        owned = propose_permission(&owned, actor().actor, next(0x50000000 + i))
            .unwrap()
            .after;
    }
    assert!(propose_permission(&owned, actor().actor, next(0x50000100)).is_err());
    assert!(
        propose_permission(&owned, actor().actor, PermissionChange::ClearGuests)
            .unwrap()
            .after
            .guests
            .is_empty()
    );
}

#[test]
fn monarchy_storage_downgrades_to_guest_and_expires_with_the_title() {
    let owner = actor().actor;
    let mut state = propose_purchase(&state(), actor(), &rules(), &[coins(100)], 100)
        .unwrap()
        .after;
    for enabled in [true, false] {
        state = propose_permission(
            &state,
            owner,
            PermissionChange::AllegianceStorage {
                monarch: owner,
                enabled,
            },
        )
        .unwrap()
        .after;
        assert_eq!(state.allegiance_monarch, Some(owner));
        assert!(state.permits(owner, true));
        assert!(state.permits_allegiance(owner, false));
        assert_eq!(state.permits_allegiance(owner, true), enabled);
        assert!(!state.permits_allegiance(Id(99), false));
        assert_eq!(
            state.guests,
            vec![HouseGuest {
                player: owner,
                storage: enabled
            }]
        );
    }
    let vacant = propose_eviction(&state).unwrap().after;
    assert!(vacant.guests.is_empty() && vacant.allegiance_monarch.is_none());
    let revoked = propose_permission(
        &state,
        owner,
        PermissionChange::AllegianceGuest {
            monarch: owner,
            enabled: false,
        },
    )
    .unwrap()
    .after;
    assert!(revoked.guests.is_empty() && revoked.allegiance_monarch.is_none());
}

#[test]
fn only_the_owner_can_retire_one_deed_and_apartment_tenures_cannot_alias() {
    let mut rules = rules();
    rules.apartment = true;
    let owned = propose_purchase(&state(), actor(), &rules, &[coins(100)], 100)
        .unwrap()
        .after;
    let deed = PaymentItem {
        template: 9549,
        ..coins(1)
    };
    assert!(owned.abandon_with_deed(Id(2), &[deed]).is_err());
    assert!(owned.abandon_with_deed(actor().actor, &[coins(1)]).is_err());
    assert!(
        owned
            .abandon_with_deed(actor().actor, &[deed, deed])
            .is_err()
    );
    let released = owned.abandon_with_deed(actor().actor, &[deed]).unwrap();
    assert_eq!(
        released.payments,
        vec![PaymentUse {
            item: deed.item,
            revision: 1,
            count: 1
        }]
    );
    assert!(released.after.owner.is_none());
    for now in [99, 100] {
        assert!(propose_purchase(&released.after, actor(), &rules, &[coins(100)], now).is_err());
    }
    assert!(propose_purchase(&released.after, actor(), &rules, &[coins(100)], 101).is_ok());
}

#[test]
fn guest_notices_and_removals_follow_only_changed_personal_grants() {
    use GuestChange as G;
    let mut home = propose_purchase(&state(), actor(), &rules(), &[coins(100)], 100)
        .unwrap()
        .after;
    let owner = actor().actor;
    let guest = Id(0x50000002);
    let friend = Id(0x50000003);
    let monarch = Id(0x50000004);
    let stranger = Id(0x50000005);
    let mut change = |action| {
        let proposal = propose_permission(&home, owner, action).unwrap();
        home = proposal.after.clone();
        proposal
    };
    let add = change(PermissionChange::Guest {
        player: guest,
        storage: true,
    });
    assert_eq!(add.guest_changes()[&guest], G::InvitedWithStorage);
    let add = change(PermissionChange::Guest {
        player: friend,
        storage: false,
    });
    assert_eq!(add.guest_changes()[&friend], G::Invited);
    let bulk = change(PermissionChange::StorageOpen(true));
    assert_eq!(bulk.guest_changes(), [(friend, G::StorageGranted)].into());
    assert!(
        change(PermissionChange::StorageOpen(true))
            .guest_changes()
            .is_empty()
    );
    let revoke = change(PermissionChange::ClearStorage);
    assert_eq!(
        revoke.guest_changes(),
        [(friend, G::StorageRevoked), (guest, G::StorageRevoked)].into()
    );
    assert!(!revoke.revoked_entry());
    assert!(
        change(PermissionChange::AllegianceGuest {
            monarch,
            enabled: true
        })
        .guest_changes()
        .is_empty()
    );
    change(PermissionChange::Open(true));
    let removed = change(PermissionChange::RemoveGuest(guest));
    assert!(removed.removes_visitor(guest, None));
    assert!(!removed.removes_visitor(stranger, None));
    let closed = change(PermissionChange::Open(false));
    assert!(closed.removes_visitor(stranger, None));
    assert!(!closed.removes_visitor(friend, None));
    assert!(!closed.removes_visitor(stranger, Some(monarch)));
    let clear = change(PermissionChange::ClearGuests);
    assert_eq!(clear.guest_changes(), [(friend, G::Removed)].into());
    assert!(clear.removes_visitor(friend, None));
    assert!(clear.removes_visitor(stranger, Some(monarch)));
    assert!(!clear.removes_visitor(owner, None));
}
