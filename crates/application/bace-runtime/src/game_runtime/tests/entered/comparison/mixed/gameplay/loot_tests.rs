use super::*;
use bace_wire::ChatMessage;

fn opening() -> Gameplay {
    let mut bot = Gameplay::new(0, true, None);
    bot.loot = Loot::Opening {
        corpse: 12,
        denial: None,
        began: Instant::now(),
        late: false,
    };
    bot
}

fn event(bot: &mut Gameplay, target: u32, sequence: u32, event: GameEventType, payload: &[u8]) {
    let bytes = GameEventEnvelope {
        object_id: target,
        sequence,
        event,
        payload,
    }
    .encode(256)
    .unwrap();
    bot.observe(7, &bytes);
}

#[test]
fn only_the_same_actor_and_consecutive_error_then_use_done_count_as_denial() {
    let mut bot = opening();
    event(&mut bot, 7, 1, GameEventType::UseDone, &[0; 4]);
    event(
        &mut bot,
        6,
        2,
        GameEventType::WeenieError,
        &61u32.to_le_bytes(),
    );
    event(&mut bot, 7, 3, GameEventType::UseDone, &[0; 4]);
    event(
        &mut bot,
        7,
        4,
        GameEventType::WeenieError,
        &61u32.to_le_bytes(),
    );
    event(&mut bot, 7, 6, GameEventType::UseDone, &[0; 4]);
    assert_eq!(bot.stats.open_rejections, 0);
    event(
        &mut bot,
        7,
        7,
        GameEventType::WeenieError,
        &61u32.to_le_bytes(),
    );
    event(&mut bot, 7, 8, GameEventType::UseDone, &[0; 4]);
    assert_eq!(bot.stats.open_rejections, 1);
    assert_eq!(bot.stats.open_receipts, 0);
    assert!(matches!(bot.loot, Loot::Close { corpse: 12 }));
}

#[test]
fn corpse_specific_denial_needs_completion_and_cannot_inflate_loot_receipts() {
    let mut bot = opening();
    for (sequence, text) in [
        (1, "The door is already in use by someone else!"),
        (
            2,
            "You do not yet have the right to loot the Corpse of Sparring Golem.",
        ),
    ] {
        let bytes = ChatMessage::System { text, chat_type: 0 }.encode().unwrap();
        bot.observe(7, &bytes);
        assert_eq!(bot.stats.open_rejections, 0);
        event(&mut bot, 7, sequence, GameEventType::UseDone, &[0; 4]);
    }
    assert_eq!(bot.stats.open_rejections, 1);
    assert_eq!(bot.stats.open_receipts, 0);
}

#[test]
fn a_bare_completion_and_an_unrelated_container_do_not_hide_a_timeout() {
    let mut bot = opening();
    event(&mut bot, 7, 1, GameEventType::UseDone, &[0; 4]);
    let mut view = Writer::new();
    for value in [11, 1, 123, 0] {
        view.u32(value);
    }
    event(
        &mut bot,
        7,
        2,
        GameEventType::ViewContents,
        &view.into_bytes(),
    );
    if let Loot::Opening { began, .. } = &mut bot.loot {
        *began -= LOOT_RECEIPT_LIMIT;
    }
    bot.check_loot_deadline();
    assert_eq!(bot.stats.open_timeouts, 1);
    assert_eq!(bot.stats.open_receipts + bot.stats.open_rejections, 0);
}
