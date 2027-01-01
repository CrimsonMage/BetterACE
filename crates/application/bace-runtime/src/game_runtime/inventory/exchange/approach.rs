//! GiveObjectRequest, pinned ACE Player_Inventory.cs:3190–3257. Approach
//! before preparing a split or blocking saves. Only the sender is walking,
//! so this never occupies the global exchange lane or freezes the recipient.
use super::*;

pub(super) struct Gift {
    work: Box<Work>,
    cancelling: bool,
}
impl Gift {
    pub(super) fn sender(&self) -> SessionKey {
        self.work.pair.keys[0]
    }
    pub(super) fn route(&mut self, outcome: &InventoryOutcome) -> bool {
        if self.work.outcome.is_some() {
            return false;
        }
        self.work.outcome = Some(outcome.result.clone());
        true
    }
}

fn command(work: &Work, action: A) -> Command {
    Command::Inventory(Box::new(InventoryCommand {
        correlation: work.correlation,
        kind: InventoryCommandKind::Exchange(Box::new(ExchangeCommand {
            parties: work.pair.parties,
            sequence: work.sequence,
            action,
        })),
    }))
}

impl GameRuntime {
    pub(super) fn start_gift_approach(
        &mut self,
        work: Work,
        item: EntityId,
        amount: u32,
    ) -> Result<InventoryIngress, String> {
        if self.inventory.exchange.approaches.len() >= self.limits.messages.min(64) {
            return Ok(InventoryIngress::Blocked);
        }
        match self
            .simulation
            .input()
            .try_submit(command(&work, A::ApproachGift { item, amount }))
        {
            Err(TrySendError::Full(_)) => return Ok(InventoryIngress::Blocked),
            Err(TrySendError::Disconnected(_)) => return Err("gift approach owner closed".into()),
            Ok(()) => {}
        }
        self.inventory.exchange.approaches.insert(
            work.correlation,
            Gift {
                work: Box::new(work),
                cancelling: false,
            },
        );
        Ok(InventoryIngress::Accepted)
    }

    pub(super) fn poll_gift_approaches(&mut self) -> Result<(), String> {
        let mut ready = None;
        let mut cancel = None;
        for (&id, gift) in &self.inventory.exchange.approaches {
            let w = &gift.work;
            let offline = self.draining || (0..2).any(|i| !self.endpoint_online(w.pair, i));
            if w.outcome.is_some() {
                if ready.is_none()
                    && self.inventory.exchange.pending.is_none()
                    && (offline || !self.inventory_ingress_blocked(w.pair.keys[1]))
                {
                    ready = Some((id, offline));
                }
            } else if offline && !gift.cancelling {
                cancel = Some(id);
            }
        }
        if let Some(id) = cancel {
            let gift = self
                .inventory
                .exchange
                .approaches
                .get_mut(&id)
                .expect("selected gift");
            match self
                .simulation
                .input()
                .try_submit(command(&gift.work, A::CancelGiftApproach))
            {
                Ok(()) => gift.cancelling = true,
                Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Disconnected(_)) => {
                    return Err("gift approach owner closed".into());
                }
            }
        }
        if let Some((id, offline)) = ready {
            let gift = self
                .inventory
                .exchange
                .approaches
                .remove(&id)
                .expect("selected gift");
            let mut w = gift.work;
            if offline || gift.cancelling {
                w.outcome = None;
                w.notice = Some(N::Refused(bace_wire::WeenieError::ActionCancelled as u32));
            } else if matches!(&w.outcome, Some(Ok(InventoryDecision::Exchange(d))) if matches!(**d,D::Notice(N::Unchanged)))
            {
                w.outcome = None;
                self.prepare_exchange_source(&mut w);
            }
            self.inventory.exchange.pending = Some(w);
        }
        Ok(())
    }
}
