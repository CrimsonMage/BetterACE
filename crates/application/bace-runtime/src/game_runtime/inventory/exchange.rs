//! Two-party routing only. Bindings come from authenticated sessions. The
//! simulation owns negotiation state, placement eligibility and settlement.
use super::*;
use crate::placement_saves::PendingPlacementSave;
use bace_simulation::{
    ExchangeAction as A, ExchangeCommand, ExchangeDecision as D, ExchangeNotice as N,
    InventoryTicket,
};
use bace_wire::{InventoryAction as Input, opcode::GameActionType as Op};
use std::time::Instant;

mod approach;
mod contents;
mod gear;
pub(in crate::game_runtime) use gear::Sources;
pub(in crate::game_runtime) use output::unwield;
mod output;
mod save;

#[derive(Clone, Copy)]
struct Pair {
    keys: [SessionKey; 2],
    parties: [CharacterBinding; 2],
}
impl Pair {
    fn ids(self) -> [u32; 2] {
        self.parties.map(|p| p.actor.0)
    }
    fn orient(mut self, key: SessionKey) -> Self {
        if self.keys[0] != key {
            self.keys.swap(0, 1);
            self.parties.swap(0, 1);
        }
        self
    }
}
struct Window {
    pair: Pair,
    check: Instant,
    // Items described to the opposite participant for this trade only.
    previews: BTreeMap<EntityId, SessionKey>,
}
#[derive(Default)]
pub(super) struct Runtime {
    #[cfg(test)]
    denied_opens: usize,
    windows: VecDeque<Window>,
    approaches: BTreeMap<u64, approach::Gift>,
    pending: Option<Box<Work>>,
}

impl Runtime {
    pub(super) fn active(&self) -> bool {
        self.pending.is_some() || !self.approaches.is_empty()
    }
    pub(super) fn contains(&self, key: SessionKey) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.pair.keys.contains(&key))
            || self.approaches.values().any(|g| g.sender() == key)
    }
    pub(super) fn route(&mut self, outcome: &InventoryOutcome) -> bool {
        if let Some(gift) = self.approaches.get_mut(&outcome.correlation) {
            return gift.route(outcome);
        }
        if let Some(w) = self.pending.as_mut()
            && w.awaiting
            && w.correlation == outcome.correlation
        {
            w.awaiting = false;
            w.outcome = Some(outcome.result.clone());
            return true;
        }
        false
    }
}

struct Settlement {
    ticket: InventoryTicket,
    transfers: Vec<(EntityId, EntityId)>,
    burden: [u64; 2],
    coins: [Option<i32>; 2],
    preparing: Option<Job<Result<contents::Contents, String>>>,
    contents: Option<contents::Contents>,
    save: PendingPlacementSave,
    submitted: bool,
    retry: Option<Instant>,
}
struct Work {
    pair: Pair,
    sequence: u32,
    action: A,
    correlation: u64,
    cold: Option<Job<Result<cold::Prepared, String>>>,
    prepared: Option<cold::Prepared>,
    model: Option<crate::player_entry::PreparedEntryModel>,
    request: Option<A>,
    awaiting: bool,
    outcome: Option<Result<InventoryDecision, InventoryRejection>>,
    reserved: bool,
    settling: bool,
    gear: Option<Box<gear::Gear>>,
    settlement: Option<Box<Settlement>>,
    notice: Option<N>,
    refusal_text: Option<&'static str>,
    sent: usize,
}
impl Work {
    fn refuse_preparation(&mut self) {
        if matches!(self.action, A::Add(_)) {
            // Keep the original item for the private TradeFailure. Only the
            // authenticated simulation owner may clear trade consent.
            self.request = Some(A::RefuseAdd);
        } else {
            self.notice = Some(N::Refused(0x450));
        }
    }

    fn new(pair: Pair, sequence: u32, action: A, correlation: u64) -> Self {
        Self {
            pair,
            sequence,
            request: Some(action.clone()),
            action,
            correlation,
            cold: None,
            prepared: None,
            model: None,
            awaiting: false,
            outcome: None,
            reserved: false,
            settling: false,
            gear: None,
            settlement: None,
            notice: None,
            refusal_text: None,
            sent: 0,
        }
    }
}
impl GameRuntime {
    #[cfg(test)]
    pub(in crate::game_runtime) fn denied_trade_opens(&self) -> usize {
        self.inventory.exchange.denied_opens
    }

    fn trade_visible(&self, pair: Pair) -> bool {
        (0..2).all(|i| {
            self.visibility.service.trade_target_visible(
                pair.keys[i],
                pair.parties[i],
                pair.parties[1 - i].actor,
            )
        })
    }

    pub(in crate::game_runtime) fn handle_exchange_message(
        &mut self,
        key: SessionKey,
        message: &ReceivedMessage,
    ) -> Result<InventoryIngress, String> {
        use InventoryIngress as I;
        let Ok(envelope) =
            bace_wire::GameActionEnvelope::decode(&message.bytes, self.limits.message_bytes)
        else {
            return Ok(I::Unsupported);
        };
        if !matches!(
            envelope.action,
            Op::GiveObjectRequest
                | Op::OpenTradeNegotiations
                | Op::CloseTradeNegotiations
                | Op::AddToTrade
                | Op::AcceptTrade
                | Op::DeclineTrade
                | Op::ResetTrade
        ) {
            return Ok(I::Unsupported);
        }
        let decoded = bace_wire::InventoryRequest::decode(
            envelope.action,
            envelope.payload,
            self.limits.message_bytes,
            0,
        )
        .map_err(|e| format!("exchange decode: {e:?}"))?;
        let (target, action) = match decoded.action {
            Input::Give {
                target_id,
                item_id,
                amount,
            } => (
                Some(target_id),
                A::Give {
                    item: EntityId(item_id),
                    amount: u32::try_from(amount).unwrap_or(0),
                    fresh: None,
                },
            ),
            Input::OpenTrade(id) => (Some(id), A::Open),
            Input::AddToTrade { item_id, .. } => (None, A::Add(EntityId(item_id))),
            Input::AcceptTrade(_) => (None, A::Accept),
            Input::CloseTrade => (None, A::Close),
            Input::ResetTrade => (None, A::Reset),
            Input::DeclineTrade => (None, A::Decline),
            _ => return Ok(I::Unsupported),
        };
        let Some(sender) = self.players.entered_binding(key) else {
            return Ok(I::Unsupported);
        };
        let pair = if let Some(id) = target {
            let pair = self
                .players
                .entered_actor(EntityId(id))
                .map(|(other, recipient)| Pair {
                    keys: [key, other],
                    parties: [sender, recipient],
                });
            if matches!(action, A::Open) {
                // Consume invisible and absent opens identically. Retaining the
                // target during replication grace does not authorize a trade.
                let Some(pair) = pair.filter(|p| key != p.keys[1] && self.trade_visible(*p)) else {
                    #[cfg(test)]
                    {
                        self.inventory.exchange.denied_opens += 1;
                    }
                    return Ok(I::Accepted);
                };
                pair
            } else {
                // GiveObjectRequest to an NPC belongs to the NPC interaction handler.
                let Some(pair) = pair else {
                    return Ok(I::Unsupported);
                };
                if key == pair.keys[1] || !self.visibility.service.knows(key, pair.parties[1].actor)
                {
                    if self.network_output.len() >= self.limits.messages {
                        return Ok(I::Blocked);
                    }
                    if let A::Give { item, .. } = action {
                        self.project_inventory_rejection(
                            key,
                            sender,
                            item,
                            0,
                            "invalid gift target",
                        )?
                    }
                    return Ok(I::Accepted);
                }
                pair
            }
        } else {
            let Some(w) = self
                .inventory
                .exchange
                .windows
                .iter()
                .find(|w| w.pair.keys.contains(&key))
            else {
                return Ok(if self.inventory.exchange.contains(key) {
                    I::Blocked
                } else {
                    I::Accepted
                });
            };
            w.pair.orient(key)
        };
        if self.inventory.exchange.pending.is_some()
            || pair.keys.iter().any(|k| self.inventory_ingress_blocked(*k))
        {
            return Ok(I::Blocked);
        }
        let mut work = Work::new(pair, message.sequence, action, self.token()?);
        if let A::Give { item, amount, .. } = work.action {
            return self.start_gift_approach(work, item, amount);
        }
        self.prepare_exchange_source(&mut work);
        self.inventory.exchange.pending = Some(Box::new(work));
        Ok(I::Accepted)
    }
    fn prepare_exchange_source(&self, work: &mut Work) {
        let pair = work.pair;
        let sender = pair.parties[0];
        if let A::Give { item, .. } | A::Add(item) = work.action {
            if let Some(source) = self.online_saves.inventory_baseline(sender.actor.0, item.0) {
                let source = source.entity.state.clone();
                let stack = source
                    .properties
                    .ints
                    .iter()
                    .find(|p| p.id == 12)
                    .map_or(1, |p| p.value);
                let manifest = self.bootstrap.assets.clone();
                work.cold = Some(
                    if let A::Give { amount, .. } = work.action
                        && amount > 0
                        && (amount as i32) < stack
                    {
                        let context = ActionContext {
                            actor: sender.actor,
                            account: sender.account,
                            session: sender.session,
                            sequence: work.sequence,
                        };
                        let request = InventoryRequest::SplitToContainer {
                            item,
                            container: pair.parties[1].actor,
                            placement: 0,
                            amount: amount as i32,
                        };
                        Box::pin(cold::prepare_split(
                            self.bootstrap.store.clone(),
                            self.bootstrap.pack.generation.clone(),
                            manifest,
                            context,
                            request,
                            source,
                        ))
                    } else {
                        Box::pin(async move {
                            tokio::task::spawn_blocking(move || {
                                let mut assets =
                                    crate::region_activation::VerifiedRegionAssets::open(
                                        &manifest,
                                    )?;
                                let mut result = cold::Prepared::ordinary();
                                result.appearance =
                                    Some(assets.prepare_entry_appearance(&[&source])?);
                                Ok(result)
                            })
                            .await
                            .map_err(|e| e.to_string())?
                        })
                    },
                );
            } else {
                work.refuse_preparation();
            }
        }
    }
}

impl GameRuntime {
    fn endpoint_online(&self, pair: Pair, i: usize) -> bool {
        self.sessions.get(&pair.keys[i]).is_some_and(|s| {
            !s.disconnected
                && !s.terminated
                && s.loading
                    .as_ref()
                    .is_some_and(|l| l.loaded.binding == pair.parties[i])
        }) && self.players.entered(pair.parties[i].actor)
    }
    pub(super) fn poll_exchange(&mut self) -> Result<(), String> {
        self.poll_gift_approaches()?;
        let mut work = if let Some(work) = self.inventory.exchange.pending.take() {
            work
        } else {
            let now = Instant::now();
            let Some(window) = self.inventory.exchange.windows.front() else {
                return Ok(());
            };
            if !self.draining && now < window.check {
                return Ok(());
            }
            let pair = window.pair;
            let close = self.draining || (0..2).any(|i| !self.endpoint_online(pair, i));
            let mut window = self
                .inventory
                .exchange
                .windows
                .pop_front()
                .expect("observed window");
            window.check = now + Duration::from_millis(500);
            self.inventory.exchange.windows.push_back(window);
            Box::new(Work::new(
                pair,
                0,
                if close { A::Close } else { A::Check },
                self.token()?,
            ))
        };
        let result = self.advance_exchange(&mut work);
        if !matches!(result, Ok(true)) {
            self.inventory.exchange.pending = Some(work)
        }
        result.map(|_| ())
    }
    fn advance_exchange(&mut self, w: &mut Work) -> Result<bool, String> {
        if w.awaiting {
            return Ok(false);
        }
        // An admitted request can wait behind simulation backpressure.
        // Recheck only before submission. Never discard a simulation receipt.
        if matches!(w.request, Some(A::Open)) && !self.trade_visible(w.pair) {
            return Ok(true);
        }
        if w.cold.is_some() {
            let Some(prepared) = ready(&mut w.cold) else {
                return Ok(false);
            };
            if let Err(reason) = prepared.and_then(|p| self.exchange_model(w, p)) {
                self.diagnostic("warn", "game.exchange_prepare", &reason);
                w.refuse_preparation();
            }
        }
        if let Some(outcome) = w.outcome.take() {
            match outcome {
                Ok(InventoryDecision::Exchange(decision)) => match *decision {
                    D::Notice(n) => w.notice = Some(n),
                    D::Committed { motions } => {
                        w.gear.as_mut().ok_or("unexpected exchange motion")?.motions = motions;
                        w.notice = Some(N::Committed);
                    }
                    D::Effects(operations) => {
                        let gear = w.gear.as_mut().ok_or("unexpected exchange effects")?;
                        if let Err(reason) = self.prepare_exchange_physical(gear, operations) {
                            self.reject_exchange_gear(w, reason);
                        }
                    }
                    D::Prepared(operations) => match self.finish_exchange_physical(w, operations) {
                        Ok(settlement) => w.settlement = Some(Box::new(settlement)),
                        Err(reason) => self.reject_exchange_gear(w, reason),
                    },
                    D::Pending {
                        ticket,
                        transfers,
                        burden,
                        wearers,
                    } if !wearers.is_empty() => {
                        w.gear = Some(Box::new(gear::Gear::new(
                            ticket, transfers, burden, wearers,
                        )));
                    }
                    D::Pending {
                        wearers: _,
                        ticket,
                        transfers,
                        burden,
                    } => {
                        let id = ticket.operation;
                        match self.freeze_exchange(w, ticket, transfers, burden) {
                            Ok(settlement) => w.settlement = Some(Box::new(settlement)),
                            Err(reason) => {
                                self.diagnostic("warn", "game.exchange_freeze", &reason);
                                w.request = Some(A::Reject(id));
                                w.settling = true;
                            }
                        }
                    }
                },
                Err(e) if !w.settling && w.gear.is_some() => {
                    self.reject_exchange_gear(w, format!("{e:?}"))
                }
                Err(e) if !w.settling => {
                    self.diagnostic("warn", "game.exchange_rejected", &format!("{e:?}"));
                    w.notice = Some(match e {
                        InventoryRejection::Attuned | InventoryRejection::ActivePet => {
                            // ACE Player_Trade.cs:140–151 and Player_Inventory.cs:3262–3272.
                            // Retain the private string with its failure across output pressure.
                            w.refusal_text = match (&w.action, e) {
                                (A::Add(_), InventoryRejection::Attuned) => {
                                    Some("You cannot trade that!")
                                }
                                (A::Add(_), _) => Some(
                                    "You must unsummon your pet before you can trade this item!",
                                ),
                                (A::Give { .. }, InventoryRejection::ActivePet) => Some(
                                    "You must unsummon your pet before you can transfer this item!",
                                ),
                                _ => None,
                            };
                            N::Refused(bace_wire::WeenieError::AttunedItem as u32)
                        }
                        InventoryRejection::InvalidCount if matches!(w.action, A::Give { .. }) => {
                            w.refusal_text = Some("Give amount not valid!");
                            N::Refused(0)
                        }
                        InventoryRejection::MissingItem | InventoryRejection::OwnershipMismatch
                            if matches!(w.action, A::Give { .. }) =>
                        {
                            w.refusal_text = Some("Item not found!");
                            N::Refused(0)
                        }
                        InventoryRejection::TradeReserved if matches!(w.action, A::Give { .. }) => {
                            N::Refused(0x453)
                        }
                        InventoryRejection::OutOfRange
                        | InventoryRejection::Obstructed
                        | InventoryRejection::MissingGeometry
                        | InventoryRejection::StaleSnapshot
                            if matches!(w.action, A::Give { .. }) =>
                        {
                            N::Refused(bace_wire::WeenieError::ActionCancelled as u32)
                        }
                        InventoryRejection::OutOfRange | InventoryRejection::Obstructed => {
                            N::Refused(0x44e)
                        }
                        InventoryRejection::NotBound if matches!(w.action, A::Close | A::Check) => {
                            N::Closed
                        }
                        _ => N::Refused(0x450),
                    });
                }
                other => {
                    let error = format!("invalid exchange owner receipt: {other:?}");
                    w.outcome = Some(other);
                    return Err(error);
                }
            }
        }
        if let Some(n) = w.notice {
            if w.reserved {
                if n == N::Committed {
                    let mut rows = w
                        .settlement
                        .as_ref()
                        .ok_or("missing exchange settlement")?
                        .save
                        .operation()
                        .snapshots
                        .clone();
                    for row in &mut rows {
                        row.expected_version += 1
                    }
                    self.online_saves
                        .finish_critical_for(&w.pair.ids(), &rows)?;
                } else {
                    self.online_saves.cancel_critical(&w.pair.ids())?;
                }
                w.reserved = false;
            }
            return self.project_exchange(w, n);
        }
        if !w.settling
            && w.settlement.is_none()
            && w.request.is_none()
            && let Some(gear) = w.gear.as_mut()
        {
            match self.poll_exchange_gear(w.pair, gear) {
                Ok(None) => return Ok(false),
                Ok(Some(action)) => w.request = Some(action),
                Err(reason) => self.reject_exchange_gear(w, reason),
            }
        }
        if w.settlement.is_some() && !w.settling {
            let Some(action) = self.poll_exchange_save(w)? else {
                return Ok(false);
            };
            w.request = Some(action);
            w.settling = true;
        }
        if !w.settling
            && !matches!(w.action, A::Close | A::Check)
            && (0..2).any(|i| !self.endpoint_online(w.pair, i))
        {
            if w.gear.is_some() {
                self.reject_exchange_gear(w, "exchange endpoint disconnected".into());
            } else {
                w.notice = Some(N::Refused(0x450));
            }
            return Ok(false);
        }
        if !w.reserved && matches!(w.action, A::Give { .. } | A::Accept) {
            let ids = w.pair.ids();
            match self.online_saves.critical_ready(&ids) {
                Ok(false) => return Ok(false),
                Ok(true) => {
                    self.online_saves.begin_critical(&ids)?;
                    w.reserved = true
                }
                Err(_) => {
                    w.notice = Some(N::Refused(0x450));
                    return Ok(false);
                }
            }
        }
        let command = InventoryCommand {
            correlation: w.correlation,
            kind: InventoryCommandKind::Exchange(Box::new(ExchangeCommand {
                parties: w.pair.parties,
                sequence: w.sequence,
                action: w
                    .request
                    .as_ref()
                    .ok_or("missing exchange request")?
                    .clone(),
            })),
        };
        match self
            .simulation
            .input()
            .try_submit(Command::Inventory(Box::new(command)))
        {
            Ok(()) => {
                w.request = None;
                w.awaiting = true;
            }
            Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Disconnected(_)) => {
                return Err("exchange simulation owner closed".into());
            }
        }
        Ok(false)
    }
    fn reject_exchange_gear(&mut self, w: &mut Work, reason: String) {
        self.diagnostic("warn", "game.exchange_equipment", &reason);
        w.request = Some(A::Reject(
            w.gear.as_ref().expect("exchange gear").operation(),
        ));
        w.settling = true;
    }
    fn exchange_model(&self, w: &mut Work, p: cold::Prepared) -> Result<(), String> {
        let (A::Give { item, .. } | A::Add(item)) = w.action else {
            return Err("exchange source action missing".into());
        };
        let state = if let Some(stack) = &p.fresh {
            let Some(A::Give { fresh, .. }) = &mut w.request else {
                return Err("unexpected exchange split".into());
            };
            *fresh = Some(stack.item.clone());
            &stack.frozen.entity.state
        } else {
            &self
                .online_saves
                .inventory_baseline(w.pair.ids()[0], item.0)
                .ok_or("missing exchange source")?
                .entity
                .state
        };
        let character = self
            .character_assets
            .as_ref()
            .ok_or("missing character assets")?;
        let appearance = p.appearance.as_ref().ok_or("missing exchange appearance")?;
        w.model = Some(crate::player_entry::prepare_item_model(
            state,
            &appearance.borrowed(character.char_gen()),
        )?);
        w.prepared = Some(p);
        Ok(())
    }
}
