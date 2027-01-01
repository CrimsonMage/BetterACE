//! Pinned GDLE Door.cpp Motion_On/Off and AnimHooks.cpp EtherealHook data.
//! All animation records are read on the region asset worker, never on a tick.
use super::*;
use bace_dat::{AnimationHookPayload, MotionData};
use bace_geometry::{Aabb, Vec3};
use bace_simulation::{
    PreparedDoor, PreparedDoorAnimation, PreparedDoorHook, PreparedGeneratorRegion,
};
use bace_types::{CellId, EntityId};
use bace_world::DoorCollider;

// ACE 47edade3 Door.SetEphemeralValues treats either authored flag as
// locked and normalizes a missing LockCode to the non-keyable empty code.
fn door_lock(properties: &bace_content::SparseProperties) -> (bool, Option<Box<str>>) {
    let locked = properties
        .bools
        .iter()
        .any(|p| matches!(p.id, 3 | 35) && p.value);
    let code = properties
        .strings
        .iter()
        .find(|p| p.id == 12 && !p.value.is_empty())
        .map(|p| p.value.as_str().into());
    (locked, code)
}

impl VerifiedRegionAssets {
    pub(crate) fn prepare_doors(
        &mut self,
        region: &PreparedRegionActivation,
        roots: &PreparedGeneratorRegion,
    ) -> Result<Vec<(EntityId, PreparedDoor)>, String> {
        let mut doors = Vec::new();
        for instance in region
            .content
            .instances
            .iter()
            .filter(|i| !i.source.is_link_child && i.template.weenie_type == 19)
        {
            let id = EntityId(instance.source.guid);
            let root = roots
                .roots
                .iter()
                .find(|root| root.entity == id)
                .ok_or_else(|| format!("authored door {:#010x} has no admitted root", id.0))?;
            let template = instance.template.as_ref();
            let motion_id = template
                .properties
                .data_ids
                .iter()
                .find(|p| p.id == 2 && p.value != 0)
                .ok_or("authored door missing motion table")?
                .value;
            let mut budget = 16 * 1024 * 1024usize;
            let table = self.cached_motion(motion_id, &mut budget)?;
            let style = table.default_style;
            let open = self.door_animation(&table, style, 0x4000_000b, true, &mut budget)?;
            let close = self.door_animation(&table, style, 0x4000_000c, false, &mut budget)?;
            let position = Vec3::new(
                root.location.origin[0],
                root.location.origin[1],
                root.location.origin[2],
            );
            let radius = root.shape.horizontal_radius();
            let height = root.shape.height();
            if !radius.is_finite() || radius <= 0.0 || !height.is_finite() || height <= 0.0 {
                return Err("authored door collision bounds invalid".into());
            }
            let bounds = Aabb::new(
                position + Vec3::new(-radius, -radius, 0.0),
                position + Vec3::new(radius, radius, height),
            )
            .ok_or("authored door collision bounds invalid")?;
            let float = |property: u32| {
                template
                    .properties
                    .floats
                    .iter()
                    .find(|p| p.id == property)
                    .map(|p| p.value)
            };
            let reset_interval_ticks = float(11)
                .map(|seconds| seconds_to_ticks(seconds, true))
                .transpose()?;
            let use_radius = float(54).unwrap_or(0.0) as f32;
            if !use_radius.is_finite() || !(0.0..=192.0).contains(&use_radius) {
                return Err("authored door use radius invalid".into());
            }
            let (initially_locked, lock_code) = door_lock(&template.properties);
            doors.push((
                id,
                PreparedDoor {
                    collider: DoorCollider {
                        cell: CellId(root.location.cell),
                        position,
                        bounds,
                        solid: true,
                    },
                    style: style as u16,
                    initially_open: false,
                    initially_locked,
                    lock_code,
                    // ACE Door.SetEphemeralValues defaults to 30 seconds.
                    reset_interval_ticks: reset_interval_ticks.or(initially_locked.then_some(900)),
                    use_radius,
                    open,
                    close,
                },
            ));
        }
        Ok(doors)
    }

    fn door_animation(
        &mut self,
        table: &MotionTable,
        style: u32,
        motion: u32,
        expected_ethereal: bool,
        budget: &mut usize,
    ) -> Result<PreparedDoorAnimation, String> {
        // GDLE MotionTable::GetObjectSequence uses a link from the current
        // substate to Motion_On/Off. The cycle record is a zero-rate held pose.
        let from = if expected_ethereal {
            0x4000_000c
        } else {
            0x4000_000b
        };
        let key = style.wrapping_shl(16) | (from & 0x00ff_ffff);
        let data = table
            .links
            .get(&key)
            .and_then(|targets| targets.get(&motion))
            .ok_or_else(|| format!("authored door missing {from:#010x}->{motion:#010x} link"))?;
        prepare_animation(self, data, expected_ethereal, budget)
    }
}

fn prepare_animation(
    assets: &mut VerifiedRegionAssets,
    data: &MotionData,
    expected_ethereal: bool,
    budget: &mut usize,
) -> Result<PreparedDoorAnimation, String> {
    let mut elapsed = 0.0_f64;
    let mut hooks = Vec::new();
    for segment in &data.animations {
        let animation = assets.cached_animation(segment.animation_id, budget)?;
        let high = if segment.high_frame == -1 {
            animation.num_frames as i32 - 1
        } else {
            segment.high_frame
        };
        if animation.id != segment.animation_id
            || segment.low_frame < 0
            || high < segment.low_frame
            || high as u32 >= animation.num_frames
            || segment.framerate == 0.0
            || !segment.framerate.is_finite()
        {
            return Err("authored door animation range/rate invalid".into());
        }
        let rate = f64::from(segment.framerate.abs());
        let reverse = segment.framerate < 0.0;
        for frame in segment.low_frame..=high {
            let frame = if reverse {
                high - (frame - segment.low_frame)
            } else {
                frame
            };
            for hook in &animation.frames[frame as usize].hooks {
                if hook.kind != 6
                    || (hook.direction != 0 && hook.direction != if reverse { -1 } else { 1 })
                {
                    continue;
                }
                let AnimationHookPayload::State(state) = hook.payload else {
                    return Err("authored door ethereal hook payload invalid".into());
                };
                if state != 0 && state != 1 {
                    return Err("authored door ethereal hook state invalid".into());
                }
                let frame_offset = if reverse {
                    high - frame + 1
                } else {
                    frame - segment.low_frame + 1
                };
                let at = elapsed + f64::from(frame_offset) / rate;
                hooks.push(PreparedDoorHook {
                    offset_ticks: seconds_to_ticks(at, false)?,
                    ethereal: state != 0,
                });
            }
        }
        elapsed += f64::from(high - segment.low_frame + 1) / rate;
    }
    if hooks
        .last()
        .is_none_or(|hook| hook.ethereal != expected_ethereal)
    {
        return Err("authored door motion lacks final ethereal hook".into());
    }
    let duration_ticks = seconds_to_ticks(elapsed, false)?.max(1);
    Ok(PreparedDoorAnimation {
        duration_ticks,
        hooks,
    })
}

pub(super) fn seconds_to_ticks(seconds: f64, allow_zero: bool) -> Result<u64, String> {
    if !seconds.is_finite() || seconds < 0.0 || (!allow_zero && seconds == 0.0) {
        return Err("authored door duration invalid".into());
    }
    let exact = seconds * 30.0;
    // Integer frame boundaries such as 31/30 must not slip by one tick from
    // floating-point division before the 30 Hz ceiling is applied.
    let ticks = if (exact - exact.round()).abs() < 1e-9 {
        exact.round()
    } else {
        exact.ceil()
    };
    if ticks > 30.0 * 3600.0 {
        return Err("authored door duration exceeds one hour".into());
    }
    Ok(ticks as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authored_door_lock_accepts_current_or_default_locked_and_only_string_twelve() {
        use bace_content::{Property, SparseProperties};
        for id in [3, 35] {
            let mut properties = SparseProperties {
                bools: vec![Property { id, value: true }],
                strings: vec![Property {
                    id: 13,
                    value: "KeyCode".into(),
                }],
                ..Default::default()
            };
            assert_eq!(door_lock(&properties), (true, None));
            properties.strings.push(Property {
                id: 12,
                value: "DungeonKey1".into(),
            });
            assert_eq!(door_lock(&properties), (true, Some("DungeonKey1".into())));
            properties.bools[0].value = false;
            assert_eq!(door_lock(&properties), (false, Some("DungeonKey1".into())));
        }
    }

    #[test]
    #[ignore = "requires approved full native pack"]
    fn accepted_key_codes_match_door_chest_and_casino_templates() {
        use bace_interactions::{
            KeyCharge, KeyState, KeyTarget, KeyUseError, LockState, plan_key_unlock,
        };
        use bace_storage_codec::{PackKey, PackLookup};
        let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let generation = bace_storage_codec::load_manifest(&path, Default::default())
            .unwrap()
            .open(path.parent().unwrap(), Default::default())
            .unwrap();
        let mut cursor = Some(PackKey {
            namespace: 0,
            id: u64::MAX,
        });
        let mut keys = std::collections::BTreeMap::new();
        let mut locks = std::collections::BTreeMap::new();
        'scan: loop {
            let batch = generation.scan(cursor, 256).unwrap();
            if batch.is_empty() {
                break;
            }
            for (key, row) in batch {
                cursor = Some(key);
                if key.namespace != 1 {
                    break 'scan;
                }
                let PackLookup::Record(record) = row else {
                    continue;
                };
                let w = bace_content_tools::decode(record.bytes()).unwrap();
                let p = &w.properties;
                match w.weenie_type {
                    19 => {
                        let (locked, code) = door_lock(p);
                        locks.insert(w.weenie_id, (true, locked, code));
                    }
                    20 => {
                        let locked = p.bools.iter().any(|p| p.id == 3 && p.value);
                        let code = p
                            .strings
                            .iter()
                            .find(|p| p.id == 12)
                            .map(|p| p.value.as_str().into());
                        locks.insert(w.weenie_id, (false, locked, code));
                    }
                    22 => {
                        keys.insert(w.weenie_id, w.properties);
                    }
                    _ => {}
                }
            }
        }
        let source = |id| {
            let p = &keys[&id];
            let int = |id| p.ints.iter().find(|p| p.id == id).map(|p| p.value);
            let flag = |id| p.bools.iter().any(|p| p.id == id && p.value);
            KeyState {
                code: p
                    .strings
                    .iter()
                    .find(|p| p.id == 13)
                    .map(|p| p.value.as_str()),
                opens_any_lock: flag(62),
                unlimited_use: flag(63),
                structure: int(92).map(|n| u32::try_from(n).unwrap()),
                max_structure: int(91).map(|n| u32::try_from(n).unwrap()),
                value: u32::try_from(int(19).unwrap_or(0)).unwrap(),
                template_value: int(19),
                template_max_structure: int(91).map(|n| u32::try_from(n).unwrap()),
            }
        };
        let target = |id| {
            let (door, locked, code) = &locks[&id];
            let lock = LockState {
                code: code.as_deref(),
                open: false,
                locked: *locked,
            };
            if *door {
                KeyTarget::Door(lock)
            } else {
                KeyTarget::Chest(lock)
            }
        };
        let ordinary: Vec<_> = keys
            .keys()
            .map(|&id| source(id))
            .filter(|k| {
                !k.opens_any_lock && k.code.is_some_and(|code| code != "_bohemund's_magic_key_")
            })
            .collect();
        assert_eq!(keys.len(), 464);
        // Only Shimmering Skeleton Key has Bool 62. The ordinary Skeleton
        // Key opens just DecrepitTowerKey and is not a universal key.
        let rare = source(30258);
        assert!(rare.opens_any_lock && !rare.unlimited_use);
        assert_eq!(
            (rare.structure, rare.max_structure, rare.code),
            (Some(1), Some(1), None)
        );
        assert_eq!(
            keys.keys().filter(|&&id| source(id).opens_any_lock).count(),
            1
        );
        assert_eq!(source(25972).code, Some("DecrepitTowerKey"));
        assert_eq!(
            plan_key_unlock(source(25972), target(38942)),
            Err(KeyUseError::IncorrectKey)
        );
        for (door, expected) in [(true, [542, 344, 287, 283]), (false, [659, 385, 350, 228])] {
            let mut counts = [0; 4];
            for (&id, (is_door, locked, code)) in &locks {
                if *is_door != door {
                    continue;
                }
                counts[0] += 1;
                if !locked {
                    continue;
                }
                assert_eq!(
                    plan_key_unlock(rare, target(id)).unwrap().charge,
                    KeyCharge::ConsumeOne,
                    "WCID {id}"
                );
                counts[1] += 1;
                counts[2] += usize::from(code.is_some());
                counts[3] += usize::from(
                    ordinary
                        .iter()
                        .any(|&key| plan_key_unlock(key, target(id)).is_ok()),
                );
            }
            assert_eq!(counts, expected);
        }
        for (key, lock) in [(600, 564), (604, 611)] {
            assert_eq!(
                plan_key_unlock(source(key), target(lock)).unwrap().charge,
                KeyCharge::Update {
                    structure: 2,
                    value: 67
                }
            );
        }
        for id in [30255, 30256, 30257, 37620, 37621, 37622, 52034] {
            let (correct, wrong) = if id == 52034 {
                (52032, 38942)
            } else {
                (38942, 52032)
            };
            assert_eq!(
                plan_key_unlock(source(id), target(correct)).unwrap().charge,
                KeyCharge::Update {
                    structure: 24,
                    value: 0
                }
            );
            assert_eq!(
                plan_key_unlock(source(id), target(wrong)),
                Err(KeyUseError::IncorrectKey)
            );
        }
    }

    #[test]
    #[ignore = "requires approved retail DATs"]
    fn approved_retail_door_motion_hooks_prepare() {
        let directory = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
        let mut assets = VerifiedRegionAssets::open(&RegionAssetManifest {
            portal: directory.join("client_portal.dat"),
            cell: directory.join("client_cell_1.dat"),
            portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4"
                .into(),
            cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
            store: None,
        })
        .unwrap();
        let mut budget = 16 * 1024 * 1024;
        let table = assets.cached_motion(0x09000086, &mut budget).unwrap();
        let style = table.default_style;
        let open = assets
            .door_animation(&table, style, 0x4000000b, true, &mut budget)
            .unwrap();
        let close = assets
            .door_animation(&table, style, 0x4000000c, false, &mut budget)
            .unwrap();
        assert_eq!(open.duration_ticks, 32);
        assert_eq!(close.duration_ticks, 32);
        assert_eq!(
            open.hooks,
            vec![PreparedDoorHook {
                offset_ticks: 2,
                ethereal: true
            }]
        );
        assert_eq!(
            close.hooks,
            vec![PreparedDoorHook {
                offset_ticks: 31,
                ethereal: false
            }]
        );
    }
    #[test]
    #[ignore = "requires approved retail DATs and accepted world pack"]
    fn approved_8602_doors_have_supported_links_and_hooks() {
        use bace_storage_codec::{PackLimits, load_manifest};
        use std::sync::Arc;
        let directory = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
        let path = std::path::PathBuf::from(std::env::var_os("BACE_WORLD_MANIFEST").unwrap());
        let manifest = load_manifest(&path, PackLimits::default()).unwrap();
        let hash = manifest.content_hash(PackLimits::default()).unwrap();
        let generation = Arc::new(
            manifest
                .open(path.parent().unwrap(), PackLimits::default())
                .unwrap(),
        );
        let mut assets = VerifiedRegionAssets::open(&RegionAssetManifest {
            portal: directory.join("client_portal.dat"),
            cell: directory.join("client_cell_1.dat"),
            portal_sha256: "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4"
                .into(),
            cell_sha256: "6db0abf00fbceed62c3f1ee842ee7c1f423d732bed77a5b7c102ee89a52ab99e".into(),
            store: None,
        })
        .unwrap();
        let region = assets
            .prepare(&RegionActivationRequest {
                token: 1,
                activation_epoch: 1,
                landblock: 0x8602,
                generation,
                creature_policy: None,
                treasure_assets: None,
                content_hash: hash,
                aetheria_drop_rate: 0.0,
            })
            .unwrap();
        let mut doors = 0;
        for instance in region
            .content
            .instances
            .iter()
            .filter(|i| !i.source.is_link_child && i.template.weenie_type == 19)
        {
            let motion_id = instance
                .template
                .properties
                .data_ids
                .iter()
                .find(|p| p.id == 2)
                .unwrap()
                .value;
            let mut budget = 16 * 1024 * 1024;
            let table = assets.cached_motion(motion_id, &mut budget).unwrap();
            for (motion, ethereal) in [(0x4000000b, true), (0x4000000c, false)] {
                assets
                    .door_animation(&table, table.default_style, motion, ethereal, &mut budget)
                    .unwrap_or_else(|error| {
                        panic!(
                            "door {:#010x} motion {motion:#x} table {motion_id:#x}: {error}",
                            instance.source.guid
                        )
                    });
            }
            doors += 1;
        }
        assert!(doors > 0);
    }
}
