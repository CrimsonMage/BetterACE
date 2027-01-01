use super::{Error, Key as K, Transaction};
use OwnershipState::*;
use bace_persistence::*;

impl Transaction<'_> {
    pub fn epoch(&self) -> Result<u64, Error> {
        Ok(self.get(K::Epoch)?.unwrap_or(0))
    }
    pub fn begin_world(&mut self) -> Result<u64, Error> {
        self.stage(|tx| {
            let epoch = tx
                .epoch()?
                .checked_add(1)
                .filter(|e| *e <= i64::MAX as u64)
                .ok_or(Error::Full)?;
            tx.put(K::Epoch, epoch)?;
            Ok(epoch)
        })
    }
    fn lease_generation(&self) -> Result<u64, Error> {
        Ok(self.get(K::LeaseGeneration)?.unwrap_or(0))
    }
    pub fn recover_leases(&mut self) -> Result<u64, Error> {
        self.stage(|tx| {
            let epoch = tx
                .lease_generation()?
                .checked_add(1)
                .filter(|e| *e <= i64::MAX as u64)
                .ok_or(Error::Full)?;
            tx.put(K::LeaseGeneration, epoch)?;
            Ok(tx.get(K::Characters)?.unwrap_or(0))
        })
    }
    pub fn bind_random_key(&mut self, version: u32, hash: [u8; 32]) -> Result<(), Error> {
        self.stage(|tx| {
            if version == 0 {
                return Err(Error::Invalid("random version"));
            }
            match tx.get::<[u8; 32]>(K::Random(version))? {
                None => tx.put(K::Random(version), hash),
                Some(prior) if prior == hash => Ok(()),
                _ => Err(Error::Invalid("random key version fingerprint mismatch")),
            }
        })
    }
    // Store the recovery generation alongside the lease. A takeover advances every
    // old lease, including offline leases, with one durable epoch write.
    pub fn character_lease(&self, id: u32) -> Result<Option<CharacterLease>, Error> {
        let Some((owner, mut epoch, state)) = self.get::<(u64, i64, u8)>(K::Lease(id))? else {
            return Ok(None);
        };
        let elapsed = self
            .lease_generation()?
            .checked_sub(owner)
            .ok_or(Error::Corrupt("future lease"))?;
        let state = match state {
            0 => Offline,
            1 => Loading,
            2 => Online,
            3 => LoggingOut,
            _ => return Err(Error::Corrupt("lease state")),
        };
        epoch = epoch
            .checked_add(i64::try_from(elapsed).map_err(|_| Error::Full)?)
            .ok_or(Error::Full)?;
        Ok(Some(CharacterLease {
            character_id: id,
            epoch,
            state: if elapsed > 0 { Offline } else { state },
        }))
    }
    pub fn character_leases(&self, ids: &[u32]) -> Result<Vec<CharacterLease>, Error> {
        if ids.len() > 1024 || ids.contains(&0) {
            return Err(Error::Invalid("lease count"));
        }
        let mut keys = ids.to_vec();
        keys.sort_unstable();
        if keys.windows(2).any(|p| p[0] == p[1]) {
            return Err(Error::Invalid("lease duplicate"));
        }
        keys.into_iter()
            .filter_map(|id| self.character_lease(id).transpose())
            .collect()
    }
    pub(super) fn set_lease(&mut self, l: CharacterLease) -> Result<(), Error> {
        if self.raw(&K::Lease(l.character_id)).is_none() {
            let n = self.get::<u64>(K::Characters)?.unwrap_or(0);
            self.put(K::Characters, n.checked_add(1).ok_or(Error::Full)?)?;
        }
        let tag: u8 = match l.state {
            Offline => 0,
            Loading => 1,
            Online => 2,
            LoggingOut => 3,
        };
        self.put(
            K::Lease(l.character_id),
            (self.lease_generation()?, l.epoch, tag),
        )
    }
    pub(super) fn check_lease(&self, l: CharacterLease) -> Result<(), Error> {
        if self.character_lease(l.character_id)? != Some(l) {
            return Err(Error::OwnershipConflict);
        }
        Ok(())
    }
    fn transition(
        &mut self,
        l: CharacterLease,
        from: OwnershipState,
        to: OwnershipState,
        increment: bool,
    ) -> Result<CharacterLease, Error> {
        self.check_lease(l)?;
        if l.state != from {
            return Err(Error::OwnershipConflict);
        }
        let after = CharacterLease {
            epoch: l
                .epoch
                .checked_add(i64::from(increment))
                .ok_or(Error::Full)?,
            state: to,
            ..l
        };
        self.set_lease(after)?;
        Ok(after)
    }
    pub fn create_owned_character(&mut self, s: &SaveSnapshot) -> Result<CharacterLease, Error> {
        self.stage(|tx| {
            if s.expected_version != 0 {
                return Err(Error::OwnershipConflict);
            }
            tx.save_batch(std::slice::from_ref(s))?;
            let lease = CharacterLease {
                character_id: s.object_id,
                epoch: 0,
                state: Offline,
            };
            tx.set_lease(lease)?;
            Ok(lease)
        })
    }
    pub fn begin_login(&mut self, l: CharacterLease) -> Result<CharacterLoad, Error> {
        self.stage(|tx| {
            let id = l.character_id;
            if tx.raw(&K::Player(id)).is_some() && !tx.active_player(id)? {
                return Err(Error::OwnershipConflict);
            }
            let lease = tx.transition(l, Offline, Loading, true)?;
            Ok(CharacterLoad {
                lease,
                identity: tx.identity(id)?,
                snapshot: tx.aggregate(id)?,
                cached_xp: tx.get(K::CachedXp(id))?.unwrap_or(0),
            })
        })
    }
    pub fn finish_login_receipt(&mut self, l: CharacterLease) -> Result<OnlineLoginReceipt, Error> {
        self.stage(|tx| {
            let lease = tx.transition(l, Loading, Online, false)?;
            let count = tx.get::<u32>(K::LoginCount(l.character_id))?.unwrap_or(0);
            if count >= i32::MAX as u32 {
                return Err(Error::Full);
            }
            tx.put(K::LoginCount(l.character_id), count + 1)?;
            Ok(OnlineLoginReceipt {
                lease,
                total_logins: count + 1,
            })
        })
    }
    pub fn online_login_receipt(&self, lease: CharacterLease) -> Result<OnlineLoginReceipt, Error> {
        self.check_lease(lease)?;
        if lease.state != Online {
            return Err(Error::OwnershipConflict);
        }
        Ok(OnlineLoginReceipt {
            lease,
            total_logins: self.required(K::LoginCount(lease.character_id))?,
        })
    }
    pub fn abort_loading(&mut self, l: CharacterLease) -> Result<CharacterLease, Error> {
        self.stage(|tx| tx.transition(l, Loading, Offline, true))
    }
    pub fn begin_logout(&mut self, l: CharacterLease) -> Result<CharacterLease, Error> {
        self.stage(|tx| tx.transition(l, Online, LoggingOut, true))
    }
    pub fn finish_logout(
        &mut self,
        l: CharacterLease,
        s: &SaveSnapshot,
    ) -> Result<(CharacterLease, SaveAck), Error> {
        self.stage(|tx| {
            let ack = tx.save_at(l, s, LoggingOut)?;
            let lease = tx.transition(l, LoggingOut, Offline, false)?;
            Ok((lease, ack))
        })
    }
    fn save_at(
        &mut self,
        l: CharacterLease,
        s: &SaveSnapshot,
        state: OwnershipState,
    ) -> Result<SaveAck, Error> {
        self.check_lease(l)?;
        if l.state != state || l.character_id != s.object_id {
            return Err(Error::OwnershipConflict);
        }
        self.write_rows(std::slice::from_ref(s))?
            .pop()
            .ok_or(Error::Conflict(s.object_id))
    }
    pub fn save_owned(&mut self, l: CharacterLease, s: &SaveSnapshot) -> Result<SaveAck, Error> {
        self.stage(|tx| tx.save_at(l, s, Online))
    }
    pub fn save_offline(&mut self, l: CharacterLease, s: &SaveSnapshot) -> Result<SaveAck, Error> {
        self.stage(|tx| tx.save_at(l, s, Offline))
    }

    pub fn enqueue_xp_event(&mut self, event: &OfflineXpEvent) -> Result<(), Error> {
        self.stage(|tx| {
            let (source, target, amount) =
                (event.source_character, event.target_character, event.amount);
            if event.event_id.is_empty()
                || event.event_id.len() > 128
                || amount == 0
                || source == 0
                || target == 0
                || tx.character_lease(target)?.is_none()
            {
                return Err(Error::Invalid("XP event"));
            }
            let key = K::Xp(event.event_id.clone());
            if let Some((a, b, c, _)) = tx.get::<(u32, u32, u64, Option<u64>)>(key.clone())? {
                return if (a, b, c) == (source, target, amount) {
                    Ok(())
                } else {
                    Err(Error::OperationMismatch)
                };
            }
            tx.put(key, (source, target, amount, None::<u64>))?;
            tx.put(K::PendingXp(target, event.event_id.clone()), ())
        })
    }
    pub fn apply_offline_xp(&mut self, id: &str, l: CharacterLease) -> Result<XpReceipt, Error> {
        self.stage(|tx| {
            tx.check_lease(l)?;
            let key = K::Xp(id.into());
            let (source, target, amount, prior): (u32, u32, u64, Option<u64>) =
                tx.required(key.clone())?;
            if target != l.character_id || l.state != Offline {
                return Err(Error::OwnershipConflict);
            }
            let cached_xp = if let Some(n) = prior {
                n
            } else {
                let n = tx
                    .get::<u64>(K::CachedXp(target))?
                    .unwrap_or(0)
                    .saturating_add(amount)
                    .min(u64::from(u32::MAX));
                tx.put(K::CachedXp(target), n)?;
                tx.put(key, (source, target, amount, Some(n)))?;
                tx.remove(K::PendingXp(target, id.into()));
                n
            };
            Ok(XpReceipt {
                event_id: id.into(),
                cached_xp,
                newly_applied: prior.is_none(),
            })
        })
    }
    pub fn pending_xp_events(&self, id: u32, limit: u32) -> Result<Vec<OfflineXpEvent>, Error> {
        if !(1..=256).contains(&limit) {
            return Err(Error::Invalid("XP limit"));
        }
        self.keys(
            K::PendingXp(id, String::new()),
            K::PendingXp(id, char::MAX.to_string().repeat(33)),
            limit as usize,
        )
        .into_iter()
        .map(|k| {
            let K::PendingXp(_, event_id) = k else {
                return Err(Error::Corrupt("XP index"));
            };
            let (source_character, target_character, amount, _): (u32, u32, u64, Option<u64>) =
                self.required(K::Xp(event_id.clone()))?;
            Ok(OfflineXpEvent {
                event_id,
                source_character,
                target_character,
                amount,
            })
        })
        .collect()
    }
}
