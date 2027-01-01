//! ACE 47edade3 EmoteManager.Execute, Fellowship.BroadcastToFellow/TellFellow
//! and PlayerManager.BroadcastToChannelFromEmote. Select once at handoff
//! from the simulation. Network pressure cannot expand the audience.
use super::Kernel;
use bace_gameplay_api::{NpcOperation, NpcTextKind as Text};

impl Kernel {
    pub(in crate::kernel) fn bind_npc_audience(&self, notice: &mut crate::NpcNotification) {
        let NpcOperation::Text { kind, .. } = &notice.operation else {
            return;
        };
        let entered = |actor| self.characters.entered_binding(actor);
        let recipients: Vec<_> = match kind {
            Text::FellowTell | Text::FellowBroadcast => notice
                .context
                .target
                .and_then(|actor| self.fellowships.membership(actor))
                .into_iter()
                .flat_map(|group| group.members().iter().copied())
                .filter_map(entered)
                .collect(),
            Text::Act | Text::World | Text::Admin => self
                .social
                .directory
                .online()
                .filter(|&actor| match kind {
                    Text::Act => self.social_in_range(notice.context.source, actor, 30.0),
                    Text::Admin => self.social.directory.receives_admin_emote(actor),
                    _ => true,
                })
                .filter_map(entered)
                .collect(),
            _ => return,
        };
        notice.audience = Some(recipients.into());
    }
}
