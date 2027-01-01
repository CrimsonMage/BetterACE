//! ACE 47edade3 Network/Structure/ContractTracker and ContractManagerExtensions.
//! The table repeats each hash key before the tracker. Only deltas carry flags.
use crate::{
    WireError, Writer,
    envelope::message_writer,
    opcode::{GameEventType as Event, GameMessageOpcode},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContractTracker {
    pub version: u32,
    pub id: u32,
    pub stage: u32,
    pub time_when_done: f64,
    pub time_when_repeats: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContractEvent<'a> {
    Table(&'a [ContractTracker]),
    Update {
        tracker: ContractTracker,
        delete: bool,
        display: bool,
    },
}
impl ContractTracker {
    fn write(self, w: &mut Writer) -> Result<(), WireError> {
        if self.id == 0
            || self.stage == 0
            || !self.time_when_done.is_finite()
            || !self.time_when_repeats.is_finite()
        {
            return Err(WireError::InvalidEncoding);
        }
        w.u32(self.version);
        w.u32(self.id);
        w.u32(self.stage);
        w.f64(self.time_when_done);
        w.f64(self.time_when_repeats);
        Ok(())
    }
}

impl ContractEvent<'_> {
    pub fn encode(self, actor: u32, sequence: u32, max_bytes: usize) -> Result<Vec<u8>, WireError> {
        let mut w = message_writer(GameMessageOpcode::GameEvent);
        w.u32(actor);
        w.u32(sequence);
        match self {
            Self::Table(rows) => {
                if rows.len() > 100 || 20 + 32 * rows.len() > max_bytes {
                    return Err(WireError::LimitExceeded);
                }
                w.u32(Event::SendClientContractTrackerTable.0);
                w.u16(rows.len() as u16);
                w.u16(32);
                let mut entries = rows.to_vec();
                entries.sort_unstable_by_key(|e| (e.id % 32, e.id));
                if entries.windows(2).any(|pair| pair[0].id == pair[1].id) {
                    return Err(WireError::InvalidEncoding);
                }
                for entry in entries {
                    w.u32(entry.id);
                    entry.write(&mut w)?;
                }
            }
            Self::Update {
                tracker,
                delete,
                display,
            } => {
                if max_bytes < 52 {
                    return Err(WireError::LimitExceeded);
                }
                w.u32(Event::SendClientContractTracker.0);
                tracker.write(&mut w)?;
                w.u32(u32::from(delete));
                w.u32(u32::from(display));
            }
        }
        Ok(w.into_bytes())
    }
}
