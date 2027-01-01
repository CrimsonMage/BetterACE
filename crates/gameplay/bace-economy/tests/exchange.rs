use bace_economy::trading::{MAX_SIDE, Offer, TradeError, Trades};
use bace_gameplay_api::{CharacterBinding, SessionId};
use bace_types::{AccountId, EntityId};
fn join(n: u32) -> CharacterBinding {
    CharacterBinding {
        actor: EntityId(n),
        session: SessionId(u64::from(n)),
        account: AccountId(u64::from(n)),
    }
}
fn offer(n: u32) -> Offer {
    Offer {
        item: EntityId(n),
        revision: 2,
        stack: 3,
    }
}
#[test]
fn both_authenticated_parties_must_consent_to_the_current_offer() {
    let mut trades = Trades::default();
    let a = [join(1), join(2)];
    let b = [a[1], a[0]];
    trades.open(a, 2).unwrap();
    assert_eq!(trades.open([join(1), join(3)], 2), Err(TradeError::Busy));
    assert_eq!(trades.accept(a), Err(TradeError::Empty));
    trades.add(a, offer(100)).unwrap();
    assert_eq!(trades.accept(a), Ok(None));
    trades.add(b, offer(101)).unwrap();
    assert_eq!(trades.accept(b), Ok(None));
    trades.decline(b).unwrap();
    assert_eq!(trades.accept(a), Ok(None));
    let mut stale = b;
    stale[0].session = SessionId(123);
    assert_eq!(trades.accept(stale), Err(TradeError::Missing));
    assert_eq!(trades.close(stale), Err(TradeError::Missing));
    assert_eq!(
        trades.accept(b),
        Ok(Some([vec![offer(101)], vec![offer(100)]]))
    );
    assert_eq!(trades.accept(b), Ok(None));
    trades.reset(a).unwrap();
    assert_eq!(trades.accept(b), Err(TradeError::Empty));
    trades.close(b).unwrap();
    assert!(!trades.trading(a[0].actor) && !trades.trading(a[1].actor));
}
#[test]
fn offers_have_bounded_unique_item_ids() {
    let mut trades = Trades::default();
    let a = [join(1), join(2)];
    trades.open(a, 1).unwrap();
    for i in 0..MAX_SIDE {
        trades.add(a, offer(100 + i as u32)).unwrap();
    }
    assert_eq!(trades.add(a, offer(100)), Err(TradeError::Duplicate));
    assert_eq!(trades.add(a, offer(500)), Err(TradeError::Full));
}

#[test]
fn a_refused_offer_clears_consent_on_both_sides_without_removing_items() {
    let mut trades = Trades::default();
    let a = [join(1), join(2)];
    let b = [a[1], a[0]];
    trades.open(a, 1).unwrap();
    trades.add(a, offer(100)).unwrap();
    assert_eq!(trades.accept(a), Ok(None));
    trades.begin_offer(b).unwrap();
    assert_eq!(trades.accept(b), Ok(None));
    trades.begin_offer(b).unwrap();
    assert_eq!(trades.accept(a), Ok(None));
    assert_eq!(trades.accept(b), Ok(Some([vec![], vec![offer(100)]])));
}
