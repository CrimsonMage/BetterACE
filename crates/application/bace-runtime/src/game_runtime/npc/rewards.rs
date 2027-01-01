//! Pinned ACE Player_Luminance.AddLuminance / SpendLuminance and Player_Xp.SpendXP.
//! Positive quest XP goes through the shared reward owner, not this stage.
use bace_replication::InventoryProjection;
use bace_simulation::NpcEffect;
use bace_wire::PropertyValue;

pub(super) fn append_reward<'a>(
    effect: &NpcEffect,
    text: &'a mut String,
    steps: &mut Vec<InventoryProjection<'a>>,
) -> Result<(), String> {
    let (property, available) = match effect {
        NpcEffect::Property { actor, change, .. }
            if change.family == bace_entity::PropertyFamily::Int64
                && matches!(change.stat, 6 | 7) =>
        {
            let value = match change.after {
                Some(bace_entity::PropertyValue::Int64(v)) => v,
                None => 0,
                _ => return Err("invalid Int64 luminance quality".into()),
            };
            // Player_Properties.UpdateProperty uses the public Int64 layout
            // for the owner's SetInt64Stat update, unlike EarnLuminance.
            steps.push(InventoryProjection::Property {
                item: *actor,
                property: change.stat,
                value: PropertyValue::Int64(value),
            });
            return Ok(());
        }
        NpcEffect::Experience { credit, .. } => (
            2,
            i64::try_from(credit.after_available).map_err(|_| "XP outside Int64")?,
        ),
        NpcEffect::Luminance { credit, .. } => {
            if credit.after.available > credit.before.available {
                let amount = credit.requested.to_string();
                text.push_str("You've earned ");
                for (index, digit) in amount.chars().enumerate() {
                    if index > 0 && (amount.len() - index).is_multiple_of(3) {
                        text.push(',');
                    }
                    text.push(digit);
                }
                text.push_str(" Luminance.");
                steps.push(InventoryProjection::System { text, chat_type: 0 });
            }
            (6, credit.after.available)
        }
        _ => return Ok(()),
    };
    steps.push(InventoryProjection::PrivateProperty {
        property,
        value: PropertyValue::Int64(available),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_character::{LuminanceCredit, LuminanceState};
    use bace_types::EntityId;

    #[test]
    fn quest_announces_requested_luminance_and_sends_clamped_balance_then_spend_is_private() {
        let mut credit = LuminanceCredit {
            before_revision: 1,
            after_revision: 2,
            before: LuminanceState {
                available: 100,
                maximum: 1000,
            },
            after: LuminanceState {
                available: 1000,
                maximum: 1000,
            },
            requested: 1200,
        };
        let mut text = String::new();
        let mut steps = vec![];
        append_reward(
            &NpcEffect::Luminance {
                actor: EntityId(1),
                credit,
            },
            &mut text,
            &mut steps,
        )
        .unwrap();
        assert!(matches!(
            steps.as_slice(),
            [
                InventoryProjection::System {
                    text: "You've earned 1,200 Luminance.",
                    chat_type: 0
                },
                InventoryProjection::PrivateProperty {
                    property: 6,
                    value: PropertyValue::Int64(1000)
                }
            ]
        ));
        credit.before = credit.after;
        credit.after.available = 900;
        credit.requested = 100;
        let mut steps = vec![];
        append_reward(
            &NpcEffect::Luminance {
                actor: EntityId(1),
                credit,
            },
            &mut text,
            &mut steps,
        )
        .unwrap();
        assert!(matches!(
            steps.as_slice(),
            [InventoryProjection::PrivateProperty {
                property: 6,
                value: PropertyValue::Int64(900)
            }]
        ));
    }
}
