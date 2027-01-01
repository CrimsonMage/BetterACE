//! ACE 47edade3, EmoteManager.DoVendorEmote chooses the requested subtype
//! followed by an independent vendor HeartBeat, even when the first missed.
use bace_content::{Emote, EmoteAction};
use bace_emotes::*;
use bace_gameplay_api::*;
use bace_types::EntityId;
use std::sync::Arc;

struct Draws(std::vec::IntoIter<f64>);
impl NativeEmoteHost for Draws {
    fn facts(&self, _: EntityId) -> Option<NpcActorFacts> {
        None
    }
    fn draw(&mut self) -> Result<f64, NpcFailure> {
        self.0.next().ok_or(NpcFailure::Unsupported)
    }
    fn query(&mut self, _: NpcContext, _: NpcQuery) -> Result<NpcQueryValue, NpcFailure> {
        Err(NpcFailure::Unsupported)
    }
    fn text(&mut self, _: NpcContext, _: &str, _: Option<&str>) -> Result<String, NpcFailure> {
        Err(NpcFailure::Unsupported)
    }
    fn execute(&mut self, _: NpcContext, _: NpcOperation) -> Result<NpcCompletion, NpcFailure> {
        Err(NpcFailure::Unsupported)
    }
}
fn manager(chains: usize, instructions: usize) -> NativeEmoteManager {
    let sets = (1..=5)
        .map(|vendor| Emote {
            category: 2,
            vendor_type: Some(vendor),
            probability: 0.5,
            actions: vec![
                EmoteAction {
                    r#type: 10,
                    delay: if vendor == 5 { 0.25 } else { 0. },
                    message: Some("Greetings".into()),
                    ..Default::default()
                };
                2
            ],
            ..Default::default()
        })
        .collect();
    NativeEmoteManager::new(Arc::new(
        NativeProgram::prepare(
            sets,
            NativeLimits {
                chains,
                instructions,
                ..Default::default()
            },
        )
        .unwrap(),
    ))
}
const CUSTOMER: NpcContext = NpcContext {
    source: EntityId(1),
    target: Some(EntityId(2)),
    operation: 100,
};
fn cue(vm: &mut NativeEmoteManager, vendor: i32, draws: Vec<f64>) -> Result<bool, NativeError> {
    vm.trigger(
        &NativeTrigger {
            category: 2,
            vendor: Some(vendor),
            ..Default::default()
        },
        CUSTOMER,
        5.,
        &mut Draws(draws.into_iter()),
    )
}
#[test]
fn vendor_chance_timing_and_target_are_independent_of_the_requested_subtype() {
    for vendor in 1..=4 {
        let mut vm = manager(2, 4);
        assert_eq!(cue(&mut vm, vendor, vec![0.45, 0.45]), Ok(true));
        let scheduled = vm.checkpoint().work;
        assert_eq!(scheduled.len(), 2);
        assert_eq!(
            (scheduled[0].set, scheduled[0].due),
            ((vendor - 1) as u32, 5.)
        );
        assert_eq!((scheduled[1].set, scheduled[1].due), (4, 5.25));
        assert!(scheduled.iter().all(|row| row.context == CUSTOMER));
        assert_eq!(cue(&mut vm, vendor, vec![]), Err(NativeError::Busy));
        assert_eq!(scheduled, vm.checkpoint().work);
    }
    for (first, second, sets) in [(0.5, 0.0, vec![4]), (0.0, 0.5, vec![1]), (0.5, 0.5, vec![])] {
        let mut vm = manager(2, 4);
        assert_eq!(cue(&mut vm, 2, vec![first, second]), Ok(!sets.is_empty()));
        assert_eq!(
            vm.checkpoint()
                .work
                .iter()
                .map(|row| row.set)
                .collect::<Vec<_>>(),
            sets
        );
    }
}
#[test]
fn other_categories_do_not_trigger_vendor_heartbeat_and_overload_never_admits_half_a_pair() {
    let mut short = manager(2, 3);
    let before = short.checkpoint();
    assert_eq!(cue(&mut short, 1, vec![0., 0.]), Err(NativeError::Capacity));
    assert_eq!(short.checkpoint(), before);
    let mut vm = manager(1, 4);
    let before = vm.checkpoint();
    assert_eq!(cue(&mut vm, 1, vec![0., 0.]), Err(NativeError::Capacity));
    assert_eq!(vm.checkpoint(), before);
    assert_eq!(
        vm.trigger(
            &NativeTrigger {
                category: 5,
                ..Default::default()
            },
            CUSTOMER,
            0.,
            &mut Draws(vec![0.].into_iter())
        ),
        Ok(false)
    );
    assert_eq!(cue(&mut vm, 5, vec![0.]), Ok(true));
    assert_eq!(vm.checkpoint().work.len(), 1);
}
