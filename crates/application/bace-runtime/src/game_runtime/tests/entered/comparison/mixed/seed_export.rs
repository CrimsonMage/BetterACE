//! Export one validated stock-adjacent seat per synthetic combat role.
use super::plan::{CombatSeat, EncounterAnchor, EncounterPlan, combat_roles};
use crate::game_runtime::tests::entered::{fixture, mixed_load::layout::CombatLayout};
use std::{fs::OpenOptions, io::Write, path::PathBuf};

#[tokio::test]
#[ignore = "requires approved DATs and accepted content to prepare private standalone test seats"]
async fn export_standalone_encounter_plan() {
    let players = super::comparison_count();
    assert!((101..=1_000).contains(&players));
    let output = PathBuf::from(
        std::env::var_os("BACE_COMPARE_ENCOUNTER_PLAN").expect("private encounter plan output"),
    );
    let fixture = Box::pin(fixture()).await;
    let assets = fixture.runtime.bootstrap.assets.clone();
    let pack = fixture.runtime.bootstrap.pack.generation.clone();
    let avatar = fixture.runtime.sessions[&fixture.key]
        .loading
        .as_ref()
        .expect("authenticated synthetic avatar")
        .loaded
        .player
        .player
        .entity
        .state
        .clone();
    let layout =
        tokio::task::spawn_blocking(move || CombatLayout::prepare(&assets, &pack, &avatar))
            .await
            .expect("encounter plan worker")
            .expect("accepted native Academy layout");
    let groups = std::env::var("BACE_COMPARE_GROUPED").as_deref() == Ok("1");
    let grouped = groups.then(|| layout.group_seats());
    let seats = (0..combat_roles(players, groups))
        .map(|ordinal| {
            let (position, encounter) = match &grouped {
                Some(positions) => positions.get(ordinal).cloned(),
                None => layout.seat(ordinal),
            }
            .expect("one validated seat for each combat role");
            CombatSeat {
                index: ordinal * 4,
                position,
                anchor: EncounterAnchor {
                    authored: encounter.authored.0,
                    cell: encounter.cell,
                    origin: encounter.origin,
                },
            }
        })
        .collect();
    let plan = EncounterPlan {
        version: if groups { 2 } else { 1 },
        players,
        seats,
    };
    plan.validate(players).expect("valid accepted encounters");
    fixture.shutdown().await;
    let encoded = toml::to_string(&plan).expect("encode synthetic encounter plan");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output)
        .and_then(|mut file| file.write_all(encoded.as_bytes()))
        .expect("write new standalone encounter plan");
}
