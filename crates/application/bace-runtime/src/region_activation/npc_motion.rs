//! Exact authored NPC action/return chains from verified source animation data.
use super::*;
use crate::npc_motion_assets::NpcMotionWork;

// ACE 47edade3 MotionCommand.Dead and EmoteManager.cs:900–951. A styled
// action queued in Ready (including Sleeping) cannot replace a death pose.
fn expired_on_death(work: &NpcMotionWork) -> bool {
    !work.target
        && work.actor == work.source
        && work.before.substate == 0x4000_0011
        && work.style == Some(work.before.style)
        && work.substyle.is_some_and(|s| s != work.before.substate)
}

// ACE 47edade3, EmoteManager.cs:879-951, 1537: a styled self gesture
// depends on the starting stance and forward command. Do not synthesize
// ACE's separate Invalid-stance transition or skip a required motion.
fn accepts_start(work: &NpcMotionWork) -> Result<bool, String> {
    let before = work.before;
    if work.target
        || (work.style.unwrap_or(0x8000_003d) == before.style
            && work.substyle.is_none_or(|s| s == before.substate))
    {
        return Ok(true);
    }
    if expired_on_death(work) {
        return Ok(false);
    }
    if work.source == work.actor
        && work.motion >> 28 == 1
        && work.style.is_some()
        && !matches!(before.style, 0 | 0x8000_0000)
    {
        return Ok(false);
    }
    Err(format!(
        "NPC motion {:#010x} for {:#010x} requires style {:#010x}, substyle {:x?}, current stance {:#010x}, substate {:#010x}",
        work.motion,
        work.actor.0,
        work.style.unwrap_or(0x8000_003d),
        work.substyle,
        before.style,
        before.substate
    ))
}

impl VerifiedRegionAssets {
    pub fn prepare_npc_script_motion(
        &mut self,
        work: &NpcMotionWork,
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
        let accepted = accepts_start(work)?;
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
        if expired_on_death(work) {
            // Assets were validated above. There is no Dead -> Sleeping
            // transition to build. Use the durable skipped-action path.
            return Ok(None);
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
            // Validate the assets even when this gesture no longer applies.
            let chain = crate::world_admission::prepare_npc_gesture(&table, &animations, request)?;
            Ok(if accepted { chain } else { None })
        } else {
            crate::world_admission::prepare_motion_chain(&table, &animations, request).map(Some)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{NpcMotionWork, accepts_start};
    use crate::world_admission::{MotionChainRequest, prepare_motion_chain, prepare_npc_gesture};
    use bace_dat::{AnimationSegment, MotionData, MotionTable};
    use bace_types::EntityId;
    use std::collections::BTreeMap;

    #[test]
    fn styled_self_gesture_requires_the_authored_starting_posture() {
        // ACE 47edade3 EmoteManager.cs:900-951 and MotionCommand.cs.
        // A NonCombat/Ready Twitch3 row is no longer applicable while sitting.
        let mut work = NpcMotionWork {
            source: EntityId(1),
            actor: EntityId(1),
            ticket: 7,
            epoch: 1,
            revision: 1,
            table: 0x0900_0001,
            before: bace_motion::SourceMotionState {
                style: 0x8000_003d,
                substate: 0x4100_0003,
                speed: 1.0,
            },
            scale: 1.0,
            motion: 0x1000_0053,
            speed: 1.0,
            target: false,
            style: Some(0x8000_003d),
            substyle: Some(0x4100_0003),
        };
        assert!(accepts_start(&work).unwrap());
        work.before.style = 0x8000_003c;
        assert!(!accepts_start(&work).unwrap());
        work.before.style = 0x8000_0000;
        assert!(accepts_start(&work).is_err());
        work.before.style = 0x8000_003d;
        work.before.substate = 0x4100_0013;
        assert!(!accepts_start(&work).unwrap());

        // Forced targets still require a chain. A source cycle change is
        // not an optional gesture, even with the same posture mismatch.
        work.actor = EntityId(2);
        assert!(accepts_start(&work).is_err());
        work.target = true;
        assert!(accepts_start(&work).unwrap());
        work.target = false;
        work.actor = work.source;
        work.motion = 0x4100_0014;
        assert!(accepts_start(&work).is_err());
        work.before.substate = 0x4000_0011;
        assert!(super::expired_on_death(&work));
        assert!(!accepts_start(&work).unwrap());
        work.target = true;
        assert!(!super::expired_on_death(&work));
        assert!(accepts_start(&work).unwrap());
        work.target = false;
        work.substyle = Some(0x4000_0011);
        assert!(!super::expired_on_death(&work));
        assert!(accepts_start(&work).unwrap());
    }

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
