//! ACE 47edade3 GameActionChannelList/Index and GameEventChannelList/Index.
//! Resolve roles from the authenticated session and reject combined channel
//! flags before any online names are selected.
use super::{E, EntityId, Kernel, SocialEvent};
use bace_gameplay_api::staff::StaffPrivileges;

impl Kernel {
    pub(super) fn request_channel_directory(
        &mut self,
        actor: EntityId,
        channel: Option<u32>,
    ) -> Result<(), E> {
        let registration = self.staff.registration(actor).ok_or(E::Forbidden)?;
        let binding = registration.binding;
        if self.characters.entered_binding(actor) != Some(binding) {
            return Err(E::Forbidden);
        }
        let role = registration.privileges;
        let event = if let Some(channel) = channel {
            if !can_list(role, channel) {
                return Err(E::Forbidden);
            }
            let directory = &self.social.directory;
            let names = directory
                .online()
                .filter_map(|id| {
                    let presence = directory.presence(id)?;
                    let prefs = directory.preferences(id)?;
                    let subscribed = match channel {
                        4 => directory.receives_audit(id),
                        2 => directory.receives_admin_emote(id),
                        _ => {
                            prefs.channels.contains(&channel)
                                || prefs
                                    .active_channels
                                    .is_some_and(|mask| mask as u32 & channel != 0)
                        }
                    };
                    (subscribed && bace_social::legal_legacy_channel(presence.access, channel))
                        .then(|| presence.identity.name.clone())
                })
                .take(4097)
                .collect::<Vec<_>>();
            if names.len() > 4096 {
                return Err(E::Capacity);
            }
            SocialEvent::ChannelList { binding, names }
        } else {
            SocialEvent::ChannelIndex {
                binding,
                lists: index(role)?,
            }
        };
        self.social.events.push_back(event);
        Ok(())
    }
}

fn can_list(role: StaffPrivileges, channel: u32) -> bool {
    (role.account_access != 0 || role.advocate)
        && bace_social::legal_legacy_channel(
            role.account_access.max(u8::from(role.advocate)),
            channel,
        )
}

fn index(role: StaffPrivileges) -> Result<Vec<Vec<String>>, E> {
    if !(role.admin || role.developer || role.psr) {
        return Err(E::Forbidden);
    }
    let mut lists = Vec::new();
    if role.admin {
        lists.push(
            [
                "Abuse", "Admin", "Audit", "Av1", "Av2", "Av3", "Sentinel", "Help",
            ]
            .map(String::from)
            .into(),
        );
    }
    if role.developer || role.sentinel {
        lists.push(
            ["Abuse", "Audit", "Av1", "Av2", "Av3", "Sentinel", "Help"]
                .map(String::from)
                .into(),
        );
    }
    if role.advocate {
        lists.push(
            ["Abuse", "Av1", "Av2", "Av3", "Help"]
                .map(String::from)
                .into(),
        );
    }
    Ok(lists)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn channel_directory_permissions_and_index_order() {
        let player = StaffPrivileges::default();
        assert_eq!(index(player), Err(E::Forbidden));
        assert!(!can_list(player, 1024));
        let sentinel = StaffPrivileges {
            account_access: 2,
            sentinel: true,
            ..player
        };
        assert!(can_list(sentinel, 4));
        assert!(!can_list(sentinel, 2));
        assert!(!can_list(sentinel, 0));
        assert!(!can_list(sentinel, 4 | 8));
        let admin = StaffPrivileges {
            account_access: 5,
            admin: true,
            advocate: true,
            ..sentinel
        };
        assert!(can_list(admin, 2));
        let lists = index(admin).unwrap();
        assert_eq!(
            lists[0],
            [
                "Abuse", "Admin", "Audit", "Av1", "Av2", "Av3", "Sentinel", "Help"
            ]
        );
        assert_eq!(
            lists[1],
            ["Abuse", "Audit", "Av1", "Av2", "Av3", "Sentinel", "Help"]
        );
        assert_eq!(lists[2], ["Abuse", "Av1", "Av2", "Av3", "Help"]);
    }
}
