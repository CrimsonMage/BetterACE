//! Pinned ACE 47edade3 DeveloperCommands.HandleDebugTeleportXYZ,
//! HandleTeleDungeonBlock and HandleTeleDungeonName. Both command routes
//! must reach the same admitted, durable Holtburg pose as @teleloc.
use super::super::tests::staff_holtburg;
use bace_admin::{StaffOperation, TeleportOperation};
use bace_auth::{AccessLevel, CharacterPrivileges, StaffPrincipal};

const XYZ: &str = "@telexyz 2847146009 84 7.1 94 0 0 -0.078459 0.996917";
const DUNGEON: &str = "@teledungeon 0xA9B40019";

fn travel(line: &str) -> TeleportOperation {
    let principal = StaffPrincipal {
        account_access: AccessLevel::Developer,
        character: CharacterPrivileges::from_account(AccessLevel::Developer),
        in_world: true,
    };
    let command =
        bace_admin::authorize_command(bace_admin::parse_command(line).unwrap(), Some(principal))
            .unwrap();
    let Some(StaffOperation::Teleport(op)) = bace_admin::prepare_staff_operation(&command).unwrap()
    else {
        panic!("expected developer teleport");
    };
    op
}

#[test]
fn developer_travel_preserves_decimal_xyz_and_dungeon_block_or_name() {
    let TeleportOperation::Location(position) = travel(XYZ) else {
        panic!("expected a location");
    };
    assert_eq!(position.cell, 0xA9B4_0019);
    assert_eq!(position.origin, [84., 7.1, 94.]);
    assert_eq!(position.rotation, [0.996917, 0., 0., -0.078459]);
    for (line, name, block) in [
        (DUNGEON, "0xA9B40019", Some(0xA9B4)),
        ("@teledungeon A9B4", "A9B4", Some(0xA9B4)),
        ("@teledungeon Holtburg", "Holtburg", None),
        ("@teledungeon Old Dungeon", "Old Dungeon", None),
    ] {
        let TeleportOperation::Dungeon(query) = travel(line) else {
            panic!("expected a dungeon query");
        };
        assert_eq!(query, name);
        assert_eq!(super::block(&query), block);
    }
}

#[test]
#[ignore = "requires approved full native pack"]
fn developer_dungeon_queries_resolve_the_xyz_destination() {
    let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
    let generation = bace_storage_codec::load_manifest(&path, Default::default())
        .unwrap()
        .open(path.parent().unwrap(), Default::default())
        .unwrap();
    let TeleportOperation::Location(expected) = travel(XYZ) else {
        panic!("expected a location");
    };
    for line in [DUNGEON, "@teledungeon A9B4", "@teledungeon hOlTbUrG"] {
        let TeleportOperation::Dungeon(query) = travel(line) else {
            panic!("expected a dungeon query");
        };
        assert_eq!(super::resolve(&generation, true, &query).unwrap(), expected);
    }
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn developer_telexyz_places_decimal_cell_and_xyzw_orientation() {
    staff_holtburg(XYZ).await;
}

#[tokio::test]
#[ignore = "requires approved DATs and accepted full native pack"]
async fn developer_teledungeon_places_the_authored_portal_destination() {
    staff_holtburg(DUNGEON).await;
}

#[test]
fn ace_position_commands_use_the_source_prefixes_and_enum_slots() {
    use bace_gameplay_api::staff::StaffPositionKind::{Home, Save, TeleType};
    // AdminCommands.HandleSave and HandleHome inspect one character.
    // DeveloperCommands.HandleTeleType takes the first three characters.
    for (line, kind, slot) in [
        ("@save", Save, Some(4)),
        ("@home 0", Home, Some(4)),
        ("@home", Home, Some(4)),
        ("@save 12", Save, Some(17)),
        ("@home 9 more", Home, Some(25)),
        ("@save -1", Save, None),
        ("@home á", Home, None),
        ("@teletype 0179", TeleType, Some(17)),
        ("@teletype 27", TeleType, Some(27)),
    ] {
        assert_eq!(travel(line), TeleportOperation::Position(kind, slot));
    }
}
