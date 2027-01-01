//! Final immutable checkpoint after atomic simulation ownership transfer.
use super::*;
impl OnlinePlayerSaveService {
    pub(crate) fn detach_ready(&self, actor: u32) -> Result<bool, String> {
        let player = self
            .players
            .get(&actor)
            .ok_or("detach save actor missing")?;
        Ok(!player.reserved && !player.detach_pending && !self.routine_work_pending(actor))
    }

    pub fn owns_capture(&self, correlation: u64) -> bool {
        self.captures
            .iter()
            .any(|capture| capture.correlation == correlation)
    }
    pub(crate) fn set_detach_pending(&mut self, actor: u32, pending: bool) -> Result<(), String> {
        self.players
            .get_mut(&actor)
            .ok_or("detach save actor missing")?
            .detach_pending = pending;
        Ok(())
    }
    pub fn stage_detached_snapshot(
        &mut self,
        snapshot: std::sync::Arc<bace_simulation::PlayerReadSnapshot>,
        now: Duration,
        unix_millis: u64,
    ) -> Result<(), String> {
        let actor = snapshot.binding().actor.0;
        let p = self
            .players
            .get(&actor)
            .ok_or("detached save actor missing")?;
        if p.reserved || self.routine_work_pending(actor) {
            return Err("pending work precedes detached checkpoint".into());
        }
        if p.binding != snapshot.binding() || snapshot.operation().is_some() {
            return Err("detached snapshot binding mismatch".into());
        }
        let p = self.players.get_mut(&actor).expect("validated player");
        p.requested_notice = p.notice;
        self.stage_capture(actor, &snapshot, now, unix_millis)?;
        let p = self.players.get_mut(&actor).expect("retained player");
        p.detach_pending = false;
        p.detached = true;
        p.drain_at = Some(now);
        Ok(())
    }
}
