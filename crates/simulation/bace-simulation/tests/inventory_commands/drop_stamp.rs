//! A competing NPC StampQuest must not observe or overwrite a proposed Drop stamp.
use super::*;
use bace_content::{Emote, EmoteAction, WeenieV1};
use bace_emotes::{ItemQuestProgram, NativeLimits, NativeProgram, NativeTrigger};
const QUEST: &str = "MemoryGameDroppedAxe";
const ACTOR: EntityId = EntityId(1);

fn action(category: i32) -> Emote {
    Emote {
        category,
        probability: 1.0,
        actions: vec![EmoteAction {
            r#type: 22,
            message: Some(QUEST.into()),
            ..Default::default()
        }],
        ..Default::default()
    }
}
fn stamped_drop() -> (Kernel, InventoryOperation) {
    let mut k = fixture();
    k.register_quest_registry(ACTOR, bace_quests::QuestRegistry::new(32).unwrap())
        .unwrap();
    k.configure_npc_services_with_quests(
        Arc::new(bace_random::RandomRoot::new([7; 32], 1).unwrap()),
        1000,
        vec![(
            QUEST.into(),
            bace_quests::QuestDefinition::new(QUEST, 72000, -1),
        )],
    )
    .unwrap();
    let mut source = WeenieV1 {
        schema_version: 1,
        weenie_id: 500,
        class_name: "memorygameaxe".into(),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    };
    source.properties.emotes = vec![action(11)];
    let stamp = ItemQuestProgram::prepare(&source, bace_emotes::ItemTrigger::Drop).unwrap();
    let operation = start_live_drop(&mut k, Some(stamp));
    assert!(operation.item_quests.is_some());
    assert_eq!(k.npc_quest(ACTOR, QUEST), None);
    (k, operation)
}

fn resolve(
    k: &mut Kernel,
    kind: InventoryCommandKind,
) -> Result<InventoryDecision, bace_gameplay_api::InventoryRejection> {
    k.try_enqueue(Command::Inventory(Box::new(InventoryCommand {
        correlation: 7,
        kind,
    })))
    .ok()
    .unwrap();
    k.step().unwrap();
    k.take_inventory_outcome().unwrap().result
}

#[test]
fn rejected_drop_and_mismatched_receipts_leave_the_quest_and_item_unchanged() {
    let (mut k, op) = stamped_drop();
    let mut bad = receipt(&op);
    bad.revisions[0].1 += 1;
    assert!(resolve(&mut k, InventoryCommandKind::Commit(bad)).is_err());
    assert!(matches!(
        resolve(
            &mut k,
            InventoryCommandKind::Reject {
                operation: op.ticket.operation
            }
        ),
        Ok(InventoryDecision::Rejected { .. })
    ));
    assert_eq!(k.character(ACTOR).unwrap().revision(), op.actor_revision);
    assert_eq!(k.npc_quest(ACTOR, QUEST), None);
    assert!(!k.world().contains_identity(SOURCE));
    assert!(matches!(
        k.inventory_item(SOURCE).unwrap().place,
        ItemPlace::Contained { .. }
    ));
}

#[test]
fn drop_excludes_concurrent_npc_stamp_until_the_exact_joint_receipt() {
    let (mut k, op) = stamped_drop();
    let npc = EntityId(2);
    let program = NativeProgram::prepare(vec![action(7)], NativeLimits::default()).unwrap();
    k.register_native_npc(npc, Arc::new(program), 3.0).unwrap();
    k.start_npc_emote(
        npc,
        Some(ACTOR),
        NativeTrigger {
            category: 7,
            ..Default::default()
        },
        [9; 16],
        1,
        false,
    )
    .unwrap();
    k.step().unwrap();
    assert!(k.take_npc_proposal().is_none());
    assert_eq!(k.npc_quest(ACTOR, QUEST), None);
    assert_eq!(k.character(ACTOR).unwrap().revision(), op.actor_revision);
    commit(&mut k, &op, 8);
    assert_eq!(k.npc_quest(ACTOR, QUEST).unwrap().completions, 1);
    assert_eq!(
        k.character(ACTOR).unwrap().revision(),
        op.actor_revision + 1
    );
    assert!(k.world().contains_identity(SOURCE));
    assert!(resolve(&mut k, InventoryCommandKind::Commit(receipt(&op))).is_err());
    assert_eq!(k.npc_quest(ACTOR, QUEST).unwrap().completions, 1);
    let resumed = k
        .take_npc_proposal()
        .expect("NPC retries after inventory releases the actor");
    let bace_simulation::NpcEffect::Quest {
        change,
        aggregate: Some(fence),
        ..
    } = &resumed.effect
    else {
        panic!("resumed stamp");
    };
    assert_eq!(change.before.unwrap().completions, 1);
    assert_eq!(fence.before_revision, op.actor_revision + 1);
    k.confirm_npc_committed(&resumed).unwrap();
    assert_eq!(k.npc_quest(ACTOR, QUEST).unwrap().completions, 2);
}

#[test]
fn rejected_or_changed_drop_receipt_cannot_publish_a_timed_item_spell() {
    let mut source = WeenieV1 {
        schema_version: 1,
        weenie_id: 500,
        class_name: "sword".into(),
        weenie_type: 1,
        last_modified: None,
        properties: Default::default(),
    };
    source.properties.strings.push(bace_content::Property {
        id: 1,
        value: "Sword".into(),
    });
    let mut drop = action(11);
    drop.actions[0].r#type = 8;
    drop.actions.push(EmoteAction {
        r#type: 67,
        message: Some("branch".into()),
        ..Default::default()
    });
    let branch = Emote {
        category: 32,
        probability: 1.,
        quest: Some("branch".into()),
        actions: vec![EmoteAction {
            r#type: 19,
            spell_id: Some(2150),
            ..Default::default()
        }],
        ..Default::default()
    };
    source.properties.emotes = vec![drop, branch];
    let speech =
        bace_emotes::ItemSpeech::select(&source, bace_emotes::ItemTrigger::Drop, 0., 0.).unwrap();
    let cast = bace_simulation::PreparedGeneratorEnchantment {
        target: ACTOR,
        entry: bace_magic::EnchantmentEntry {
            spell: 2150,
            caster: SOURCE.0,
            school: bace_magic::MagicSchool::Life,
            spec: bace_magic::EnchantmentSpec {
                category: 1,
                power: 1,
                duration: 30.,
                layer: 0,
                stat_type: 0,
                stat_key: 0,
                value: 1.,
                beneficial: true,
                set_id: None,
            },
            start_time: 0.,
            is_set_spell: false,
            is_level8_aura: false,
            metadata: Default::default(),
        },
    };
    let mut k = fixture();
    assert!(k.magic_registry(ACTOR).unwrap().entries().is_empty());
    let op = start_live_drop_effect(&mut k, None, Some((speech, Some(cast))));
    assert!(op.speech.as_ref().unwrap().registry.is_some());
    let mut bad = receipt(&op);
    bad.revisions[0].1 += 1;
    assert!(resolve(&mut k, InventoryCommandKind::Commit(bad)).is_err());
    assert!(k.magic_registry(ACTOR).unwrap().entries().is_empty());
    resolve(
        &mut k,
        InventoryCommandKind::Reject {
            operation: op.ticket.operation,
        },
    )
    .unwrap();
    assert_eq!(k.character(ACTOR).unwrap().revision(), op.actor_revision);
    assert!(k.magic_registry(ACTOR).unwrap().entries().is_empty());
    assert!(!k.world().contains_identity(SOURCE));
}
