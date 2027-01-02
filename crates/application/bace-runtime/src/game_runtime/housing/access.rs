//! Pinned ACE Player_House.HandleAction{AddGuest,RemoveGuest,ModifyStorage,
//! GuestList} and Network/Structure/HouseAccess.cs. Names are display data.
//! Only a resolved character ID crosses into a durable permission proposal.
use super::*;
use bace_db_sqlite::{PlayerIdentityQuery, SqliteStore};
use bace_housing::HousingState;
use bace_wire::HousingAction as Action;

pub(super) const NO_DWELLING: &str = "no owned dwelling";
pub(super) struct Panel {
    names: BTreeMap<u32, String>,
    pub roommates: Vec<u32>,
    pub feedback: Option<String>,
}

impl Panel {
    pub(super) fn notice(text: String) -> Self {
        Self {
            names: BTreeMap::new(),
            roommates: vec![],
            feedback: Some(text),
        }
    }

    pub fn bitmask(state: &HousingState) -> u32 {
        let mut mask = if state.open {
            bace_wire::HAR_OPEN_HOUSE
        } else {
            0
        };
        if let Some(guest) = state
            .guests
            .iter()
            .find(|g| Some(g.player) == state.allegiance_monarch)
        {
            mask |= if guest.storage {
                bace_wire::HAR_ALLEGIANCE_STORAGE
            } else {
                bace_wire::HAR_ALLEGIANCE_GUESTS
            };
        }
        mask
    }

    pub fn guests(&self, state: &HousingState) -> Result<Vec<bace_wire::HouseGuest<'_>>, String> {
        state
            .guests
            .iter()
            .filter(|g| Some(g.player) != state.allegiance_monarch)
            .map(|g| {
                let name = self
                    .names
                    .get(&g.player.0)
                    .ok_or("missing house guest identity")?;
                Ok(bace_wire::HouseGuest {
                    id: g.player.0,
                    item_storage: g.storage,
                    name,
                })
            })
            .collect()
    }
}

pub(super) fn position(p: bace_wire::WirePosition) -> bace_interactions::PortalPosition {
    bace_interactions::PortalPosition {
        cell: p.cell,
        origin: p.origin,
        rotation: p.rotation,
    }
}

pub(super) async fn prepare(
    store: &SqliteStore,
    context: ActionContext,
    state: &HousingState,
    source: &source::Source,
    action: Action,
) -> Result<(Panel, HousingInteraction), String> {
    let owner = state.owner.ok_or(NO_DWELLING)?;
    let mut panel = Panel {
        names: BTreeMap::new(),
        roommates: store
            .players_for_account(context.account.0)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|p| p.object_id != owner.0 && p.delete_at.is_none())
            .map(|p| p.object_id)
            .collect(),
        feedback: None,
    };
    for chunk in state.guests.chunks(1024) {
        let ids = chunk.iter().map(|g| g.player.0).collect::<Vec<_>>();
        let players = store
            .lookup_player_identities(&ids)
            .await
            .map_err(|e| e.to_string())?;
        if players.len() != chunk.len() {
            return Err("missing house guest identity".into());
        }
        panel
            .names
            .extend(players.into_iter().map(|p| (p.object_id, p.name)));
    }
    // A repeated command must not advance the access generation and
    // invalidate a current storage view if the permissions are unchanged.
    let group = state.allegiance_monarch;
    let storage = group.is_some_and(|id| state.permits_allegiance(id, true));
    let repeated = match &action {
        Action::ModifyAllegianceGuestPermission(true) if group.is_some() => {
            Some("The monarchy already has access to your dwelling.".into())
        }
        Action::ModifyAllegianceGuestPermission(false) if group.is_none() => {
            Some("The monarchy did not have access to your dwelling.".into())
        }
        Action::ModifyAllegianceStoragePermission(true) if storage => {
            Some("The monarchy already has storage access in your dwelling.".into())
        }
        Action::ModifyAllegianceStoragePermission(false) if !storage => {
            Some("The monarchy did not have storage access to your dwelling.".into())
        }
        Action::ModifyAllegianceGuestPermission(true)
        | Action::ModifyAllegianceStoragePermission(true)
            if group.is_none() && state.guests.len() >= bace_housing::MAX_GUESTS =>
        {
            Some(format!(
                "Your guest list has already reached the maximum limit ({})",
                bace_housing::MAX_GUESTS
            ))
        }
        _ => None,
    };
    if repeated.is_some() {
        // Even a read of this status requires the owner and live membership.
        panel.feedback = repeated;
        return Ok((panel, HousingInteraction::OwnerAllegianceQuery));
    }
    let unchanged = match &action {
        Action::SetOpenHouseStatus(true) if state.open => "You already have an open house.",
        Action::SetOpenHouseStatus(false) if !state.open => {
            "Your house is already closed to the public."
        }
        Action::SetHooksVisibility(true) if state.hooks_visible => "Your hooks are set to visible.",
        Action::SetHooksVisibility(false) if !state.hooks_visible => {
            "Your hooks are set to invisible."
        }
        Action::AddAllStoragePermission
        | Action::RemoveAllStoragePermission
        | Action::RemoveAllPermanentGuests
            if state.guests.is_empty() && state.allegiance_monarch.is_none() =>
        {
            "Your house guest list is empty."
        }
        Action::AddAllStoragePermission if state.guests.iter().all(|g| g.storage) => {
            "Your house guests already have access to your storage."
        }
        Action::RemoveAllStoragePermission if state.guests.iter().all(|g| !g.storage) => {
            "Your house guests don't have storage access."
        }
        _ => "",
    };
    if !unchanged.is_empty() {
        panel.feedback = Some(unchanged.into());
        return Ok((panel, HousingInteraction::Query));
    }
    let (request, text) = match &action {
        Action::BootEveryone | Action::BootSpecificHouseGuest(_) => {
            let guest = if let Action::BootSpecificHouseGuest(name) = action {
                let player = store
                    .lookup_player_identity(&PlayerIdentityQuery::Name(name.trim().to_owned()))
                    .await
                    .map_err(|e| e.to_string())?;
                let Some(player) = player else {
                    panel.feedback = Some(format!("{name} is not online."));
                    return Ok((panel, HousingInteraction::Query));
                };
                if player.account_id == context.account.0 {
                    panel.feedback = Some("You cannot boot the owner of this dwelling.".into());
                    return Ok((panel, HousingInteraction::Query));
                }
                Some(EntityId(player.object_id))
            } else {
                None
            };
            return Ok((
                panel,
                HousingInteraction::Boot {
                    guest,
                    home: position(source.position),
                    destination: source.boot.map(position),
                },
            ));
        }
        Action::RequestFullGuestList => return Ok((panel, HousingInteraction::Query)),
        Action::AddPermanentGuest(name)
        | Action::RemovePermanentGuest(name)
        | Action::ChangeStoragePermission { name, .. } => {
            let player = store
                .lookup_player_identity(&PlayerIdentityQuery::Name(name.trim().to_owned()))
                .await
                .map_err(|e| e.to_string())?;
            let Some(player) = player else {
                panel.feedback = Some(format!("{name} not found"));
                return Ok((panel, HousingInteraction::Query));
            };
            if player.account_id == context.account.0 {
                panel.feedback = Some(match action {
                    Action::AddPermanentGuest(_) if player.object_id == context.actor.0 => {
                        "You already have access to your house.".into()
                    }
                    Action::AddPermanentGuest(_) => {
                        format!("{} is already on your guest list.", player.name)
                    }
                    Action::RemovePermanentGuest(_) => {
                        "You have permanent access to your house.".into()
                    }
                    _ => "You have permanent access to your house storage.".into(),
                });
                return Ok((panel, HousingInteraction::Query));
            }
            let guest = EntityId(player.object_id);
            let prior = state
                .guests
                .iter()
                .find(|g| g.player == guest)
                .map(|g| g.storage);
            let (request, text) = guest_request(&action, guest, &player.name, prior);
            if prior.is_none()
                && request.is_some()
                && state.guests.len() >= bace_housing::MAX_GUESTS
            {
                panel.feedback = Some(format!(
                    "Your guest list has already reached the maximum limit ({})",
                    bace_housing::MAX_GUESTS
                ));
                return Ok((panel, HousingInteraction::Query));
            }
            panel.names.insert(player.object_id, player.name);
            let Some(request) = request else {
                panel.feedback = Some(text);
                return Ok((panel, HousingInteraction::Query));
            };
            (request, text)
        }
        Action::ModifyAllegianceGuestPermission(enabled) => (
            Request::SetAllegianceGuest(*enabled),
            if *enabled {
                "You have granted your monarchy access to your dwelling."
            } else {
                "You have revoked access to your dwelling to your monarchy."
            }
            .into(),
        ),
        Action::ModifyAllegianceStoragePermission(enabled) => (
            Request::SetAllegianceStorage(*enabled),
            if *enabled {
                "You have granted your monarchy access to your storage."
            } else {
                "You have revoked storage access to your monarchy."
            }
            .into(),
        ),
        Action::SetOpenHouseStatus(open) => (
            Request::SetOpen(*open),
            if *open {
                "Your house is now open to the public."
            } else {
                "Your house is now closed to the public."
            }
            .into(),
        ),
        Action::SetHooksVisibility(visible) => (
            Request::SetHooksVisible(*visible),
            if *visible {
                "Your hooks are set to visible."
            } else {
                "Your hooks are set to invisible."
            }
            .into(),
        ),
        Action::AddAllStoragePermission => (
            Request::SetStorageOpen(true),
            "You grant item storage permission to all your guests".into(),
        ),
        Action::RemoveAllStoragePermission => (
            Request::ClearStorageGuests,
            "You remove item storage permission from all your guests".into(),
        ),
        Action::RemoveAllPermanentGuests => (
            Request::ClearGuests,
            "You have removed all the guests from your house.".into(),
        ),
        _ => return Err("unsupported housing access request".into()),
    };
    panel.feedback = Some(text);
    Ok((panel, HousingInteraction::Change(request, vec![])))
}

// ACE allows a storage grant to add its recipient as a new guest. Repeating
// an ordinary invitation must not downgrade an existing storage grant.
fn guest_request(
    action: &Action,
    guest: EntityId,
    name: &str,
    prior: Option<bool>,
) -> (Option<Request>, String) {
    match action {
        Action::AddPermanentGuest(_) if prior.is_some() => {
            (None, format!("{name} is already on your guest list."))
        }
        Action::AddPermanentGuest(_) => (
            Some(Request::SetGuest {
                guest,
                storage: false,
            }),
            format!("{name} has been added to your guest list."),
        ),
        Action::RemovePermanentGuest(_) if prior.is_some() => (
            Some(Request::RemoveGuest(guest)),
            format!("{name} removed from your guest list."),
        ),
        Action::ChangeStoragePermission { enabled: true, .. } if prior == Some(true) => (
            None,
            format!("{name} already has access to your home's storage."),
        ),
        Action::ChangeStoragePermission { enabled: true, .. } => (
            Some(Request::SetGuest {
                guest,
                storage: true,
            }),
            format!(
                "You have granted {name} access to your home's storage.  This is denoted by  the asterisk next to their name in the guest list."
            ),
        ),
        Action::ChangeStoragePermission { enabled: false, .. } if prior == Some(true) => (
            Some(Request::SetGuest {
                guest,
                storage: false,
            }),
            format!("{name} no longer has access to your house storage."),
        ),
        Action::ChangeStoragePermission { .. } => (
            None,
            format!(
                "{name} doesn't have access to your house{}.",
                if prior.is_some() { " storage" } else { "" }
            ),
        ),
        _ => (None, format!("{name} is not on your guest list.")),
    }
}

// Direct messages in ACE Player_House.HandleActionAddGuest, RemoveGuest
// and ModifyStorage. Capture the exact recipient session after confirmation.
pub(super) struct Notice {
    pub key: SessionKey,
    pub binding: CharacterBinding,
    pub bytes: Vec<u8>,
}

impl GameRuntime {
    pub(super) fn guest_notices(
        &self,
        work: &Pending,
        proposal: &bace_housing::HousingProposal,
    ) -> Result<VecDeque<Notice>, String> {
        use bace_housing::GuestChange::*;
        let prepared = work.prepared.as_ref().ok_or("missing access source")?;
        let actor = self
            .sessions
            .get(&work.key)
            .and_then(|s| s.loading.as_ref())
            .filter(|l| l.loaded.binding == work.binding)
            .map_or(prepared.owner_name.as_str(), |l| {
                l.loaded.player.player.name.as_str()
            });
        let mut notices = VecDeque::new();
        for (id, change) in proposal.guest_changes() {
            let Some((key, binding)) = self.players.entered_actor(id) else {
                continue;
            };
            let message = match change {
                Invited => "has added you to their house guest list.",
                InvitedWithStorage => "has granted you access to their house and storage.",
                StorageGranted => "has granted you access to their house storage.",
                StorageRevoked => "has revoked access to their house storage.",
                Removed => "has removed you from their house guest list.",
            };
            let bytes = bace_wire::ChatMessage::System {
                text: &format!("{actor} {message}"),
                chat_type: bace_wire::ChatMessageType::Broadcast as u32,
            }
            .encode()
            .map_err(|e| e.to_string())?;
            notices.push_back(Notice {
                key,
                binding,
                bytes,
            });
        }
        Ok(notices)
    }
}
