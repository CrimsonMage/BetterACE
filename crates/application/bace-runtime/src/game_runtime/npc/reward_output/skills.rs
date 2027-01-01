//! GrantXP (Emote, ShareType.None) followed by HandleActionRaiseSkill.
use super::*;
use bace_wire::PropertyValue as V;

pub(super) fn append<'a>(
    ticket: &bace_simulation::NpcSkillResetTicket,
    text: &'a mut String,
    steps: &mut Vec<P<'a>>,
) -> Result<(), String> {
    let e = ticket.earned.as_ref().ok_or("missing skill award XP")?;
    let bace_gameplay_api::ProgressionTarget::Skill(id) = ticket.change.after.target else {
        return Err("invalid skill reward".into());
    };
    if !matches!(
        ticket.npc.effect,
        NpcEffect::Service(NpcOperation::Reward {
            kind: NpcRewardKind::SkillPoints,
            ..
        })
    ) {
        let name = bace_replication::skill_name(id).ok_or("missing reward skill name")?;
        text.push_str("You've earned ");
        let amount = e.credited.to_string();
        for (index, digit) in amount.chars().enumerate() {
            if index > 0 && (amount.len() - index).is_multiple_of(3) {
                text.push(',');
            }
            text.push(digit);
        }
        text.push_str(&format!(" experience in your {name} skill."));
        steps.push(P::System { text, chat_type: 0 });
    }
    let after = &e.services.after;
    let before = &e.services.before;
    steps.push(P::PrivateProperty {
        property: 1,
        value: V::Int64(after.total_experience as i64),
    });
    steps.push(P::PrivateProperty {
        property: 2,
        value: V::Int64(e.experience.after_available as i64),
    });
    if after.level != before.level {
        steps.push(P::PrivateProperty {
            property: 25,
            value: V::Int(after.level as i32),
        });
        if e.before_skill_credits != e.after_skill_credits {
            steps.push(P::PrivateProperty {
                property: 24,
                value: V::Int(ticket.change.available_skill_credits as i32),
            });
        }
    }
    steps.push(P::PrivateProperty {
        property: 2,
        value: V::Int64(ticket.change.available_experience as i64),
    });
    steps.push(P::Skill(ticket.change.after));
    Ok(())
}
