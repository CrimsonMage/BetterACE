use crate::kernel::magic_components_fixture as common;
use crate::{CharacterRegistrationError, Kernel};
use bace_entity::EntityVital;
use bace_gameplay_api::{CharacterBinding, SessionId};
use bace_geometry::Vec3;
use bace_types::{AccountId, CellId, EntityId};
fn legacy_kernel() -> Kernel {
    let mut kernel = common::component_kernel(16);
    common::register_component_caster(&mut kernel);
    // Remove the unrelated casting supplement so the narrow transfer test can
    // only pass by preserving the accepted world state being exercised.
    kernel.magic.take_actor_recovery(EntityId(1), 0.0).unwrap();
    kernel.recovery_revisions.remove(&EntityId(1));
    kernel
}
fn binding() -> CharacterBinding {
    CharacterBinding {
        actor: EntityId(1),
        account: AccountId(1),
        session: SessionId(7),
    }
}
#[test]
fn between_tick_vital_change_requires_complete_transfer_without_losing_the_owner() {
    let mut k = legacy_kernel();
    k.world
        .apply_vital_batch(
            &[bace_entity::VitalMutation {
                actor: EntityId(1),
                vital: EntityVital::Mana,
                before: 100,
                after: 90,
            }],
            None,
        )
        .unwrap();
    assert_eq!(k.player_world_dirty_since(EntityId(1)), None);
    assert!(matches!(
        k.take_character(binding()),
        Err(CharacterRegistrationError::CompleteStateRequired)
    ));
    assert!(k.has_characters());
    let state = k.take_player_state(binding()).unwrap();
    assert_eq!(state.world.unwrap().vitals[2].unwrap().current, 90);
    assert_eq!(state.character.progression.revision(), 1);
}
#[test]
fn between_tick_teleport_cannot_escape_through_character_only_transfer() {
    let mut k = legacy_kernel();
    k.world
        .teleport(EntityId(1), CellId(1), Vec3::new(2.0, 0.0, 0.5))
        .unwrap();
    assert_eq!(k.player_world_dirty_since(EntityId(1)), None);
    assert!(matches!(
        k.take_character_with_rare(binding()),
        Err(CharacterRegistrationError::CompleteStateRequired)
    ));
    assert_eq!(
        k.take_player_state(binding())
            .unwrap()
            .world
            .unwrap()
            .position
            .x,
        2.0
    );
}

#[test]
fn capture_synchronizes_only_its_players_world_revision() {
    use bace_character::{CharacterProgression, ProgressionTables, RankTable, TraitProgress};
    use bace_gameplay_api::{AttributeId, ProgressionTarget, SkillAdvancement};

    let mut k = legacy_kernel();
    let first = binding();
    let second = CharacterBinding {
        actor: EntityId(2),
        account: AccountId(2),
        session: SessionId(8),
    };
    let ranks = RankTable::new(&[0, 10, 100]).unwrap();
    let progression = CharacterProgression::new(
        &[TraitProgress {
            target: ProgressionTarget::Attribute(AttributeId::Strength),
            experience_spent: 0,
            advancement: SkillAdvancement::Inactive,
        }],
        std::sync::Arc::new(ProgressionTables {
            attributes: ranks.clone(),
            vitals: ranks.clone(),
            trained_skills: ranks.clone(),
            specialized_skills: ranks,
        }),
        100,
        0,
    )
    .unwrap();
    k.register_character(second, progression).unwrap();
    k.world
        .apply_vital_batch(
            &[(first.actor, 95), (second.actor, 90)].map(|(actor, after)| {
                bace_entity::VitalMutation {
                    actor,
                    vital: EntityVital::Mana,
                    before: 100,
                    after,
                }
            }),
            None,
        )
        .unwrap();

    let first_snapshot = k.read_player_snapshot(first).unwrap();
    assert_eq!(first_snapshot.world().vitals[2].unwrap().current, 95);
    assert_eq!(first_snapshot.character().progression().revision(), 1);
    assert!(k.player_world_dirty_since(second.actor).is_none());
    assert_eq!(k.characters.get(second.actor).unwrap().revision(), 0);

    k.step().unwrap();
    assert!(k.player_world_dirty_since(second.actor).is_some());
    let second_snapshot = k.read_player_snapshot(second).unwrap();
    assert_eq!(second_snapshot.world().vitals[2].unwrap().current, 90);
    assert_eq!(second_snapshot.character().progression().revision(), 1);
}
