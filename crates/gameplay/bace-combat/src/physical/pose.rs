//! ACE 47edade3 Player_Combat.GetDefenseStanceMod, Player.IsJumping and
//! Player_Tick.FastTick. Inputs come from accepted physics at contact.
use bace_gameplay_api::weapon_combat::PkStatus;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DefensePose {
    pub airborne: bool,
    pub moving: bool,
    pub forward_motion: u32,
}
impl DefensePose {
    pub fn modifier(self, player: bool, in_combat: bool, pk: PkStatus) -> f32 {
        if !player {
            return 1.;
        }
        if self.airborne && (self.moving || matches!(pk, PkStatus::Pk | PkStatus::PkLite)) {
            return 0.5;
        }
        if in_combat {
            return 1.;
        }
        match self.forward_motion {
            0x4100_0012 | 0x4300_00f7 => 0.4,
            0x4100_0013 | 0x4300_013d..=0x4300_013f => 0.3,
            0x4100_0014 => 0.2,
            _ => 1.,
        }
    }
}
