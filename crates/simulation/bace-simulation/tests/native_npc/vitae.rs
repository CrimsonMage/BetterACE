use super::*;
use bace_magic::{EnchantmentEntry, EnchantmentMetadata};
use bace_simulation::PlayerDeathState;
pub(super) fn template() -> EnchantmentEntry {
    EnchantmentEntry {
        spell: 666,
        caster: 1,
        school: bace_magic::MagicSchool::Life,
        spec: bace_magic::EnchantmentSpec {
            category: 204,
            power: 0,
            duration: -1.0,
            layer: 1,
            stat_type: 0,
            stat_key: 0,
            value: 0.95,
            beneficial: false,
            set_id: None,
        },
        start_time: 0.0,
        is_set_spell: false,
        is_level8_aura: false,
        metadata: EnchantmentMetadata::default(),
    }
}

// Pinned Player_Death.InflictVitaePenalty delegates to UpdateVitae regardless of
// row amount. EnchantmentManager.GetMinVitae clamps the level-1 floor to 99%.
#[test]
fn inflict_then_remove_vitae_is_a_durable_reward_without_a_death() {
    let mut k = xp_kernel_with_credit(1., 1., None, 0);
    let player = EntityId(1);
    k.register_player_death_state(
        player,
        PlayerDeathState {
            death_level: 8,
            vitae_pool: 42,
            num_deaths: 7,
            ..Default::default()
        },
    )
    .unwrap();
    k.register_vitae_template(template()).unwrap();
    install(
        &mut k,
        vec![set(
            7,
            None,
            vec![
                EmoteAction {
                    r#type: 48,
                    amount: Some(0),
                    ..Default::default()
                },
                EmoteAction {
                    r#type: 90,
                    ..Default::default()
                },
                EmoteAction {
                    r#type: 90,
                    ..Default::default()
                },
            ],
        )],
    );
    k.step().unwrap();
    let inflict = k.take_npc_proposal().unwrap();
    let ticket = k.prepare_npc_vitae(&inflict).unwrap();
    assert_eq!(ticket.penalty_level, Some(1));
    assert_eq!(ticket.registry.entry().unwrap().spec.value, 0.99);
    assert!(k.magic_registry(player).unwrap().entries().is_empty());
    assert_eq!(k.player_death_state(player).unwrap().vitae_pool, 42);
    assert!(
        k.complete_npc_service(
            &inflict,
            bace_gameplay_api::NpcCompletion::Applied { post_delay: 0. }
        )
        .is_err()
    );
    let mut wrong = (*ticket).clone();
    wrong.penalty_level = Some(275);
    assert!(k.confirm_npc_vitae_committed(&wrong).is_err());
    assert!(k.reject_npc_vitae(&wrong).is_err());
    k.reject_npc_vitae(&ticket).unwrap();
    assert!(k.magic_registry(player).unwrap().entries().is_empty());
    let ticket = k.prepare_npc_vitae(&inflict).unwrap();
    k.confirm_npc_vitae_committed(&ticket).unwrap();
    assert!(k.confirm_npc_vitae_committed(&ticket).is_err());
    let death = k.player_death_state(player).unwrap();
    assert_eq!(
        (death.death_level, death.vitae_pool, death.num_deaths),
        (1, 0, 7)
    );
    assert_eq!(
        k.magic_registry(player).unwrap().entries()[0].spec.value,
        0.99
    );
    assert_eq!(
        k.character(player).unwrap().revision(),
        ticket.after_revision
    );
    for changed in [true, false] {
        k.step().unwrap();
        let remove = k.take_npc_proposal().unwrap();
        let ticket = k.prepare_npc_vitae(&remove).unwrap();
        assert_eq!(ticket.penalty_level, None);
        assert_eq!(ticket.after_revision != ticket.before_revision, changed);
        k.confirm_npc_vitae_committed(&ticket).unwrap();
        assert!(k.magic_registry(player).unwrap().entries().is_empty());
        assert_eq!(k.player_death_state(player).unwrap().num_deaths, 7);
        assert_eq!(
            k.character(player).unwrap().revision(),
            ticket.after_revision
        );
    }
}
