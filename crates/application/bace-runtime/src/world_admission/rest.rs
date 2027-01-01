//! Optional noncombat substates. Require explicit Ready links in both
//! directions and a stationary DAT cycle; no fallback to an unrelated style.
use super::*;
use bace_motion::{LocomotionAxes, RootCycle};

pub(super) fn prepare(
    table: &MotionTable,
    animations: &BTreeMap<u32, Animation>,
    cycle: impl Fn(u32) -> Result<RootCycle, String>,
) -> Result<BTreeMap<u32, RootCycle>, String> {
    let key = |motion: u32| 0x003d_0000 | (motion & 0x00ff_ffff);
    let ready = 0x4100_0003;
    let mut poses = BTreeMap::new();
    for motion in LocomotionAxes::REST_POSES {
        let Some(data) = table.cycles.get(&key(motion)) else {
            continue;
        };
        let link = |from, to| table.links.get(&key(from))?.get(&to);
        let (Some(enter), Some(leave)) = (link(ready, motion), link(motion, ready)) else {
            continue;
        };
        if [data, enter, leave].iter().any(|data| {
            data.animations.is_empty()
                || data.animations.iter().any(|segment| {
                    !segment.framerate.is_finite()
                        || segment.framerate == 0.0
                        || animations
                            .get(&segment.animation_id)
                            .is_none_or(|animation| {
                                animation.id != segment.animation_id || animation.num_frames == 0
                            })
                })
        }) || data.velocity.unwrap_or_default() != [0.; 3]
            || data.omega.unwrap_or_default() != [0.; 3]
            || data
                .animations
                .iter()
                .any(|segment| !animations[&segment.animation_id].position_frames.is_empty())
        {
            continue;
        }
        poses.insert(motion, cycle(motion)?);
    }
    Ok(poses)
}

#[test]
#[ignore = "requires approved client DATs via BACE_DAT_DIRECTORY"]
fn approved_rest_poses_require_stationary_cycles_and_explicit_ready_links() {
    use bace_dat::DatArchive;
    let directory = std::path::PathBuf::from(std::env::var_os("BACE_DAT_DIRECTORY").unwrap());
    let path = directory.join("client_portal.dat");
    assert_eq!(
        bace_dat::fingerprint(&path).unwrap(),
        "dc6e500ba22e6b186db7171e3f3345238b6444c85d798adc85e550973b8d12e4"
    );
    let mut dat = DatArchive::open(path).unwrap();
    let mut table = MotionTable::decode(&dat.read(0x0900_0001).unwrap()).unwrap();
    let mut animations = BTreeMap::new();
    for data in table
        .cycles
        .values()
        .chain(table.links.values().flat_map(|links| links.values()))
    {
        for segment in &data.animations {
            animations.entry(segment.animation_id).or_insert_with(|| {
                Animation::decode(&dat.read(segment.animation_id).unwrap()).unwrap()
            });
        }
    }
    let profile = |table: &MotionTable| {
        prepare_animated_locomotion(table, 0x8000_003d, &animations, 1.).unwrap()
    };
    // ACE 47edade3 MotionCommand.Kneel (0x13000092) is a one-shot action.
    assert_eq!(
        profile(&table).rest.keys().copied().collect::<Vec<_>>(),
        [
            0x4100_0012,
            0x4100_0013,
            0x4100_0014,
            0x4300_00f7,
            0x4300_013d,
            0x4300_013e,
            0x4300_013f
        ]
    );
    table
        .links
        .get_mut(&0x003d_0014)
        .unwrap()
        .remove(&0x4100_0003);
    table.cycles.get_mut(&0x003d_0013).unwrap().velocity = Some([1., 0., 0.]);
    table.cycles.remove(&0x003d_0012);
    let profile = profile(&table);
    assert_eq!(profile.rest.len(), 4);
    for motion in [0x4100_0012, 0x4100_0013, 0x4100_0014] {
        assert!(!profile.rest.contains_key(&motion));
    }
}
