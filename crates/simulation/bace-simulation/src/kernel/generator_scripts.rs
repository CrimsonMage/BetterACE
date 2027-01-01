//! Cold script definitions cross the same owner boundary as the bodies that use
//! them. No actor can tick between the spawn and exact dormant registration.
use super::*;
use crate::{
    GeneratorAction, GeneratorCommand, GeneratorCommandOutcome, GeneratorServiceError as G,
    PreparedNpcScriptSource,
};
impl Kernel {
    pub(super) fn admit_generator_script_batch(
        &mut self,
        correlation: u64,
        sources: Vec<(EntityId, PreparedNpcScriptSource)>,
        action: GeneratorAction,
    ) -> GeneratorCommandOutcome {
        let reject = |error| GeneratorCommandOutcome {
            correlation,
            result: Err(error),
            admission: None,
            request: None,
        };
        let Some(key) = action.spawn_key() else {
            return reject(G::Invalid);
        };
        let Some(request) = self
            .generators
            .requests
            .get(&key)
            .filter(|_| self.generators.submitted.contains(&key))
        else {
            return reject(G::Stale);
        };
        if sources.iter().any(|(id, _)| !request.entities.contains(id)) {
            return reject(G::Invalid);
        }
        let mut bodies = std::collections::BTreeMap::new();
        let mut scripts: std::collections::BTreeMap<_, _> = sources
            .iter()
            .map(|(id, source)| (*id, source.clone()))
            .collect();
        let mut add_embedded = |actor, embedded: Option<PreparedNpcScriptSource>| {
            if let Some(embedded) = embedded {
                if scripts
                    .get(&actor)
                    .is_some_and(|supplied| supplied.identity != embedded.identity)
                {
                    return false;
                }
                scripts.entry(actor).or_insert(embedded);
            }
            true
        };
        match &action {
            GeneratorAction::AdmitCreature { .. } => {
                let Some(&actor) = request.entities.first() else {
                    return reject(G::Invalid);
                };
                bodies.insert(actor, request.intent.profile.weenie_class_id);
                let embedded = self
                    .generators
                    .templates
                    .get(&(
                        key.generator.content_revision,
                        request.intent.profile.weenie_class_id,
                    ))
                    .and_then(|t| t.script.clone());
                if !add_embedded(actor, embedded) {
                    return reject(G::Stale);
                }
            }
            GeneratorAction::AdmitMixedTrees { roots, .. } => {
                for root in roots {
                    let (template, embedded) = match root {
                        crate::PreparedMixedGeneratorRoot::Creature { template, .. } => (
                            *template,
                            self.generators
                                .templates
                                .get(&(key.generator.content_revision, *template))
                                .and_then(|t| t.script.clone()),
                        ),
                        crate::PreparedMixedGeneratorRoot::Item { root, items, .. } => {
                            let Some(item) = items.iter().find(|i| i.id == *root) else {
                                return reject(G::Invalid);
                            };
                            (item.template, None)
                        }
                    };
                    bodies.insert(root.entity(), template);
                    if !add_embedded(root.entity(), embedded) {
                        return reject(G::Stale);
                    }
                }
            }
            GeneratorAction::AdmitItemTrees {
                items,
                shapes: Some(_),
                ..
            }
            | GeneratorAction::AdmitItems {
                items,
                shapes: Some(_),
                ..
            } => {
                // Tree admission checks that exactly the world items are roots.
                bodies.extend(
                    items
                        .iter()
                        .filter(|i| i.place == bace_inventory::ItemPlace::World)
                        .map(|i| (i.id, i.template)),
                );
            }
            _ => return reject(G::Invalid),
        }
        if sources
            .iter()
            .any(|(id, source)| bodies.get(id) != Some(&source.identity.template))
        {
            return reject(G::Invalid);
        }
        if self
            .preflight_npc_scripts(scripts.iter().map(|(id, source)| (*id, source)))
            .is_err()
        {
            return reject(G::Capacity);
        }
        let outcome = self.handle_generator_command(GeneratorCommand {
            correlation,
            action,
        });
        if outcome.result.is_ok() {
            let birth = crate::pve::GeneratedNpcOrigin {
                generator: key.generator.entity,
                incarnation: key.generator.incarnation,
                content_revision: key.generator.content_revision,
                profile: key.profile_id,
                child_incarnation: key.occurrence,
            };
            // A tree receipt can succeed while omitting failed placements.
            // Never bind a failed root's program to an unrelated live body.
            if let Some(receipt) = &outcome.admission {
                for id in &receipt.failed_roots {
                    bodies.remove(id);
                }
            }
            for (actor, source) in sources {
                if bodies.contains_key(&actor)
                    && self.world.body(actor).is_ok()
                    && self.npcs.bind_admitted(actor, source.identity).is_err()
                {
                    self.admit_npc_script(actor, source)
                        .expect("aggregate script capacity and identity preflight");
                    // ACE 47edade3 GeneratorProfile.Spawn:276–298 and
                    // WorldObject.EnterWorld:718–730 call OnGeneration on
                    // every successfully placed world root with a generator.
                    // Embedded creatures already armed it during staging.
                    if self.population.generated_origin(actor) == Some(birth)
                        || self
                            .inventory
                            .item(actor)
                            .is_some_and(|i| i.place == bace_inventory::ItemPlace::World)
                    {
                        self.npcs.queue_generation(actor);
                    }
                }
            }
        }
        outcome
    }
}
