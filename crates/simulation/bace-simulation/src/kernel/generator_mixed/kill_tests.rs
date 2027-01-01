use super::*;
use crate::GeneratorWorldEvent;
use bace_gameplay_api::GeneratorLifecycleEffect;

#[test]
fn kill_member_retires_only_after_generated_death_receipt_and_event_capacity() {
    let (mut kernel, key, shape) = setup();
    let receipt = kernel
        .admit_generated_mixed_trees(key, vec![npc(100), item(101, shape), npc(102)])
        .unwrap();
    kernel.generators.events.clear();
    // A generator can be gone before its cleanup deaths are committed.
    kernel.generators.machines.remove(&key.generator.entity);
    let kill = |entity| GeneratorLifecycleEffect::KillMember {
        generator: key.generator,
        member: GeneratorSpawnMember {
            entity,
            contribution: 1,
        },
    };
    let victim = receipt.roots[0];
    let item = receipt.roots[1];
    kernel.generators.effects.extend([kill(victim), kill(item)]);
    kernel.process_generator_lifecycle().unwrap();
    assert_eq!(
        kernel.take_generator_event(),
        Some(GeneratorWorldEvent::Lifecycle(kill(item)))
    );
    assert!(kernel.take_generator_event().is_none());
    assert_eq!(kernel.generators.pending_kills.len(), 1);
    assert_eq!(kernel.population.pending(), 1);

    // A second cleanup must not start another corpse operation for this actor.
    kernel.generators.effects.push_back(kill(victim));
    kernel.process_generator_lifecycle().unwrap();
    assert!(kernel.take_generator_event().is_none());
    assert_eq!(kernel.population.pending(), 1);
    let tick = kernel.tick + 2;
    kernel.population.maintain(&mut kernel.world, tick);
    let proposal = kernel.population.take_proposal().unwrap();
    assert_eq!(proposal.victim, victim);
    assert!(!proposal.no_corpse);
    kernel
        .population
        .committed(
            proposal.operation,
            EntityId(0x8000_0100),
            &[],
            &[],
            &mut kernel.world,
            tick,
        )
        .unwrap();
    kernel.generators.events.resize(
        kernel.generators.capacity,
        GeneratorWorldEvent::Lifecycle(kill(item)),
    );
    kernel.step_generators().unwrap();
    assert_eq!(kernel.population.generated_death().unwrap().actor, victim);
    assert_eq!(kernel.generators.pending_kills.len(), 1);
    kernel.generators.events.clear();
    kernel.step_generators().unwrap();
    assert_eq!(
        kernel.take_generator_event(),
        Some(GeneratorWorldEvent::Lifecycle(kill(victim)))
    );
    assert!(kernel.generators.pending_kills.is_empty());
    assert!(kernel.population.generated_death().is_none());
    kernel.step_generators().unwrap();
    assert!(kernel.take_generator_event().is_none());
}
