use super::*;
use bace_gameplay_api::{NpcOperation, NpcRewardKind};
use bace_magic::{EnchantmentEntry, EnchantmentMetadata, EnchantmentRegistry};
use bace_runtime::npc_persistence::{NpcCheckpointBinding, NpcVitaeStageInput, freeze_vitae_stage};
use bace_simulation::{NpcProposal, NpcVitaeTicket};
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

#[test]
fn vitae_stage_checks_before_state_and_freezes_applied_registry_with_counters() {
    let mut player = saved();
    let props = &mut player.player.entity.state.properties;
    props.ints[0].value = 50;
    props.ints.extend([
        Property {
            id: 129,
            value: 199,
        },
        Property { id: 139, value: 15 },
    ]);
    props.ints.sort_by_key(|p| p.id);
    let actor = EntityId(0x50000001);
    let mut live = EnchantmentRegistry::new(4).unwrap();
    for (kind, level, prior_level, pool, value) in [
        (NpcRewardKind::Vitae, Some(50), 15, 199, Some(0.95)),
        (NpcRewardKind::RemoveVitae, None, 50, 0, None),
    ] {
        let proposal = NpcProposal {
            ticket: 3,
            context: bace_gameplay_api::NpcContext {
                source: EntityId(0x80000002),
                target: Some(actor),
                operation: 1,
            },
            effect: NpcEffect::Service(NpcOperation::Reward {
                kind,
                amount: 5,
                stat: None,
                percent: 0.,
                minimum: 0,
                maximum: 0,
            }),
        };
        let ticket = NpcVitaeTicket {
            npc: proposal.clone(),
            actor,
            before_revision: player.player.entity.mutation_revision,
            after_revision: player.player.entity.mutation_revision + 1,
            previous_level: prior_level,
            previous_pool: pool,
            penalty_level: level,
            before_enchantments: live.entries().to_vec(),
            registry: live
                .propose_vitae(actor.0, Some(&template()), value, None)
                .unwrap(),
        };
        let freeze = |ticket: &NpcVitaeTicket| {
            freeze_vitae_stage(NpcVitaeStageInput {
                binding: NpcCheckpointBinding {
                    source_version: 0,
                    source_template: 100,
                    invocation: [1; 16],
                    source: 0x80000002,
                    program_hash: [2; 32],
                    content_generation: [3; 32],
                },
                world_epoch: 7,
                workflow_version: 0,
                ticket,
                committed_checkpoint: service_checkpoint(proposal.clone()),
                player: &player,
                player_version: 4,
                lease: bace_persistence::CharacterLease {
                    character_id: actor.0,
                    epoch: 3,
                    state: bace_persistence::OwnershipState::Online,
                },
            })
        };
        let mut stale = ticket.clone();
        stale.previous_pool += 1;
        assert!(freeze(&stale).is_err());
        let pending = freeze(&ticket).unwrap();
        player = PlayerSaveV6::decode(&pending.operation().inventory.snapshots[0].bytes).unwrap();
        let scalar = |id| {
            player
                .player
                .entity
                .state
                .properties
                .ints
                .iter()
                .find(|p| p.id == id)
                .unwrap()
                .value
        };
        assert_eq!((scalar(139), scalar(129), scalar(9999)), (50, 0, 73));
        assert_eq!(
            player.player.entity.mutation_revision,
            ticket.after_revision
        );
        assert_eq!(
            player
                .enchantments
                .first()
                .map(|v| (v.spell_id, v.layer_id, v.stat_mod_value)),
            value.map(|v| (666, 1, v))
        );
        live.adopt_vitae(ticket.registry).unwrap();
    }
}
