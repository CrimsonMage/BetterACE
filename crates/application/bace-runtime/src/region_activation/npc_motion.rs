//! Exact authored NPC action/return chains from verified source animation data.
use super::*;
impl VerifiedRegionAssets {
    pub fn prepare_npc_script_motion(
        &mut self,
        work: &crate::npc_motion_assets::NpcMotionWork,
    ) -> Result<Option<Arc<bace_motion::PreparedMotionChain>>, String> {
        let mut budget: usize = 32 * 1024 * 1024;
        if work.table == 0
            || !work.scale.is_finite()
            || work.scale <= 0.0
            || work.scale > 20.0
            || !work.speed.is_finite()
            || work.speed == 0.0
        {
            return Err("NPC motion source bounds".into());
        }
        if !work.target && work.style.unwrap_or(0x8000003d) != work.before.style {
            return Err("NPC authored starting stance is not currently accepted".into());
        }
        if !work.target && work.substyle.is_some_and(|s| s != work.before.substate) {
            return Err("NPC authored starting substate is not currently accepted".into());
        }
        let table = MotionTable::decode(&read(&mut self.portal, work.table, &mut budget)?)
            .map_err(|e| e.to_string())?;
        let mut animations = BTreeMap::new();
        for data in table
            .cycles
            .values()
            .chain(table.modifiers.values())
            .chain(table.links.values().flat_map(|v| v.values()))
        {
            for segment in &data.animations {
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    animations.entry(segment.animation_id)
                {
                    entry.insert(
                        Animation::decode(&read(
                            &mut self.portal,
                            segment.animation_id,
                            &mut budget,
                        )?)
                        .map_err(|e| e.to_string())?,
                    );
                }
            }
        }
        let request = crate::world_admission::MotionChainRequest {
            style: work.before.style,
            current_motion: work.before.substate,
            current_speed: work.before.speed,
            action: work.motion,
            action_speed: work.speed,
            scale: work.scale,
            modifiers: &[],
        };
        if !work.target && work.source == work.actor {
            crate::world_admission::prepare_npc_gesture(&table, &animations, request)
        } else {
            crate::world_admission::prepare_motion_chain(&table, &animations, request).map(Some)
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::world_admission::{MotionChainRequest, prepare_motion_chain, prepare_npc_gesture};
    use bace_dat::{AnimationSegment, MotionData, MotionTable};
    use std::collections::BTreeMap;

    #[test]
    fn missing_npc_gesture_link_can_skip_but_required_assets_cannot() {
        // Observed Holtburg noncombat gestures while an NPC was standing.
        let request = MotionChainRequest {
            style: 0x8000003d,
            current_motion: 0x41000003,
            current_speed: 1.0,
            action: 0x10000053,
            action_speed: 1.0,
            scale: 1.0,
            modifiers: &[],
        };
        let segment = MotionData {
            bitfield: 0,
            flags: 0,
            animations: vec![AnimationSegment {
                animation_id: 0x03000001,
                low_frame: 0,
                high_frame: 1,
                framerate: 30.0,
            }],
            velocity: None,
            omega: None,
        };
        let mut table = MotionTable {
            id: 0x09000001,
            default_style: request.style,
            style_defaults: BTreeMap::from([(request.style, request.current_motion)]),
            cycles: BTreeMap::from([(0x003d0003, segment.clone())]),
            modifiers: BTreeMap::new(),
            links: BTreeMap::new(),
        };
        let animations = BTreeMap::new();
        for action in [0x10000051, 0x10000053] {
            let request = MotionChainRequest { action, ..request };
            assert!(
                prepare_npc_gesture(&table, &animations, request)
                    .unwrap()
                    .is_none()
            );
            assert!(prepare_motion_chain(&table, &animations, request).is_err());
        }
        // A linked action with a missing animation must still fail.
        table
            .links
            .insert(0x003d0003, BTreeMap::from([(request.action, segment)]));
        assert!(prepare_npc_gesture(&table, &animations, request).is_err());
        table.cycles.clear();
        assert!(prepare_npc_gesture(&table, &animations, request).is_err());
    }
}
