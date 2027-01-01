//! ACE Healer.DoHealMotion source SkillHealSelf closure, prepared off-thread.
use super::*;
impl VerifiedRegionAssets {
    pub fn prepare_heal_other_motion(
        &mut self,
        source: &bace_content::WeenieV1,
        current: bace_motion::SourceMotionState,
    ) -> Result<Arc<bace_motion::PreparedMotionChain>, String> {
        self.prepare_avatar_action_data(source)?
            .chain(current, 0x1000_010f)
    }

    pub fn prepare_healing_motion(
        &mut self,
        source: &bace_content::WeenieV1,
        current: bace_motion::SourceMotionState,
    ) -> Result<Arc<bace_motion::PreparedMotionChain>, String> {
        self.prepare_avatar_action_data(source)?
            .chain(current, 0x1000_010e)
    }
}

impl VerifiedRegionAssets {
    pub fn prepare_consumable_motion(
        &mut self,
        source: &bace_content::WeenieV1,
        current: bace_motion::SourceMotionState,
        motion: u32,
    ) -> Result<Arc<bace_motion::PreparedMotionChain>, String> {
        if !matches!(motion, 0x4000_001a | 0x4000_001b) {
            return Err("invalid food motion".into());
        }
        self.prepare_avatar_action_data(source)?
            .chain(current, motion)
    }
}

impl VerifiedRegionAssets {
    /// ACE Scroll.ActOnUse enters the noncombat stance before Reading.
    pub(crate) fn prepare_scroll_motion(
        &mut self,
        source: &bace_content::WeenieV1,
        current: bace_motion::SourceMotionState,
        scroll: &mut bace_simulation::PreparedScroll,
    ) -> Result<Arc<bace_motion::PreparedMotionChain>, String> {
        let data = self.prepare_avatar_action_data(source)?;
        let ready = if current.style != 0x8000_003d {
            let style = data.chain(current, 0x8000_003d)?;
            let ready = style
                .source_transition()
                .ok_or("missing scroll stance")?
                .after;
            scroll.stance = Some(style);
            ready
        } else {
            current
        };
        data.chain(ready, 0x4000_001c)
    }
}
