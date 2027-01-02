use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

impl GameRuntime {
    pub(in crate::game_runtime::staff) fn quest_report(
        &mut self,
        context: ActionContext,
        rows: &[(String, i32, u32)],
        limits: BatchLimits,
    ) -> Result<(), String> {
        let lines = if rows.is_empty() {
            vec!["Quest list is empty.".to_owned()]
        } else {
            rows.iter()
                .filter_map(|(key, solves, last)| {
                    let name = key.to_lowercase();
                    // QuestManager.GetQuestName strips the comment only for
                    // lookup. Keep the complete saved key in plugin output.
                    let lookup = name.split_once('@').map_or(name.as_str(), |(key, _)| key);
                    let quest = self.staff.quest_reports.get(lookup)?;
                    let message = quest.message.as_deref().unwrap_or_default();
                    Some(format!(
                        "{name} - {solves} solves ({last})\"{message}\" {} {}",
                        quest.max_solves, quest.min_delta
                    ))
                })
                .collect()
        };
        self.player_text(context, lines, limits)
    }

    /// ACE only displays a URL to the caller. No request is sent. Never
    /// use a player-supplied GUID to access an unobserved object.
    pub(super) fn report_url(
        &self,
        key: SessionKey,
        snapshot: &bace_simulation::PlayerReadSnapshot,
        args: &[String],
    ) -> Option<String> {
        let player = &self
            .sessions
            .get(&key)?
            .loading
            .as_ref()?
            .loaded
            .player
            .player;
        let category = match args.first()?.to_ascii_lowercase().as_str() {
            "creature" => "Creature",
            "npc" => "NPC",
            "item" => "Item",
            "quest" => "Quest",
            "recipe" => "Recipe",
            "landblock" => "Landblock",
            "mechanic" => "Mechanic",
            "code" => "Code",
            _ => "Other",
        };
        let mut fields = vec![
            ("sn", self.bootstrap.config.world_name.clone()),
            ("c", player.name.clone()),
            ("st", "BetterACE".to_owned()),
            ("sv", env!("CARGO_PKG_VERSION").to_owned()),
            ("cg", category.to_owned()),
        ];
        if matches!(category, "Creature" | "NPC" | "Item")
            && let Some(selection) = snapshot.target_selection()
            && let Some(id) = selection
                .health
                .or(selection.mana)
                .or(selection.current_appraisal)
        {
            let template = snapshot
                .items()
                .iter()
                .find(|item| item.id == id)
                .map(|item| item.template)
                .or_else(|| self.visibility.service.known_object_template(key, id));
            if let Some(template) = template {
                fields.push(("w", template.to_string()));
                fields.push(("g", format!("0x{:08X}", id.0)));
            }
        }
        let world = snapshot.world();
        let p = world.position;
        let half = world.heading * 0.5;
        fields.push((
            "l",
            format!(
                "0x{:08X} [{:.6} {:.6} {:.6}] {:.6} 0.000000 0.000000 {:.6}",
                world.cell.0,
                p.x,
                p.y,
                p.z,
                half.cos(),
                half.sin()
            ),
        ));
        fields.push(("i", args[1..].join(" ").trim().to_owned()));
        let params = fields
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(name, value)| format!("{name}={}", STANDARD.encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        let text = format!(
            "\n\n\n\nBug Report - Copy and Paste the following URL into your browser to submit a bug report\n-=-\nhttps://www.accpp.net/bug?{params}\n-=-\n\n\n\n\n"
        );
        (text.len() <= 3950).then_some(text)
    }
}
