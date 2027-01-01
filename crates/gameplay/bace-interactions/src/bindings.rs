//! ACE Lifestone/Bindstone.ActOnUse eligibility and final-radius effects.
use crate::{PortalPosition, RecallError, RecallPolicy};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingKind {
    Lifestone,
    Allegiance,
    PkAltar,
    /// Player.HandleActionEnterPkLite uses the avatar itself.
    PkLite,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BindingEffect {
    pub kind: BindingKind,
    pub sanctuary: PortalPosition,
    pub stamina_after: Option<u32>,
}
pub fn check_binding(
    policy: &RecallPolicy,
    kind: BindingKind,
    allegiance: bool,
    permission: u32,
) -> Result<(), RecallError> {
    if !match kind {
        BindingKind::Lifestone => policy.lifestone_binding,
        BindingKind::Allegiance => policy.allegiance_binding,
        BindingKind::PkAltar | BindingKind::PkLite => return Err(RecallError::Invalid),
    } {
        return Err(RecallError::Disabled);
    }
    if kind == BindingKind::Allegiance {
        if !allegiance {
            return Err(RecallError::NoAllegiance);
        }
        if permission < 2 {
            return Err(RecallError::Invalid);
        }
    }
    Ok(())
}
pub fn complete_binding(
    kind: BindingKind,
    accepted_position: PortalPosition,
    within_use_radius: bool,
    stamina: u32,
) -> Result<BindingEffect, RecallError> {
    if matches!(kind, BindingKind::PkAltar | BindingKind::PkLite) {
        return Err(RecallError::Invalid);
    }
    accepted_position
        .validate()
        .map_err(|_| RecallError::Invalid)?;
    if !within_use_radius {
        return Err(RecallError::MovedTooFar);
    }
    Ok(BindingEffect {
        kind,
        sanctuary: accepted_position,
        stamina_after: (kind == BindingKind::Lifestone)
            .then(|| ((stamina as f32 / 2.).round_ties_even()) as u32),
    })
}

/// ACE PKModifier.CheckUseRequirements and ActOnUse at the project pin.
/// Altar animations move the object only. They never displace the avatar.
#[derive(Debug, Clone, PartialEq)]
pub struct PkAltar {
    pub modifier: i8,
    pub minimum_seconds: f64,
    pub success: AltarAnimation,
    pub failure: Option<AltarAnimation>,
    pub name: std::sync::Arc<str>,
    pub already: std::sync::Arc<str>,
    pub unavailable: std::sync::Arc<str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AltarAnimation {
    pub motion: u32,
    pub ticks: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PkResponse {
    EnteredLite,
    NotPermanentNpk,
    Busy,
    Olthoi,
    Advocate,
    Recovery,
    InUse,
    Disabled,
    LiteRestricted,
    Already,
    Dissonance,
    Changed(u32),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PkAccess {
    pub status: u32,
    pub level: u8,
    pub recovering: bool,
    pub busy: bool,
    pub olthoi: bool,
    pub advocate: bool,
    pub forced_server: bool,
    pub altar_busy: bool,
    pub elapsed_since_kill: Option<f64>,
}
impl PkAccess {
    pub fn enter_lite(self) -> Result<(), PkResponse> {
        if self.status != 2 || self.recovering {
            return Err(PkResponse::NotPermanentNpk);
        }
        if self.busy {
            return Err(PkResponse::Busy);
        }
        Ok(())
    }
}

impl PkAltar {
    pub fn valid(&self) -> bool {
        let valid_motion = |m: AltarAnimation| m.motion >> 24 == 0x10 && m.ticks <= 9000;
        matches!(self.modifier, -1 | 1)
            && (0.0..=u32::MAX as f64).contains(&self.minimum_seconds)
            && valid_motion(self.success)
            && self.failure.is_none_or(valid_motion)
            && [&self.name, &self.already, &self.unavailable]
                .iter()
                .all(|s| s.len() <= 4096)
    }

    pub fn activate(&self, player: PkAccess) -> Result<(AltarAnimation, PkResponse), PkResponse> {
        use PkResponse::*;
        if player.olthoi {
            return Err(Olthoi);
        }
        if player.level > 1 || player.forced_server {
            return Err(Disabled);
        }
        if player.status == 64 {
            return Err(LiteRestricted);
        }
        if player.busy {
            return Err(Busy);
        }
        if player.advocate {
            return Err(Advocate);
        }
        if player.recovering {
            return Err(Recovery);
        }
        if player.altar_busy {
            return Err(InUse);
        }
        match (player.level, self.modifier) {
            (1, -1)
                if player
                    .elapsed_since_kill
                    .is_some_and(|s| s < self.minimum_seconds) =>
            {
                self.failure.map(|m| (m, Dissonance)).ok_or(Dissonance)
            }
            (0, 1) => Ok((self.success, Changed(4))),
            (1, -1) => Ok((self.success, Changed(2))),
            _ => Err(Already),
        }
    }
}
