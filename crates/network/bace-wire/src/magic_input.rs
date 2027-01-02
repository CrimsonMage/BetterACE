//! Pinned ACE GameActionMagicCastTargetedSpell/UntargetedSpell readers.
use crate::opcode::GameActionType;
use crate::{Reader, WireError};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MagicAction {
    Targeted { target_id: u32, spell_id: u32 },
    Untargeted { spell_id: u32 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MagicRequest {
    pub action: MagicAction,
    pub trailing_bytes: usize,
}
impl MagicRequest {
    pub fn decode(
        action: GameActionType,
        payload: &[u8],
        max_payload_bytes: usize,
    ) -> Result<Self, WireError> {
        if payload.len() > max_payload_bytes {
            return Err(WireError::LimitExceeded);
        }
        let mut r = Reader::new(payload);
        let action = match action {
            GameActionType::CastTargetedSpell => MagicAction::Targeted {
                target_id: r.u32()?,
                spell_id: r.u32()?,
            },
            GameActionType::CastUntargetedSpell => MagicAction::Untargeted { spell_id: r.u32()? },
            _ => return Err(WireError::UnexpectedOpcode(action.0)),
        };
        Ok(Self {
            action,
            trailing_bytes: r.remaining(),
        })
    }
}

/// ACE GameActionMagicRemoveSpellId reads one UInt32. This is a spellbook
/// mutation, distinct from casting, cancelling an enchantment or changing a bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoveSpellRequest {
    pub sequence: u32,
    pub spell_id: u32,
}
impl RemoveSpellRequest {
    pub fn decode(bytes: &[u8], limit: usize) -> Result<Self, WireError> {
        let envelope = crate::GameActionEnvelope::decode(bytes, limit)?;
        if envelope.action != GameActionType::RemoveSpellC2S {
            return Err(WireError::UnexpectedOpcode(envelope.action.0));
        }
        let mut reader = Reader::new(envelope.payload);
        let spell_id = reader.u32()?;
        if reader.remaining() != 0 {
            return Err(WireError::InvalidLength);
        }
        Ok(Self {
            sequence: envelope.sequence,
            spell_id,
        })
    }
}
