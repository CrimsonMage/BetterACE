//! Negotiation state from ACE 47edade3 Player_Trade.cs. The simulation
//! validates offers against live inventory and rechecks every revision at commit.
use bace_gameplay_api::CharacterBinding;
use bace_types::EntityId;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_SIDE: usize = 32;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TradeError {
    Busy,
    Missing,
    Duplicate,
    Full,
    Empty,
}

pub use bace_gameplay_api::ExchangeOffer as Offer;

#[derive(Default)]
struct Side {
    items: Vec<Offer>,
    accepted: bool,
}

struct Trade {
    members: [CharacterBinding; 2],
    sides: [Side; 2],
}

#[derive(Default)]
pub struct Trades {
    sessions: BTreeMap<EntityId, Trade>,
    members: BTreeMap<EntityId, EntityId>,
}

impl Trades {
    pub fn trading(&self, actor: EntityId) -> bool {
        self.members.contains_key(&actor)
    }
    pub fn open(&mut self, parties: [CharacterBinding; 2], limit: usize) -> Result<(), TradeError> {
        if parties[0].actor == parties[1].actor
            || self.sessions.len() >= limit
            || parties.iter().any(|b| self.trading(b.actor))
        {
            return Err(TradeError::Busy);
        }
        let key = parties[0].actor;
        self.sessions.insert(
            key,
            Trade {
                members: parties,
                sides: Default::default(),
            },
        );
        for b in parties {
            self.members.insert(b.actor, key);
        }
        Ok(())
    }
    fn find(&mut self, parties: [CharacterBinding; 2]) -> Result<(&mut Trade, usize), TradeError> {
        let key = self
            .members
            .get(&parties[0].actor)
            .ok_or(TradeError::Missing)?;
        let trade = self.sessions.get_mut(key).ok_or(TradeError::Missing)?;
        let i = usize::from(trade.members[0] != parties[0]);
        if trade.members[i] != parties[0] || trade.members[1 - i] != parties[1] {
            return Err(TradeError::Missing);
        }
        Ok((trade, i))
    }
    pub fn offered_items(
        &mut self,
        parties: [CharacterBinding; 2],
    ) -> Result<impl Iterator<Item = EntityId> + '_, TradeError> {
        let (trade, _) = self.find(parties)?;
        Ok(trade
            .sides
            .iter()
            .flat_map(|s| s.items.iter().flat_map(Offer::item_ids)))
    }
    pub fn paired(&mut self, parties: [CharacterBinding; 2]) -> bool {
        self.find(parties).is_ok()
    }
    pub fn close(&mut self, parties: [CharacterBinding; 2]) -> Result<(), TradeError> {
        let key = self.find(parties)?.0.members[0].actor;
        self.sessions.remove(&key);
        for b in parties {
            self.members.remove(&b.actor);
        }
        Ok(())
    }
    pub fn reset(&mut self, parties: [CharacterBinding; 2]) -> Result<(), TradeError> {
        self.find(parties)?.0.sides = Default::default();
        Ok(())
    }
    /// ACE Player_Trade.cs:121–143 clears consent before validating an item.
    /// Refusing an attuned offer must leave existing offers intact.
    pub fn begin_offer(&mut self, parties: [CharacterBinding; 2]) -> Result<(), TradeError> {
        let (trade, _) = self.find(parties)?;
        for side in &mut trade.sides {
            side.accepted = false;
        }
        Ok(())
    }
    pub fn add(&mut self, parties: [CharacterBinding; 2], offer: Offer) -> Result<(), TradeError> {
        let (trade, i) = self.find(parties)?;
        // A loaded bag occupies one visible slot. All of its private
        // descendants still count against the atomic settlement limit.
        let mut held: BTreeSet<_> = trade
            .sides
            .iter()
            .flat_map(|side| side.items.iter().flat_map(Offer::item_ids))
            .collect();
        if offer.descendants.len() >= Offer::MAX_ITEMS {
            return Err(TradeError::Full);
        }
        if offer.item_ids().any(|id| !held.insert(id)) {
            return Err(TradeError::Duplicate);
        }
        if trade.sides[i].items.len() >= MAX_SIDE || held.len() > Offer::MAX_ITEMS {
            return Err(TradeError::Full);
        }
        trade.sides[i].items.push(offer);
        for side in &mut trade.sides {
            side.accepted = false;
        }
        Ok(())
    }
    pub fn decline(&mut self, parties: [CharacterBinding; 2]) -> Result<(), TradeError> {
        let (trade, i) = self.find(parties)?;
        trade.sides[i].accepted = false;
        Ok(())
    }
    /// Offers in requester-first order. Both acceptances are consumed before
    /// preflight so a failed save can never be retried by a single partner.
    pub fn accept(
        &mut self,
        parties: [CharacterBinding; 2],
    ) -> Result<Option<[Vec<Offer>; 2]>, TradeError> {
        let (trade, i) = self.find(parties)?;
        if trade.sides.iter().all(|s| s.items.is_empty()) {
            return Err(TradeError::Empty);
        }
        trade.sides[i].accepted = true;
        if !trade.sides[1 - i].accepted {
            return Ok(None);
        }
        for side in &mut trade.sides {
            side.accepted = false;
        }
        Ok(Some([
            trade.sides[i].items.clone(),
            trade.sides[1 - i].items.clone(),
        ]))
    }
}
