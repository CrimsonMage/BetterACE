//! Chest.CheckUseRequirements / EmoteManager.OnQuest, ACE 47edade3.
//! WCID 22566 shares a 72000 second clock across placements.
use super::*;
use bace_gameplay_api::{DoorChange as D, DoorRejection};
use bace_quests::{QuestDefinition, QuestProgress, QuestRegistry};

const NAME: &str = "ChestQuestLockedExtreme";
const EPOCH: u32 = 1000;
fn prepared(max: i32) -> (Kernel, EntityId, ActionContext) {
    let (mut k, chest, actor, _) = chest_with_quest(Some(NAME));
    let user = chest_visitor(&mut k, actor);
    k.configure_npc_services_with_quests(
        Arc::new(bace_random::RandomRoot::new([4; 32], 1).unwrap()),
        EPOCH,
        vec![(NAME.into(), QuestDefinition::new(NAME, 72000, max))],
    )
    .unwrap();
    k.register_quest_registry(actor, QuestRegistry::new(8).unwrap())
        .unwrap();
    (k, chest, user)
}

fn visit(k: &mut Kernel, user: &mut ActionContext, chest: EntityId) -> Result<D, DoorRejection> {
    k.use_chest(*user, chest, false);
    user.sequence += 1;
    k.take_door_outcome().unwrap().result
}

#[test]
fn chest_quest_unlock_close_priority_and_exact_reopen_time() {
    let (mut k, chest, mut user) = prepared(-1);
    let mut other = chest_visitor(&mut k, EntityId(206));
    k.register_quest_registry(other.actor, QuestRegistry::new(8).unwrap())
        .unwrap();
    let before = k.characters.get(user.actor).unwrap().revision();
    assert_eq!(
        visit(&mut k, &mut user, chest),
        Ok(D::Locked { door: chest })
    );
    assert!(k.chests.reserve_unlock(chest, 5));
    k.chests.finish_unlock(chest, 5, Some(user.actor), k.tick);
    assert_eq!(visit(&mut k, &mut other, chest), Ok(D::ChestInUse));
    assert_eq!(k.npc_quest(user.actor, NAME), None);
    assert_eq!(k.npc_quest(other.actor, NAME), None);
    let open = D::ChestView {
        chest,
        open: true,
        quest_stamped: true,
        close_only: false,
    };
    let close = D::ChestView {
        chest,
        open: false,
        quest_stamped: false,
        close_only: false,
    };
    assert_eq!(visit(&mut k, &mut user, chest), Ok(open));
    assert_eq!(k.characters.get(user.actor).unwrap().revision(), before + 1);
    assert_eq!(visit(&mut k, &mut user, chest), Ok(close));
    assert_eq!(
        visit(&mut k, &mut user, chest),
        Ok(D::ChestQuestWait { seconds: 72000 })
    );
    assert_eq!(visit(&mut k, &mut other, chest), Ok(open));
    assert_eq!(k.npc_quest(other.actor, NAME).unwrap().completions, 1);
    assert_eq!(visit(&mut k, &mut other, chest), Ok(close));
    k.tick = 72000 * 30 - 1;
    k.poll_chests();
    assert!(k.chests.lock_state(chest).unwrap().locked);
    assert!(k.chests.reserve_unlock(chest, 6));
    k.chests.finish_unlock(chest, 6, Some(user.actor), k.tick);
    let generation = k.inventory.container(chest).unwrap().generation;
    assert_eq!(
        visit(&mut k, &mut user, chest),
        Ok(D::ChestQuestWait { seconds: 1 })
    );
    assert!(!k.chests.lock_state(chest).unwrap().open);
    assert_eq!(k.inventory.container(chest).unwrap().generation, generation);
    assert_eq!(k.characters.get(user.actor).unwrap().revision(), before + 1);
    let previous = k.npcs.chest_quest_rows(user.actor);
    k.tick += 1;
    assert_eq!(visit(&mut k, &mut user, chest), Ok(open));
    assert_eq!(
        previous,
        [(
            Arc::from("CHESTQUESTLOCKEDEXTREME"),
            QuestProgress {
                last_completed_seconds: EPOCH,
                completions: 1
            }
        )]
    );
    assert_eq!(
        k.npcs.chest_quest_rows(user.actor),
        [(
            Arc::from("CHESTQUESTLOCKEDEXTREME"),
            QuestProgress {
                last_completed_seconds: EPOCH + 72000,
                completions: 2
            }
        )]
    );
    assert_eq!(k.characters.get(user.actor).unwrap().revision(), before + 2);
}

#[test]
fn chest_quest_maximum_and_missing_definition_fail_without_mutation() {
    let (mut k, chest, mut user) = prepared(1);
    assert!(k.chests.reserve_unlock(chest, 5));
    k.chests.finish_unlock(chest, 5, Some(user.actor), k.tick);
    assert!(matches!(
        visit(&mut k, &mut user, chest),
        Ok(D::ChestView { open: true, .. })
    ));
    assert!(matches!(
        visit(&mut k, &mut user, chest),
        Ok(D::ChestView { open: false, .. })
    ));
    let before = k.characters.get(user.actor).unwrap().revision();
    assert_eq!(visit(&mut k, &mut user, chest), Ok(D::ChestQuestLimit));
    assert_eq!(k.characters.get(user.actor).unwrap().revision(), before);
    assert_eq!(k.npc_quest(user.actor, NAME).unwrap().completions, 1);
    k.npcs.remove_player_quests(user.actor);
    assert!(k.npcs.chest_quest_rows(user.actor).is_empty());

    let (mut k, chest, actor, _) = chest_with_quest(Some(NAME));
    let mut user = chest_visitor(&mut k, actor);
    k.configure_npc_services_without_catalogs(
        Arc::new(bace_random::RandomRoot::new([4; 32], 1).unwrap()),
        EPOCH,
    )
    .unwrap();
    k.register_quest_registry(actor, QuestRegistry::new(8).unwrap())
        .unwrap();
    assert!(k.chests.reserve_unlock(chest, 6));
    k.chests.finish_unlock(chest, 6, Some(actor), k.tick);
    let before = k.characters.get(actor).unwrap().revision();
    assert_eq!(
        visit(&mut k, &mut user, chest),
        Err(DoorRejection::InvalidState)
    );
    assert_eq!(k.characters.get(actor).unwrap().revision(), before);
    assert!(k.npc_quest(actor, NAME).is_none());
    assert!(!k.chests.lock_state(chest).unwrap().open);
}

#[test]
fn chest_quest_detach_rejects_old_revision_and_keeps_the_final_stamp() {
    let (mut k, chest, mut user) = prepared(-1);
    let binding = CharacterBinding {
        actor: user.actor,
        account: user.account,
        session: user.session,
    };
    let previous = k.read_player_snapshot(binding).unwrap();
    assert!(previous.chest_quests().is_empty());
    assert!(k.chests.reserve_unlock(chest, 8));
    k.chests.finish_unlock(chest, 8, Some(user.actor), k.tick);
    assert!(matches!(
        visit(&mut k, &mut user, chest),
        Ok(D::ChestView { open: true, .. })
    ));
    assert!(matches!(
        visit(&mut k, &mut user, chest),
        Ok(D::ChestView { open: false, .. })
    ));
    let mut request = crate::PlayerDetachRequest {
        correlation: 1,
        binding,
        expected_revision: previous.character().progression().revision(),
        capture_final: false,
        expected_items: vec![],
    };
    assert!(matches!(
        k.detach_player(&request),
        Err(crate::CharacterRegistrationError::DurabilityPending)
    ));
    let current = k.read_player_snapshot(binding).unwrap();
    assert_eq!(
        current.character().progression().revision(),
        request.expected_revision + 1
    );
    assert_eq!(current.chest_quests().len(), 1);
    request.capture_final = true;
    let detached = k.detach_player(&request).unwrap();
    assert_eq!(detached.snapshot.chest_quests(), current.chest_quests());
    assert_eq!(
        detached.snapshot.chest_quests()[0].1,
        QuestProgress {
            completions: 1,
            last_completed_seconds: EPOCH
        }
    );
    assert!(k.npcs.chest_quest_rows(user.actor).is_empty());
}

#[test]
fn chest_quest_captures_follow_later_script_stamps_and_erasures() {
    use bace_quests::QuestMutation;
    let (mut k, chest, mut user) = prepared(-1);
    assert!(k.chests.reserve_unlock(chest, 10));
    k.chests.finish_unlock(chest, 10, Some(user.actor), k.tick);
    assert!(matches!(
        visit(&mut k, &mut user, chest),
        Ok(D::ChestView { open: true, .. })
    ));
    let initial = k.npcs.chest_quest_rows(user.actor);
    for mutation in [QuestMutation::Stamp, QuestMutation::Erase] {
        let quests = k.npcs.ceremony_quests(user.actor).unwrap();
        let change = quests.propose(NAME, mutation, None, EPOCH + 15).unwrap();
        let expected = change.after;
        // Exercise the same quest owner as a committed item script.
        k.npcs
            .validate_item_quests(user.actor, std::slice::from_ref(&change))
            .unwrap();
        k.npcs.adopt_item_quests(user.actor, vec![change]);
        let captured = k.npcs.chest_quest_rows(user.actor);
        assert_eq!(captured.first().map(|(_, progress)| *progress), expected);
        assert_eq!(
            initial[0].1,
            QuestProgress {
                completions: 1,
                last_completed_seconds: EPOCH
            }
        );
    }
    assert!(k.npcs.chest_quest_rows(user.actor).is_empty());
}
