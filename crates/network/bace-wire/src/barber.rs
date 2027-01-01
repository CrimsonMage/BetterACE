//! ACE 47edade3 GameEventStartBarber and Player_Character.HandleActionFinishBarber.
//! The 16 DWORDs have the same order in each direction. No object ID or
//! authority accompanies the inbound payload.
use crate::{
    GameActionEnvelope, GameEventEnvelope, Reader, WireError, Writer,
    opcode::{GameActionType, GameEventType},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BarberFields {
    /// Base palette, head, current/default pairs for hair, eyes, nose, mouth,
    /// then skin, hair and eye palettes and the setup.
    pub appearance: [u32; 14],
    pub bound: u32,
    pub reserved: u32,
}

impl BarberFields {
    pub fn decode_finish(message: GameActionEnvelope<'_>) -> Result<Self, WireError> {
        if message.action != GameActionType::FinishBarber || message.payload.len() != 64 {
            return Err(WireError::InvalidEncoding);
        }
        let mut r = Reader::new(message.payload);
        let mut appearance = [0; 14];
        for value in &mut appearance {
            *value = r.u32()?;
        }
        Ok(Self {
            appearance,
            bound: r.u32()?,
            reserved: r.u32()?,
        })
    }

    pub fn encode_start(self, actor: u32, sequence: u32) -> Result<Vec<u8>, WireError> {
        let mut w = Writer::default();
        for value in self.appearance {
            w.u32(value);
        }
        w.u32(self.bound);
        w.u32(self.reserved);
        GameEventEnvelope {
            object_id: actor,
            sequence,
            event: GameEventType::StartBarber,
            payload: &w.into_bytes(),
        }
        .encode(64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Manually transcribed from GameEventStartBarber.Writer.Write and the
    // matching 16 ReadUInt32 calls at the ACE pin. No self-roundtrip.
    const DATA: [u8; 64] = [
        1, 0, 0, 4, 2, 0, 0, 1, 3, 0, 0, 5, 4, 0, 0, 5, 5, 0, 0, 5, 6, 0, 0, 5, 7, 0, 0, 5, 8, 0,
        0, 5, 9, 0, 0, 5, 10, 0, 0, 5, 11, 0, 0, 4, 12, 0, 0, 4, 13, 0, 0, 4, 14, 0, 0, 2, 1, 0, 0,
        0, 0, 0, 0, 0,
    ];
    #[test]
    fn pinned_barber_layout_and_exact_finish_length() {
        let expected = BarberFields {
            appearance: [
                0x04000001, 0x01000002, 0x05000003, 0x05000004, 0x05000005, 0x05000006, 0x05000007,
                0x05000008, 0x05000009, 0x0500000a, 0x0400000b, 0x0400000c, 0x0400000d, 0x0200000e,
            ],
            bound: 1,
            reserved: 0,
        };
        let mut start = vec![0xb0, 0xf7, 0, 0, 1, 0, 0, 0x50, 3, 0, 0, 0, 0x75, 0, 0, 0];
        start.extend(DATA);
        assert_eq!(expected.encode_start(0x50000001, 3).unwrap(), start);
        let mut finish = vec![0xb1, 0xf7, 0, 0, 9, 0, 0, 0, 0x11, 3, 0, 0];
        finish.extend(DATA);
        let decode =
            |bytes: &[u8]| BarberFields::decode_finish(GameActionEnvelope::decode(bytes, 128)?);
        assert_eq!(decode(&finish), Ok(expected));
        assert!(decode(&finish[..75]).is_err());
        finish.push(0);
        assert!(decode(&finish).is_err());
        finish.pop();
        finish[8] = 0x10;
        assert!(decode(&finish).is_err());
    }
}
