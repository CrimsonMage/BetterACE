//! Private friend updates and full lists respect appear-offline.
use super::*;

impl Kernel {
    pub(super) fn emit_friend_entry(
        &mut self,
        recipient: EntityId,
        actor: EntityId,
        kind: u32,
    ) -> Result<(), E> {
        if self.social.events.len() >= self.social.capacity {
            return Err(E::Capacity);
        }
        let p = self.social.directory.presence(actor).ok_or(E::Missing)?;
        self.social.events.push_back(SocialEvent::Friends {
            recipient,
            kind,
            entries: vec![SocialFriend {
                character: actor,
                name: p.identity.name.clone(),
                online: p.online && !p.appear_offline,
            }],
        });
        Ok(())
    }
    pub(in crate::kernel) fn emit_friends(&mut self, actor: EntityId, kind: u32) -> Result<(), E> {
        if self.social.events.len() >= self.social.capacity {
            return Err(E::Capacity);
        }
        let prefs = self.social.directory.preferences(actor).ok_or(E::Missing)?;
        let entries = prefs
            .friends
            .iter()
            .map(|id| self.social.directory.presence(*id).ok_or(E::Missing))
            .map(|p| {
                let p = p?;
                Ok(SocialFriend {
                    character: p.identity.character,
                    name: p.identity.name.clone(),
                    online: p.online && !p.appear_offline,
                })
            })
            .collect::<Result<Vec<_>, E>>()?;
        self.social.events.push_back(SocialEvent::Friends {
            recipient: actor,
            kind,
            entries,
        });
        Ok(())
    }
}
