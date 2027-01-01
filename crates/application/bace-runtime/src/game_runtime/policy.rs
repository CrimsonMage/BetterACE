//! Pinned ACE Player.SetEphemeralValues, Player_Properties and PropertyManager
//! startup defaults. Authenticated account access is never taken from a packet.
use super::*;
#[derive(Clone, Copy, Debug)]
pub struct PlayerLoginPolicy {
    pub override_character_permissions: bool,
    pub require_spell_components: bool,
    pub safe_spell_components: bool,
    pub enforce_portal_maximum_level: bool,
}
impl Default for PlayerLoginPolicy {
    fn default() -> Self {
        Self {
            override_character_permissions: true,
            require_spell_components: true,
            safe_spell_components: false,
            enforce_portal_maximum_level: true,
        }
    }
}
impl PlayerLoginPolicy {
    fn staff_privileges(
        self,
        access: bace_auth::AccessLevel,
        flag: impl Fn(u32) -> bool,
        advocate_level: i32,
    ) -> bace_gameplay_api::staff::StaffPrivileges {
        let mut roles = if self.override_character_permissions {
            // A demoted account must not recover stale staff flags on login.
            // ACE Player.SetEphemeralValues preserves a quest-earned Advocate.
            let mut current = bace_auth::CharacterPrivileges::from_account(access);
            current.advocate |= flag(43) && flag(47);
            current
        } else {
            bace_auth::CharacterPrivileges {
                advocate: flag(47),
                sentinel: flag(46),
                envoy: flag(9005),
                developer: flag(45),
                admin: flag(44),
                psr: flag(97),
            }
        };
        roles.psr |= flag(43) && roles.advocate && advocate_level > 4;
        bace_gameplay_api::staff::StaffPrivileges {
            account_access: access as u8,
            advocate: roles.advocate,
            sentinel: roles.sentinel,
            envoy: roles.envoy,
            developer: roles.developer,
            admin: roles.admin,
            psr: roles.psr,
        }
    }

    pub fn prepare(
        self,
        loaded: &LoadedPlayer,
        account: &bace_auth::AccountRecord,
        created: Option<i64>,
        unix: u64,
    ) -> Result<crate::player_assets::PlayerColdPolicy, String> {
        if account.disabled || account.id != loaded.binding.account {
            return Err("cold player account authority mismatch".into());
        }
        let p = &loaded.player.player.entity.state.properties;
        let flag = |id, default| {
            p.bools
                .iter()
                .find(|v| v.id == id)
                .map_or(default, |v| v.value)
        };
        let integer = |id| p.ints.iter().find(|v| v.id == id).map(|v| v.value);
        let privileges = self.staff_privileges(
            account.access_level,
            |id| flag(id, false),
            integer(112).unwrap_or(0),
        );
        let level = u32::try_from(integer(25).ok_or("source player level missing")?)
            .map_err(|_| "negative player level")?;
        let pk_status =
            u32::try_from(integer(134).unwrap_or(2)).map_err(|_| "negative PK status")?;
        let age = created.is_some_and(|created| {
            created >= 0
                && (unix / 1000)
                    .checked_sub(created as u64)
                    .is_some_and(|seconds| seconds >= 15 * 86400)
        });
        Ok(crate::player_assets::PlayerColdPolicy {
            account_created_unix: created,
            staff: bace_gameplay_api::staff::StaffRegistration {
                binding: loaded.binding,
                privileges,
            },
            components_required: flag(68, true) && self.require_spell_components,
            safe_components: flag(20, false) || self.safe_spell_components,
            portal_access: bace_interactions::PortalAccess {
                level,
                pk_status,
                pk_recent: false,
                olthoi: integer(188).is_some_and(crate::player_assets::olthoi_heritage),
                vitae: loaded.player.enchantments.iter().any(|e| e.spell_id == 666),
                account_15_days: flag(127, false) || age,
                // ACE's default_subscription_level is one.
                entitlement: u32::try_from(integer(26).unwrap_or(1))
                    .map_err(|_| "negative subscription entitlement")?,
                advocate: privileges.advocate,
                quest_allowed: true,
                teleporting: false,
                recently_teleported: false,
                ignore_restrictions: flag(80, false),
                enforce_maximum_level: self.enforce_portal_maximum_level,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::PlayerLoginPolicy;
    use bace_auth::AccessLevel;

    // ACE 47edade3 Player.cs:171, HeritageGroup.cs:17–18,
    // PortalBitmask.cs:18–19 and Portal.cs:93,209–218.
    #[tokio::test]
    async fn login_heritage_controls_olthoi_portals_and_gateways() {
        use crate::game_inventory::set;
        use bace_interactions::{PortalError, PortalKind, PortalPosition, PortalTemplate};
        let (_cluster, _directory, mut runtime, key, binding) =
            crate::game_runtime::portals::tests::output_runtime().await;
        let session = &runtime.sessions[&key];
        let source = &session.loading.as_ref().unwrap().loaded;
        let mut loaded = crate::game_login::LoadedPlayer {
            key,
            binding,
            identity: source.identity,
            lease: source.lease,
            persisted_version: source.persisted_version,
            player: source.player.clone(),
            cached_experience: source.cached_experience,
            inventory: vec![],
            is_plussed: source.is_plussed,
        };
        let portal = |template, restrictions| PortalTemplate {
            template,
            original_template: None,
            kind: PortalKind::Portal,
            destination: Some(PortalPosition {
                cell: 1,
                origin: [0.; 3],
                rotation: [1., 0., 0., 0.],
            }),
            minimum_level: 0,
            maximum_level: 0,
            restrictions,
            no_tie: false,
            ignore_pk_timer: false,
            clears_recall_restriction: false,
            account_requirement: 0,
            advocate_only: false,
            quest_restriction: None,
            use_radius: 0.6,
        };
        // Invert CreatureType to ensure only HeritageGroup controls access.
        for (heritage, creature, only, excluded) in [
            (11, 1, Err(PortalError::OnlyOlthoi), Ok(())),
            (12, 31, Ok(()), Err(PortalError::OlthoiRestricted)),
            (13, 31, Ok(()), Err(PortalError::OlthoiRestricted)),
            (14, 1, Err(PortalError::OnlyOlthoi), Ok(())),
        ] {
            let ints = &mut loaded.player.player.entity.state.properties.ints;
            set(ints, 25, 1);
            set(ints, 188, heritage);
            set(ints, 2, creature);
            let access = PlayerLoginPolicy::default()
                .prepare(&loaded, &session.account, None, 0)
                .unwrap()
                .portal_access;
            assert_eq!(portal(1, 0x40).check(access), only, "heritage {heritage}");
            assert_eq!(
                portal(1, 0x80).check(access),
                excluded,
                "heritage {heritage}"
            );
            assert_eq!(
                portal(1955, 1).check(access),
                excluded,
                "heritage {heritage}"
            );
            assert_eq!(portal(1, 1).check(access), Ok(()));
        }
        runtime.quiesce(std::time::Duration::ZERO).unwrap();
    }

    #[test]
    fn staff_pk_permissions_drop_stale_staff_flags_but_preserve_quest_advocates() {
        let policy = PlayerLoginPolicy::default();
        let stale = |id| matches!(id, 44..=47 | 97 | 9005);
        let player = policy.staff_privileges(AccessLevel::Player, stale, 5);
        assert_eq!(player, Default::default());
        assert!(!player.allows(4, false));
        assert!(!player.allows(4, true));
        let envoy = policy.staff_privileges(AccessLevel::Envoy, stale, 5);
        assert!(envoy.envoy && envoy.sentinel);
        assert!(!envoy.allows(4, false));
        assert!(!envoy.map_teleport());
        let dev = policy.staff_privileges(AccessLevel::Developer, stale, 5);
        assert!(dev.allows(4, false));
        assert!(!dev.allows(5, false));
        let quest = policy.staff_privileges(AccessLevel::Player, |id| matches!(id, 43 | 47), 5);
        assert!(quest.advocate && quest.psr);
        assert!(!quest.allows(4, false));
        let configured = PlayerLoginPolicy {
            override_character_permissions: false,
            ..policy
        }
        .staff_privileges(AccessLevel::Player, stale, 0);
        assert!(configured.allows(4, false));
        assert!(!configured.allows(4, true));
    }
}
