//! Source template qualities without a fake entity or a guessed source position.
use bace_content::WeenieV1;
use bace_interactions::{PortalError, PortalKind, PortalTemplate};
pub fn prepare_portal_template(template: &WeenieV1) -> Result<PortalTemplate, PortalError> {
    let integer = |id, default| {
        template
            .properties
            .ints
            .iter()
            .find(|p| p.id == id)
            .map_or(Ok(default), |p| {
                u32::try_from(p.value).map_err(|_| PortalError::Invalid)
            })
    };
    let kind = match template.weenie_type {
        7 => PortalKind::Portal,
        25 => PortalKind::Lifestone,
        _ => return Err(PortalError::WrongKind),
    };
    let restrictions = integer(111, 1)?;
    let flag = |id| {
        template
            .properties
            .bools
            .iter()
            .any(|p| p.id == id && p.value)
    };
    let result = PortalTemplate {
        template: template.weenie_id,
        original_template: template
            .properties
            .data_ids
            .iter()
            .find(|p| p.id == 49 && p.value != 0)
            .map(|p| p.value),
        kind,
        destination: template
            .properties
            .positions
            .iter()
            .find(|p| p.id == 2)
            .map(|p| super::position(&p.value)),
        minimum_level: integer(86, 0)?,
        maximum_level: integer(87, 0)?,
        restrictions,
        no_tie: restrictions & 0x20 != 0,
        ignore_pk_timer: flag(89),
        clears_recall_restriction: kind == PortalKind::Portal
            && clears_recall_restriction(template),
        account_requirement: integer(26, 0)?,
        advocate_only: flag(43),
        quest_restriction: template
            .properties
            .strings
            .iter()
            .find(|p| p.id == 37)
            .map(|p| std::sync::Arc::from(p.value.as_str())),
        use_radius: template
            .properties
            .floats
            .iter()
            .find(|p| p.id == 54)
            .map_or(-0.1, |p| p.value as f32),
    };
    result.validate()?;
    Ok(result)
}

// ACE Portal.OnPortal and EmoteManager SetBoolStat. The four academy exits
// use one always-selected Portal emote. Never infer graduation from the
// destination or the player's reported position.
fn clears_recall_restriction(template: &WeenieV1) -> bool {
    let mut portals = template
        .properties
        .emotes
        .iter()
        .filter(|e| e.category == 4);
    let Some(emote) = portals.next() else {
        return false;
    };
    if portals.next().is_some() || emote.probability != 1.0 || emote.quest.is_some() {
        return false;
    }
    let mut writes = emote
        .actions
        .iter()
        .filter(|a| a.r#type == 69 && a.stat == Some(107));
    writes
        .next()
        .is_some_and(|a| a.amount == Some(0) && a.delay == 0.0)
        && writes.next().is_none()
}
