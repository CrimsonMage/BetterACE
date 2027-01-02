//! ACE 47edade3 Player_House.HandleActionDoAllegianceHouseAction.
//! The officer command never reads or discloses the owner's personal guest list.
use super::*;
use bace_gameplay_api::HousingRejection;
use bace_wire::{GroupAction, GroupRequest, HouseType, WeenieError};

pub(super) const WRONG_TYPE: &str = "allegiance house is not a mansion or villa";
const HELP: &str = "Note: You may substitute a forward slash(/) for the at symbol(@).\n\
@allegiance house guest open - Adds your allegiance to the allegiance house guest list.\n\
@allegiance house guest close - Removes your allegiance from the allegiance house guest list.\n\
@allegiance house storage open - Adds your allegiance to the allegiance house storage list.\n\
@allegiance house storage close - Removes your allegiance from the allegiance house storage list.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Status,
    Guests(bool),
    Storage(bool),
}

pub(super) fn decode(payload: &[u8]) -> Result<Action, String> {
    let request = GroupRequest::decode(GameActionType::DoAllegianceHouseAction, payload, 4, 0)
        .map_err(|e| format!("allegiance dwelling action: {e:?}"))?;
    match request.action {
        GroupAction::House(1) => Ok(Action::Status),
        GroupAction::House(2) => Ok(Action::Guests(true)),
        GroupAction::House(3) => Ok(Action::Guests(false)),
        GroupAction::House(4) => Ok(Action::Storage(true)),
        GroupAction::House(5) => Ok(Action::Storage(false)),
        _ => Err("unknown allegiance dwelling action".into()),
    }
}

pub(super) fn error(work: &Pending) -> WeenieError {
    match work.rejection {
        Some(HousingRejection::AccessDenied) => WeenieError::YouAreNotInAllegiance,
        Some(HousingRejection::NotOwner) => WeenieError::YouDoNotHaveAuthorityInAllegiance,
        _ if work.failure.as_deref() == Some(WRONG_TYPE) => {
            WeenieError::YourMonarchsHouseIsNotAMansionOrVilla
        }
        _ if work.failure.as_deref() == Some(access::NO_DWELLING) => {
            WeenieError::YourMonarchDoesNotOwnAMansionOrVilla
        }
        _ => WeenieError::BadParam,
    }
}

pub(super) fn prepare(
    action: Action,
    monarch: EntityId,
    kind: HouseType,
    state: &bace_housing::HousingState,
) -> Result<(access::Panel, HousingInteraction), String> {
    if state.owner != Some(monarch) {
        return Err(access::NO_DWELLING.into());
    }
    if !matches!(kind, HouseType::Villa | HouseType::Mansion) {
        return Err(WRONG_TYPE.into());
    }
    let guest = state.permits_allegiance(monarch, false);
    let storage = state.permits_allegiance(monarch, true);
    let full = state.guests.len() >= bace_housing::MAX_GUESTS && !guest;
    let query = |text: String| {
        Ok((
            access::Panel::notice(text),
            HousingInteraction::AllegianceQuery,
        ))
    };
    let (storage, enabled, text) = match action {
        Action::Status => {
            let status = if storage {
                "Your monarchy currently has guest and storage access to allegiance housing."
            } else if guest {
                "Your monarchy currently has guest access to allegiance housing."
            } else {
                "Your monarchy currently does not have guest or storage access to allegiance housing."
            };
            return query(format!("{HELP}\n{status}"));
        }
        Action::Guests(true) if guest => {
            return query("The monarchy already has access to the allegiance dwelling.".into());
        }
        Action::Guests(false) if !guest => {
            return query(
                "The monarchy already does not have access to the allegiance dwelling.".into(),
            );
        }
        Action::Storage(true) if storage => {
            return query(
                "The monarchy already has storage access in the allegiance dwelling.".into(),
            );
        }
        Action::Storage(false) if !storage => {
            return query(
                "The monarchy already does not have storage access to the allegiance dwelling."
                    .into(),
            );
        }
        Action::Guests(true) | Action::Storage(true) if full => {
            return query(format!(
                "The allegiance house guest list has already reached the maximum limit ({})",
                bace_housing::MAX_GUESTS
            ));
        }
        Action::Guests(true) => (
            false,
            true,
            "You have granted your monarchy access to the allegiance dwelling.",
        ),
        Action::Guests(false) => (
            false,
            false,
            "You have revoked allegiance access to the allegiance dwelling.",
        ),
        Action::Storage(true) => (
            true,
            true,
            "You have granted your monarchy access to allegiance storage.",
        ),
        Action::Storage(false) => (
            true,
            false,
            "You have revoked your monarchy's access to the allegiance housing storage.",
        ),
    };
    Ok((
        access::Panel::notice(text.into()),
        HousingInteraction::Change(
            Request::AllegianceHouse {
                house: state.house,
                storage,
                enabled,
            },
            vec![],
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_only_monarch_row_reports_status_without_granting_storage() {
        use bace_housing::{HouseGuest, HousingState};
        let monarch = EntityId(7);
        let state = HousingState {
            house: EntityId(0x7000_0001),
            revision: 1,
            owner: Some(monarch),
            allegiance_monarch: Some(monarch),
            generation: 1,
            purchased_at: 1,
            period_start: 1,
            rent_due: 2,
            interval_seconds: 30 * 86400,
            maintenance_free: false,
            open: false,
            storage_open: false,
            hooks_visible: true,
            guests: vec![HouseGuest {
                player: monarch,
                storage: false,
            }],
            rent: vec![],
        };
        assert!(matches!(
            prepare(Action::Status, monarch, HouseType::Apartment, &state),
            Err(reason) if reason == WRONG_TYPE
        ));
        assert!(matches!(
            prepare(Action::Status, EntityId(8), HouseType::Villa, &state),
            Err(reason) if reason == access::NO_DWELLING
        ));
        for kind in [HouseType::Villa, HouseType::Mansion] {
            let (panel, result) = prepare(Action::Status, monarch, kind, &state).unwrap();
            assert!(matches!(result, HousingInteraction::AllegianceQuery));
            assert!(
                panel
                    .feedback
                    .unwrap()
                    .ends_with("Your monarchy currently has guest access to allegiance housing.")
            );
            for repeated in [Action::Guests(true), Action::Storage(false)] {
                let (_, result) = prepare(repeated, monarch, kind, &state).unwrap();
                assert!(matches!(result, HousingInteraction::AllegianceQuery));
            }
            let (_, result) = prepare(Action::Storage(true), monarch, kind, &state).unwrap();
            assert!(matches!(result, HousingInteraction::Change(
                Request::AllegianceHouse { house, storage:true, enabled:true }, payments
            ) if house == state.house && payments.is_empty()));
        }
    }

    #[test]
    fn action_numbering_and_width_follow_official_allegiance_house_action() {
        for (code, action) in [
            (1u32, Action::Status),
            (2, Action::Guests(true)),
            (3, Action::Guests(false)),
            (4, Action::Storage(true)),
            (5, Action::Storage(false)),
        ] {
            assert_eq!(decode(&code.to_le_bytes()), Ok(action));
        }
        for bytes in [
            &[0, 0, 0, 0][..],
            &[6, 0, 0, 0],
            &[1, 0, 0],
            &[1, 0, 0, 0, 0],
        ] {
            assert!(decode(bytes).is_err());
        }
    }
}
