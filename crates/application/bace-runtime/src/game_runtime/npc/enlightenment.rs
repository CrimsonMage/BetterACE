//! Frozen player rewrite admitted with the certificate and NPC checkpoint.
use bace_simulation::NpcEnlightenmentSnapshot;
use bace_storage_codec::{PlayerSaveV6, QuestSaveV1};

pub(super) fn freeze_ceremony(
    player: &PlayerSaveV6,
    ceremony: &NpcEnlightenmentSnapshot,
    burden: u64,
) -> Result<PlayerSaveV6, String> {
    let mut player =
        crate::progression_saves::freeze_progression(player, ceremony.progression.state())
            .map_err(|error| format!("Enlightenment reset: {error:?}"))?;
    let contracts = crate::native_player::restore_contracts(&player).map_err(|e| e.to_string())?;
    crate::native_player::freeze_services(&mut player, &ceremony.services, &contracts)
        .map_err(|e| e.to_string())?;
    let properties = &mut player.player.entity.state.properties;
    properties
        .ints
        .retain(|p| !bace_character::ENLIGHTENMENT_CLEARED_INTS.contains(&p.id));
    properties.int64s.retain(|p| !matches!(p.id, 6 | 7));
    crate::game_inventory::set(
        &mut properties.ints,
        5,
        i32::try_from(burden).map_err(|_| "Enlightenment inventory burden overflow")?,
    );
    player.player.quests = ceremony
        .quests
        .iter()
        .map(|(name, progress)| QuestSaveV1 {
            name: name.clone(),
            completions: progress.completions as u32,
            last_completed: i64::from(progress.last_completed_seconds),
        })
        .collect();
    player.validate().map_err(|e| e.to_string())?;
    Ok(player)
}

pub(super) fn append_ceremony_output<'a>(
    ceremony: &NpcEnlightenmentSnapshot,
    steps: &mut Vec<bace_replication::InventoryProjection<'a>>,
) -> Result<(), String> {
    use bace_gameplay_api::ProgressionTarget;
    use bace_replication::InventoryProjection as P;
    use bace_wire::{ChatMessageType, PropertyValue};
    let progression = ceremony.progression.state();
    for progress in progression.traits() {
        let trait_ = progression
            .projection(progress.target)
            .ok_or("Enlightenment trait projection missing")?;
        steps.push(match progress.target {
            ProgressionTarget::Skill(id) if (1..=54).contains(&id) => P::Skill(trait_),
            ProgressionTarget::Skill(_) => continue,
            _ => P::FullAttributeOrVital(trait_),
        });
    }
    for property in [1, 2, 6, 7] {
        steps.push(P::PrivateProperty {
            property,
            value: PropertyValue::Int64(0),
        });
    }
    for property in bace_character::ENLIGHTENMENT_CLEARED_INTS
        .into_iter()
        .chain([337])
    {
        steps.push(P::PrivateProperty {
            property,
            value: PropertyValue::Int(0),
        });
    }
    for (property, value) in [
        (
            24,
            progression
                .available_skill_credits()
                .ok_or("Enlightenment credits missing")?,
        ),
        (25, 1),
        (390, ceremony.services.enlightenment),
    ] {
        steps.push(P::PrivateProperty {
            property,
            value: PropertyValue::Int(
                i32::try_from(value).map_err(|_| "Enlightenment property range")?,
            ),
        });
    }
    if let Some(title) = ceremony.title {
        super::reward_output::append_title(title, steps);
    }
    steps.push(P::System {
        text: "You have become enlightened and view the world with new eyes.",
        chat_type: ChatMessageType::Broadcast as u32,
    });
    Ok(())
}
