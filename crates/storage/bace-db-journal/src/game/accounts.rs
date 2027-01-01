//! Versioned native accounts, staff CAS and exact historical ban receipts.
use super::{Error, Key as K, Transaction, unix_time};
use bace_auth::*;
use bace_persistence::*;
use bace_types::AccountId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Serialize, Deserialize)]
struct AccountV1 {
    name: String,
    hash: String,
    access: u8,
    disabled: bool,
    revision: u64,
    created: i64,
}
#[derive(Serialize, Deserialize)]
struct BanV1 {
    start: i64,
    end: i64,
    issuer: Option<u64>,
    reason: Option<String>,
}
impl BanV1 {
    fn record(self, id: u64, revision: u64) -> AccountBanRecord {
        AccountBanRecord {
            account_id: id,
            account_revision: revision,
            started_unix_millis: self.start,
            expires_unix_millis: self.end,
            issuer_account_id: self.issuer,
            reason: self.reason,
        }
    }
}
fn level(raw: u8) -> Result<AccessLevel, Error> {
    AccessLevel::try_from(raw).map_err(|_| Error::Corrupt("access level"))
}
fn parsed(s: &str) -> Result<AccountName, Error> {
    AccountName::parse(s).map_err(|_| Error::Corrupt("account name"))
}

impl Transaction<'_> {
    fn insert_account(
        &mut self,
        name: &AccountName,
        hash: &PasswordHashRecord,
        access: AccessLevel,
    ) -> Result<(u64, AccountV1), Error> {
        let key = K::Login(name.as_str().into());
        if self.raw(&key).is_some() {
            return Err(Error::OwnershipConflict);
        }
        let id = self.get::<u64>(K::NextAccount)?.unwrap_or(1);
        if id >= i64::MAX as u64 {
            return Err(Error::Full);
        }
        self.put(K::NextAccount, id + 1)?;
        self.put(key, id)?;
        let row = AccountV1 {
            name: name.as_str().into(),
            hash: hash.as_phc().into(),
            access: access as u8,
            disabled: false,
            revision: 1,
            created: unix_time()?,
        };
        self.put(K::Account(id), &row)?;
        Ok((id, row))
    }
    pub fn account_for_admin(&self, name: &AccountName) -> Result<Option<VersionedAccount>, Error> {
        let Some(id) = self.get(K::Login(name.as_str().into()))? else {
            return Ok(None);
        };
        let a: AccountV1 = self.required(K::Account(id))?;
        if a.name != name.as_str() {
            return Err(Error::Corrupt("account index"));
        }
        Ok(Some(VersionedAccount {
            revision: a.revision,
            account: AccountRecord {
                id: AccountId(id),
                name: name.clone(),
                password_hash: PasswordHashRecord::parse(&a.hash)
                    .map_err(|_| Error::Corrupt("password record"))?,
                access_level: level(a.access)?,
                disabled: a.disabled,
            },
        }))
    }
    pub fn find_by_name(&self, name: &AccountName) -> Result<Option<AccountRecord>, Error> {
        Ok(self.account_for_admin(name)?.map(|v| v.account))
    }
    pub fn create(&mut self, account: NewAccount) -> Result<CreateAccountOutcome, Error> {
        self.stage(|tx| {
            if tx.raw(&K::Login(account.name.as_str().into())).is_some() {
                return Ok(CreateAccountOutcome::AlreadyExists);
            }
            let (id, _) =
                tx.insert_account(&account.name, &account.password_hash, AccessLevel::Player)?;
            Ok(CreateAccountOutcome::Created(AccountRecord {
                id: AccountId(id),
                name: account.name,
                password_hash: account.password_hash,
                access_level: AccessLevel::Player,
                disabled: false,
            }))
        })
    }
    pub fn account_creation_time(&self, account: AccountId) -> Result<Option<i64>, Error> {
        Ok(Some(
            self.required::<AccountV1>(K::Account(account.0))?.created,
        ))
    }
    pub(super) fn enabled(&self, id: u64) -> Result<bool, Error> {
        Ok(!self.required::<AccountV1>(K::Account(id))?.disabled)
    }
    pub(super) fn staff_storage_allowed(&self, id: u64) -> Result<bool, Error> {
        let account = self.required::<AccountV1>(K::Account(id))?;
        Ok(!account.disabled
            && matches!(
                level(account.access)?,
                AccessLevel::Sentinel
                    | AccessLevel::Envoy
                    | AccessLevel::Developer
                    | AccessLevel::Admin
            ))
    }
    pub fn apply_account_admin(
        &mut self,
        op: &AccountAdminOperation,
    ) -> Result<AccountAdminReceipt, Error> {
        self.stage(|tx| {
            let hash = admin_hash(op)?;
            let key = K::AccountOp(op.operation_id);
            let (prior, id, name, revision, access, disabled) =
                if let Some(old) = tx.get::<([u8; 32], u64, String, u64, u8, bool)>(key.clone())? {
                    old
                } else {
                    let (id, row) = match &op.change {
                        AccountAdminChange::Create {
                            name,
                            password_hash,
                            access,
                        } => tx.insert_account(name, password_hash, *access)?,
                        AccountAdminChange::Update {
                            account,
                            expected_revision,
                            access,
                            password_hash,
                        } => {
                            let mut a: AccountV1 = tx.required(K::Account(account.0))?;
                            if a.revision != *expected_revision || a.revision >= i64::MAX as u64 {
                                return Err(Error::OwnershipConflict);
                            }
                            if let Some(access) = access {
                                a.access = *access as u8
                            }
                            if let Some(hash) = password_hash {
                                a.hash = hash.as_phc().into()
                            }
                            a.revision += 1;
                            tx.put(K::Account(account.0), &a)?;
                            (account.0, a)
                        }
                    };
                    let value = (hash, id, row.name, row.revision, row.access, row.disabled);
                    tx.put(key, &value)?;
                    value
                };
            if prior != hash {
                return Err(Error::OperationMismatch);
            }
            Ok(AccountAdminReceipt {
                operation_id: op.operation_id,
                account: AccountId(id),
                name: parsed(&name)?,
                revision,
                access: level(access)?,
                disabled,
            })
        })
    }
    pub fn account_ban_verdict(&self, id: u64, now: i64) -> Result<AccountBanVerdict, Error> {
        account_id_sql(id)?;
        if now < 0 {
            return Err(Error::Invalid("ban clock"));
        }
        let Some(a) = self.get::<AccountV1>(K::Account(id))? else {
            return Ok(AccountBanVerdict::Missing);
        };
        if a.disabled {
            return Ok(AccountBanVerdict::Disabled);
        }
        Ok(match self.get::<BanV1>(K::Ban(id))? {
            Some(b) if b.end <= now => AccountBanVerdict::Expired(b.record(id, a.revision)),
            Some(b) => AccountBanVerdict::Banned(b.record(id, a.revision)),
            None => AccountBanVerdict::Allowed,
        })
    }
    pub fn apply_account_ban(
        &mut self,
        op: &AccountBanOperation,
    ) -> Result<AccountBanReceipt, Error> {
        self.stage(|tx|{
        let hash = fingerprint(op)?;
        let id = op.account_id;
        let key = K::BanOp(op.operation_id);
        let (prior, revision, ban) = if let Some(old) =
            tx.get::<([u8; 32], u64, Option<BanV1>)>(key.clone())?
        {
            old
        } else {
            let mut a: AccountV1 = tx.required(K::Account(id))?;
            if a.revision != op.expected_revision {
                return Err(Error::OwnershipConflict);
            }
            let old = tx.get::<BanV1>(K::Ban(id))?;
            let ban = match &op.change {
                AccountBanChange::Ban {
                    started_unix_millis,
                    expires_unix_millis,
                    reason,
                } => {
                    let v = BanV1 {
                        start: *started_unix_millis,
                        end: *expires_unix_millis,
                        issuer: op.issuer_account_id,
                        reason: reason.clone().or_else(|| old.and_then(|b| b.reason)),
                    };
                    tx.put(K::Ban(id), &v)?;
                    tx.put(K::Banned(a.name.clone()), id)?;
                    Some(v)
                }
                change => {
                    let prev = old.ok_or(Error::OwnershipConflict)?;
                    if matches!(change,AccountBanChange::Expire{now_unix_millis} if *now_unix_millis<prev.end)
                    {
                        return Err(Error::OwnershipConflict);
                    }
                    tx.remove(K::Ban(id));
                    tx.remove(K::Banned(a.name.clone()));
                    None
                }
            };
            a.revision += 1;
            tx.put(K::Account(id), &a)?;
            tx.put(key, (hash, a.revision, &ban))?;
            (hash, a.revision, ban)
        };
        if hash != prior {
            return Err(Error::OperationMismatch);
        }
        Ok(AccountBanReceipt {
            operation_id: op.operation_id,
            account_id: id,
            account_revision: revision,
            ban: ban.map(|b| b.record(id, revision)),
        })

})
    }
    pub fn list_active_account_bans(
        &self,
        now: i64,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AccountBanListEntry>, Error> {
        if now < 0
            || !(1..=100).contains(&limit)
            || after.is_some_and(|s| s.is_empty() || s.len() > 200 || s.contains('\0'))
        {
            return Err(Error::Invalid("ban list"));
        }
        let mut start = after.unwrap_or("").to_owned();
        let mut result = Vec::new();
        loop {
            start.push('\0');
            let keys = self.keys(
                K::Banned(start.clone()),
                K::Banned(char::MAX.to_string()),
                128,
            );
            if keys.is_empty() {
                break;
            }
            for key in keys {
                let id = self.required(key.clone())?;
                let K::Banned(name) = key else {
                    return Err(Error::Corrupt("ban index"));
                };
                start = name;
                if let AccountBanVerdict::Banned(ban) = self.account_ban_verdict(id, now)? {
                    let issuer = ban
                        .issuer_account_id
                        .map(|id| self.get::<AccountV1>(K::Account(id)))
                        .transpose()?
                        .flatten()
                        .map(|a| a.name);
                    result.push(AccountBanListEntry {
                        canonical_name: start.clone(),
                        issuer_canonical_name: issuer,
                        ban,
                    });
                    if result.len() == limit {
                        return Ok(result);
                    }
                }
            }
        }
        Ok(result)
    }
}

fn admin_hash(op: &AccountAdminOperation) -> Result<[u8; 32], Error> {
    if op.operation_id == [0; 16] || op.issuer.is_some_and(|i| i.0 == 0 || i.0 > i64::MAX as u64) {
        return Err(Error::Invalid("account operation identity"));
    }
    let mut hash = Sha256::new();
    hash.update(b"BetterACE-account-admin-v1");
    hash.update(op.issuer.map(|i| i.0).unwrap_or(0).to_le_bytes());
    let mut string = |s: &str| {
        hash.update((s.len() as u32).to_le_bytes());
        hash.update(s.as_bytes());
    };
    match &op.change {
        AccountAdminChange::Create {
            name,
            password_hash,
            access,
        } => {
            string(name.as_str());
            string(password_hash.as_phc());
            hash.update([0, *access as u8]);
        }
        AccountAdminChange::Update {
            account,
            expected_revision,
            access,
            password_hash,
        } => {
            if account.0 == 0
                || account.0 > i64::MAX as u64
                || *expected_revision == 0
                || *expected_revision >= i64::MAX as u64
                || (access.is_none() && password_hash.is_none())
            {
                return Err(Error::Invalid("account update"));
            }
            if let Some(h) = password_hash {
                string(h.as_phc())
            } else {
                string("")
            }
            hash.update([1, access.map(|a| a as u8).unwrap_or(255)]);
            hash.update(account.0.to_le_bytes());
            hash.update(expected_revision.to_le_bytes());
        }
    }
    Ok(hash.finalize().into())
}
fn account_id_sql(n: u64) -> Result<i64, Error> {
    i64::try_from(n)
        .ok()
        .filter(|n| *n > 0)
        .ok_or(Error::Invalid("account ban identity/revision"))
}

fn fingerprint(op: &AccountBanOperation) -> Result<[u8; 32], Error> {
    if op.operation_id == [0; 16]
        || op.account_id == 0
        || op.expected_revision == 0
        || op.expected_revision >= i64::MAX as u64
    {
        return Err(Error::Invalid("account ban operation identity"));
    }
    account_id_sql(op.account_id)?;
    op.issuer_account_id.map(account_id_sql).transpose()?;
    let mut hash = Sha256::new();
    hash.update(b"BetterACE-account-ban-v1");
    hash.update(op.account_id.to_le_bytes());
    hash.update(op.expected_revision.to_le_bytes());
    hash.update(op.issuer_account_id.unwrap_or(0).to_le_bytes());
    match &op.change {
        AccountBanChange::Ban {
            started_unix_millis,
            expires_unix_millis,
            reason,
        } => {
            if *started_unix_millis < 0 || *expires_unix_millis < *started_unix_millis {
                return Err(Error::Invalid("account ban time"));
            }
            if reason.as_ref().is_some_and(|r| {
                r.is_empty() || r.trim().is_empty() || r.len() > 2048 || r.as_bytes().contains(&0)
            }) {
                return Err(Error::Invalid("account ban reason"));
            }
            hash.update([0]);
            hash.update(started_unix_millis.to_le_bytes());
            hash.update(expires_unix_millis.to_le_bytes());
            match reason {
                Some(reason) => {
                    hash.update([1]);
                    hash.update((reason.len() as u32).to_le_bytes());
                    hash.update(reason.as_bytes());
                }
                None => hash.update([0]),
            }
        }
        AccountBanChange::Unban => hash.update([1]),
        AccountBanChange::Expire { now_unix_millis } => {
            if op.issuer_account_id.is_some() || *now_unix_millis < 0 {
                return Err(Error::Invalid("account ban expiry"));
            }
            hash.update([2]);
            hash.update(now_unix_millis.to_le_bytes());
        }
    }
    Ok(hash.finalize().into())
}
