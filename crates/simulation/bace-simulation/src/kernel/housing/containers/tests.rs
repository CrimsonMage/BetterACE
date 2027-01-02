use super::*;
use bace_gameplay_api::SessionId;
use bace_housing::{HouseGuest, HousingState, PurchaseRules};
use bace_inventory::{InventoryContainer, InventoryItem, ItemPlace};
use bace_types::AccountId;

const CHEST: HouseContainer = HouseContainer {
    id: EntityId(0x70123123),
    house: EntityId(0x70123100),
    template: 9687,
    use_radius_mm: 1000,
    kind: HouseContainerKind::Storage,
};
const OWNER: CharacterBinding = CharacterBinding {
    actor: EntityId(10),
    account: AccountId(50),
    session: SessionId(4),
};

fn dwelling() -> crate::HousingRegistration {
    crate::HousingRegistration {
        slumlord: EntityId(20),
        state: HousingState {
            house: CHEST.house,
            revision: 2,
            owner: Some(OWNER.actor),
            allegiance_monarch: None,
            generation: 1,
            purchased_at: 1000,
            period_start: 1000,
            rent_due: 2000,
            interval_seconds: 1000,
            maintenance_free: false,
            open: true,
            storage_open: false,
            hooks_visible: true,
            guests: vec![HouseGuest {
                player: EntityId(12),
                storage: false,
            }],
            rent: vec![],
        },
        rules: PurchaseRules {
            minimum_level: 1,
            requires_monarch: false,
            minimum_rank: 0,
            account_age_seconds: 0,
            cooldown_seconds: 0,
            apartment: false,
            buy: vec![],
        },
        owner_account: Some(OWNER.account.0),
    }
}

#[test]
fn house_container_requires_owner_account_for_visible_hook_and_explicit_storage_for_guest() {
    let mut registration = dwelling();
    let hook = HouseContainer {
        kind: HouseContainerKind::Hook {
            hook_type: 1,
            item_types: u32::MAX,
        },
        ..CHEST
    };
    let alt = CharacterBinding {
        actor: EntityId(11),
        ..OWNER
    };
    let guest = CharacterBinding {
        actor: EntityId(12),
        account: AccountId(60),
        ..OWNER
    };
    assert!(CHEST.permits(&registration, OWNER));
    assert!(CHEST.permits(&registration, alt));
    assert!(hook.permits(&registration, alt));
    assert!(!CHEST.permits(&registration, guest));
    registration.state.guests[0].storage = true;
    assert!(CHEST.permits(&registration, guest));
    assert!(!hook.permits(&registration, guest));
    registration.state.hooks_visible = false;
    assert!(!hook.permits(&registration, OWNER));
    registration.state.owner = None;
    assert!(!CHEST.permits(&registration, OWNER));
    assert!(!CHEST.permits(&registration, guest));
}

fn open_storage() -> (Kernel, HouseContainerView, ActionContext) {
    let mut kernel = Kernel::new(bace_world::World::default(), 16).unwrap();
    kernel
        .register_inventory_container(InventoryContainer {
            id: CHEST.id,
            revision: 1,
            root_owner: None,
            slots: 26,
            pack_slots: 1,
            burden_limit: 0,
            accessible: true,
            open: true,
            generation: 7,
        })
        .unwrap();
    kernel
        .register_inventory_item(InventoryItem {
            id: CHEST.id,
            structure: None,
            revision: 1,
            template: CHEST.template,
            stack_key: 1,
            place: ItemPlace::World,
            stack: 1,
            maximum_stack: 1,
            unit_burden: 0,
            unit_value: 0,
            pack_slot: false,
            is_container: true,
            attuned: false,
            trade_reserved: false,
            active_pet: false,
            unique: false,
            quest_allowed: true,
            valid_wield: 0,
            incompatible_wield: 0,
            wield_requirements_met: true,
        })
        .unwrap();
    let view = HouseContainerView {
        container: CHEST,
        binding: OWNER,
        access_generation: 23,
        view_generation: 7,
        source_revision: 3,
        activation_epoch: 2,
        monarch: None,
        staff_access: false,
    };
    kernel.house_containers.insert(CHEST.id, view);
    kernel.region_content_heads.insert(0x123, (2, 3, [1; 32]));
    let context = ActionContext {
        actor: OWNER.actor,
        session: OWNER.session,
        account: OWNER.account,
        sequence: 2,
    };
    (kernel, view, context)
}

#[test]
fn mrt_requires_a_live_toggle_and_owned_link_and_closes_only_staff_views() {
    use bace_gameplay_api::staff::{StaffPrivileges, StaffRegistration};

    let (mut kernel, mut view, context) = open_storage();
    let mut house = dwelling();
    house.state.owner = Some(EntityId(31));
    house.owner_account = Some(32);
    house.state.hooks_visible = false;
    let hook = HouseContainer {
        kind: HouseContainerKind::Hook {
            hook_type: 1,
            item_types: u32::MAX,
        },
        ..CHEST
    };
    let member = StaffRegistration {
        binding: OWNER,
        privileges: StaffPrivileges {
            account_access: 2,
            sentinel: true,
            ..Default::default()
        },
    };
    kernel.staff.register(member).unwrap();
    assert!(!kernel.staff_house_access(CHEST, &house, OWNER));
    kernel.staff.set_house_bypass(OWNER, true, false);
    for object in [CHEST, hook] {
        assert!(!object.permits(&house, OWNER));
        assert!(kernel.staff_house_access(object, &house, OWNER));
        assert!(!kernel.staff_house_access(
            object,
            &house,
            CharacterBinding {
                session: SessionId(8),
                ..OWNER
            }
        ));
    }
    house.state.owner = None;
    assert!(!kernel.staff_house_access(CHEST, &house, OWNER));
    kernel.close_staff_house_views(OWNER);
    assert_eq!(kernel.checked_house_view(context, CHEST.id), Ok(Some(view)));
    view.staff_access = true;
    kernel.house_containers.insert(CHEST.id, view);
    assert_eq!(kernel.checked_house_view(context, CHEST.id), Ok(Some(view)));
    kernel
        .refresh_staff(StaffRegistration {
            privileges: StaffPrivileges::default(),
            ..member
        })
        .unwrap();
    assert_eq!(kernel.checked_house_view(context, CHEST.id), Ok(None));
    assert!(!kernel.inventory.container(CHEST.id).unwrap().open);
    kernel.house_containers.insert(CHEST.id, view);
    assert_eq!(
        kernel.checked_house_view(context, CHEST.id),
        Err(I::AccessDenied)
    );
}

#[test]
fn house_container_checks_connection_epoch_and_revokes_on_generation_change() {
    let (mut kernel, view, context) = open_storage();
    // A late acknowledgement of an older eviction must not revoke a view
    // already opened under the subsequent owner's generation.
    kernel.invalidate_house_containers(CHEST.house, 22);
    assert_eq!(kernel.checked_house_view(context, CHEST.id), Ok(Some(view)));
    assert_eq!(
        kernel.checked_house_view(
            ActionContext {
                session: SessionId(7),
                ..context
            },
            CHEST.id
        ),
        Err(I::AccessDenied)
    );
    kernel.region_content_heads.insert(0x123, (3, 3, [1; 32]));
    assert_eq!(
        kernel.checked_house_view(context, CHEST.id),
        Err(I::StaleView)
    );
    kernel.invalidate_house_containers(CHEST.house, 24);
    assert_eq!(kernel.checked_house_view(context, CHEST.id), Ok(None));
    assert!(!kernel.inventory.container(CHEST.id).unwrap().open);
}

#[test]
fn house_container_hook_requires_matching_mount_and_item_flags() {
    let floor = HouseContainerKind::Hook {
        hook_type: 1,
        item_types: u32::MAX,
    };
    let restricted_wall = HouseContainerKind::Hook {
        hook_type: 2,
        item_types: 0x20,
    };
    // Stock firewood (244) has Int151=9 (floor + yard). An unrestricted
    // floor must accept it but reject a ceiling-only chandelier (241).
    assert!(floor.accepts_item(9, 0x80));
    assert!(!floor.accepts_item(4, 0x80));
    assert!(!floor.accepts_item(0, 0x80));
    assert!(!floor.accepts_item(9, 0));
    assert!(restricted_wall.accepts_item(3, 0x20));
    assert!(!restricted_wall.accepts_item(3, 0x80));
}

#[test]
fn late_house_load_cannot_replace_an_open_view_or_reopen_after_revocation() {
    let (mut kernel, view, context) = open_storage();
    let mut registration = dwelling();
    registration.state.generation = view.access_generation - 1;
    kernel.housing.install_barrier(crate::HouseBarrier {
        house: CHEST.house,
        generation: view.access_generation,
        owner_account: registration.owner_account,
        open: false,
        guests: vec![],
        monarch: None,
    });
    assert_eq!(
        kernel.use_house_container(context, &registration, view.source_revision, CHEST, false),
        Err(E::StaleView)
    );
    assert_eq!(kernel.checked_house_view(context, CHEST.id), Ok(Some(view)));
    kernel.evict_house_access(CHEST.house, view.access_generation + 1);
    assert_eq!(
        kernel.use_house_container(context, &registration, view.source_revision, CHEST, false),
        Err(E::StaleView)
    );
    assert_eq!(kernel.checked_house_view(context, CHEST.id), Ok(None));
}

#[test]
fn hidden_hooker_access_is_independent_of_storage_and_book_use() {
    use super::super::hidden_hook::mounted_access;
    let mut home = dwelling();
    let alt = CharacterBinding {
        actor: EntityId(11),
        ..OWNER
    };
    let guest = CharacterBinding {
        actor: EntityId(12),
        account: AccountId(60),
        ..OWNER
    };
    let outsider = CharacterBinding {
        actor: EntityId(13),
        account: AccountId(61),
        ..OWNER
    };
    assert!(!mounted_access(&home, OWNER, 64, None)); // visible hooks are containers
    home.state.hooks_visible = false;
    home.state.open = false;
    for viewer in [OWNER, alt, guest] {
        assert!(mounted_access(&home, viewer, 64, None));
        assert!(!mounted_access(&home, viewer, 1, None));
    }
    assert!(!mounted_access(&home, outsider, 64, None));
    // ACE Book.ActOnUse has no extra guest check after ordinary item use.
    assert!(mounted_access(&home, outsider, 8, None));
    home.state.allegiance_monarch = Some(guest.actor);
    assert!(mounted_access(&home, outsider, 64, Some(guest.actor)));
    assert!(!mounted_access(&home, outsider, 64, Some(OWNER.actor)));
    home.state.open = true;
    assert!(mounted_access(&home, outsider, 64, None));
    assert!(!CHEST.permits(&home, outsider));
    home.state.owner = None;
    assert!(!mounted_access(&home, outsider, 8, None));
    assert!(!mounted_access(&home, outsider, 64, None));
}
