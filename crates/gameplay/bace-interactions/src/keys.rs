//! Pinned ACE 47edade3 Key.HandleActionUseOnTarget, LockHelper.Unlock,
//! UnlockerHelper.ConsumeUnlocker and WorldObject.StructureUnitValue.

/// Accepted WeenieType.Key (22), after the actor passes use requirements.
/// The key's live Value and Structure can differ from its cached template.
/// A craft tool called a keyring is not a Key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyState<'a> {
    pub code: Option<&'a str>,
    pub opens_any_lock: bool,
    pub unlimited_use: bool,
    pub structure: Option<u32>,
    pub max_structure: Option<u32>,
    pub value: u32,
    pub template_value: Option<i32>,
    pub template_max_structure: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockState<'a> {
    pub code: Option<&'a str>,
    pub open: bool,
    pub locked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyTarget<'a> {
    Door(LockState<'a>),
    Chest(LockState<'a>),
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyCharge {
    Unchanged,
    Update {
        structure: u32,
        value: u32,
    },
    /// Remove one inventory item, not a zero-charge key left in the pack.
    ConsumeOne,
}

/// A successful plan clears Locked without opening the target. A Chest
/// also records LastUnlocker and UseLockTimestamp at the accepted unlock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyUnlock {
    pub charge: KeyCharge,
    pub record_chest_unlocker: bool,
}

/// Pinned ACE.Entity.Enum.WeenieError values for the corresponding UseDone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum KeyUseError {
    OutOfRange = 0x0498,
    AlreadyUnlocked = 0x04af,
    CannotLockOrUnlock = 0x04b0,
    Open = 0x04b1,
    IncorrectKey = 0x04b2,
    NotTrained = 0x04b4,
    CannotUseItem = 0x058d,
}

impl KeyState<'_> {
    /// A valid pick contest spends one charge on either result. A key code
    /// is neither required nor sufficient to pick a lock.
    pub fn plan_pick(
        self,
        target: KeyTarget<'_>,
        resistance: Option<i32>,
    ) -> Result<(KeyUnlock, i32), KeyUseError> {
        let resistance = resistance
            .filter(|r| *r < 9999)
            .ok_or(KeyUseError::CannotLockOrUnlock)?;
        let lock = match target {
            KeyTarget::Door(lock) | KeyTarget::Chest(lock) => lock,
            KeyTarget::Other => return Err(KeyUseError::CannotLockOrUnlock),
        };
        if lock.open {
            return Err(KeyUseError::Open);
        }
        if !lock.locked {
            return Err(KeyUseError::AlreadyUnlocked);
        }
        Ok((
            KeyUnlock {
                charge: self.charge()?,
                record_chest_unlocker: matches!(target, KeyTarget::Chest(_)),
            },
            resistance.max(0),
        ))
    }
    fn charge(self) -> Result<KeyCharge, KeyUseError> {
        let Some(uses) = self.structure else {
            return Ok(KeyCharge::Unchanged);
        };
        // Unlike ACE's deletion path, reject corrupt live counters without
        // touching the key or lock. Never truncate an out-of-range counter.
        if uses == 0
            || uses > u32::from(u16::MAX)
            || self
                .max_structure
                .is_some_and(|max| max < uses || max > u32::from(u16::MAX))
        {
            return Err(KeyUseError::CannotUseItem);
        }
        if self.unlimited_use {
            return Ok(KeyCharge::Unchanged);
        }
        let unit_value = (self.template_value.unwrap_or_default().max(0) as u32)
            .checked_div(self.template_max_structure.unwrap_or(1))
            .ok_or(KeyUseError::CannotUseItem)?;
        if uses == 1 {
            Ok(KeyCharge::ConsumeOne)
        } else {
            Ok(KeyCharge::Update {
                structure: uses - 1,
                value: self.value.saturating_sub(unit_value),
            })
        }
    }
}

/// Pure plan for an owned key and an authoritative in-range target.
/// The caller must fence both identities and commit the charge with the
/// unlock before publishing any use result. Errors never spend a charge.
pub fn plan_key_unlock(key: KeyState<'_>, target: KeyTarget<'_>) -> Result<KeyUnlock, KeyUseError> {
    let charge = key.charge()?;
    let lock = match target {
        // BetterACE lets the authored OpensAnyLock flag bypass even an
        // absent lock code. ACE rejects empty doors and uncoded chests first.
        KeyTarget::Door(lock) if !key.opens_any_lock && lock.code.is_none_or(str::is_empty) => {
            return Err(KeyUseError::CannotLockOrUnlock);
        }
        KeyTarget::Door(lock) | KeyTarget::Chest(lock) => lock,
        KeyTarget::Other => return Err(KeyUseError::CannotLockOrUnlock),
    };
    if !key.opens_any_lock && lock.code.is_none() {
        return Err(KeyUseError::IncorrectKey);
    }
    if lock.open {
        return Err(KeyUseError::Open);
    }
    // LockHelper uses ordinal case-insensitive equality on authored ASCII
    // codes, but the Sonic Screwdriver's special literal is case sensitive.
    if !key.opens_any_lock
        && !key.code.is_some_and(|k| {
            lock.code.is_some_and(|code| k.eq_ignore_ascii_case(code))
                || k == "_bohemund's_magic_key_"
        })
    {
        return Err(KeyUseError::IncorrectKey);
    }
    if !lock.locked {
        return Err(KeyUseError::AlreadyUnlocked);
    }
    Ok(KeyUnlock {
        charge,
        record_chest_unlocker: matches!(target, KeyTarget::Chest(_)),
    })
}
