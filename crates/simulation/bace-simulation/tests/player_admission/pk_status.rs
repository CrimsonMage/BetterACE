//! Pinned Player_Networking resets temporary PKLite before SendSelf and
//! schedules YouAreNonPKAgain three seconds later, except on a PKL server.
use super::*;

#[test]
fn pk_lite_login_reset_is_revisioned_and_the_private_notice_waits_three_seconds() {
    for pkl_server in [false, true] {
        let (mut kernel, mut input) = fixture();
        kernel
            .configure_world_policies(
                Default::default(),
                Default::default(),
                bace_interactions::PlayerDeathPolicy {
                    pkl_server,
                    ..Default::default()
                },
                32,
            )
            .unwrap();
        let binding = input.binding;
        let actor = binding.actor;
        input.state.death.as_mut().unwrap().pk_status = 64;
        input.portal_access.pk_status = 64;
        assert!(kernel.admit_player(input).is_ok());
        let status = if pkl_server { 64 } else { 2 };
        assert_eq!(kernel.player_death_state(actor).unwrap().pk_status, status);
        assert_eq!(
            kernel.world().combatant(actor).unwrap().death_pk_status(),
            Some(status)
        );
        assert_eq!(
            kernel.character(actor).unwrap().revision(),
            if pkl_server { 4 } else { 5 }
        );
        kernel.character_entered(binding).unwrap();
        for _ in 0..89 {
            kernel.step().unwrap();
        }
        assert!(kernel.take_player_death_event().is_none());
        kernel.step().unwrap();
        assert_eq!(
            kernel.take_player_death_event(),
            (!pkl_server).then_some(PlayerDeathEvent::PkStatus {
                actor,
                status: 2,
                origin: PkStatusOrigin::Login,
                recipient: Some(binding)
            })
        );
        kernel.step().unwrap();
        assert!(kernel.take_player_death_event().is_none());
    }
}
