//! ACE EmoteManager.OnDrop, OnPickup and equipment triggers. Admission is
//! all-or-nothing: an unsupported continuation cannot leave a partial award.
use bace_content::WeenieV1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemTrigger {
    Pickup = 10,
    Drop = 11,
    Wield = 25,
    Unwield = 26,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemQuestAction {
    Stamp(String),
    Erase(String),
}
impl ItemQuestAction {
    pub fn name(&self) -> &str {
        match self {
            Self::Stamp(name) | Self::Erase(name) => name,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemQuestProgram {
    template: u32,
    trigger: ItemTrigger,
    threshold: u64,
    actions: Vec<ItemQuestAction>,
}
impl ItemQuestProgram {
    pub fn prepare(source: &WeenieV1, trigger: ItemTrigger) -> Option<Self> {
        let mut candidates = source
            .properties
            .emotes
            .iter()
            .filter(|row| row.category == trigger as i32);
        let row = candidates.next()?;
        if candidates.next().is_some()
            || !row.probability.is_finite()
            || row.probability <= 0.0
            || row.probability != 1.0
                && !matches!(trigger, ItemTrigger::Wield | ItemTrigger::Unwield)
            || row.quest.is_some()
            || row.vendor_type.is_some()
            || row.weenie_class_id.is_some()
            || row.style.is_some()
            || row.substyle.is_some()
            || row.min_health.is_some()
            || row.max_health.is_some()
            || !(1..=16).contains(&row.actions.len())
        {
            return None;
        }
        let mut actions = Vec::with_capacity(row.actions.len());
        for action in &row.actions {
            let quest = action.message.as_ref()?;
            if action.delay != 0.0
                || quest.is_empty()
                || quest.len() > 256
                || quest.contains(['%', '@', '\0'])
            {
                return None;
            }
            actions.push(match action.r#type {
                22 => ItemQuestAction::Stamp(quest.clone()),
                31 => ItemQuestAction::Erase(quest.clone()),
                _ => return None,
            });
        }
        Some(Self {
            template: source.weenie_id,
            trigger,
            threshold: f64::from(row.probability).to_bits(),
            actions,
        })
    }
    pub fn selected(&self, draw: f64) -> bool {
        (0.0..1.0).contains(&draw) && f64::from_bits(self.threshold) > draw
    }
    pub fn template(&self) -> u32 {
        self.template
    }
    pub fn trigger(&self) -> ItemTrigger {
        self.trigger
    }
    pub fn actions(&self) -> &[ItemQuestAction] {
        &self.actions
    }
}

impl super::NativeProgram {
    /// ACE OnPickup → PopUp. Mixed programs need a shared action timeline.
    pub fn pickup_popup(source: &bace_content::WeenieV1) -> Option<(std::time::Duration, &str)> {
        let mut rows = source.properties.emotes.iter().filter(|e| e.category == 10);
        let row = rows.next()?;
        if rows.next().is_some()
            || row.probability != 1.
            || row.quest.is_some()
            || row.vendor_type.is_some()
            || row.weenie_class_id.is_some()
            || row.style.is_some()
            || row.substyle.is_some()
            || row.min_health.is_some()
            || row.max_health.is_some()
        {
            return None;
        }
        let [action] = row.actions.as_slice() else {
            return None;
        };
        let message = action.message.as_deref()?;
        if action.r#type != 68
            || !(0.0..=60.0).contains(&action.delay)
            || message.is_empty()
            || message.len() > 1024
            || message.contains(['%', '\0'])
        {
            return None;
        }
        Some((
            std::time::Duration::from_secs_f64(f64::from(action.delay)),
            message,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bace_content::{Emote, EmoteAction};

    #[test]
    fn drop_stamp_rejects_partial_conditional_and_delayed_scripts() {
        let row = Emote {
            category: 11,
            probability: 1.0,
            actions: vec![EmoteAction {
                r#type: 22,
                message: Some("MemoryGameDroppedAxe".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut source = WeenieV1 {
            schema_version: 1,
            weenie_id: 29613,
            class_name: "memorygameaxe".into(),
            weenie_type: 1,
            last_modified: None,
            properties: Default::default(),
        };
        source.properties.emotes = vec![row.clone()];
        assert_eq!(
            ItemQuestProgram::prepare(&source, ItemTrigger::Drop)
                .unwrap()
                .actions()[0]
                .name(),
            "MemoryGameDroppedAxe"
        );
        source.properties.emotes.push(row.clone());
        assert!(ItemQuestProgram::prepare(&source, ItemTrigger::Drop).is_none());
        for index in 0..6 {
            let mut rejected = row.clone();
            match index {
                0 => rejected.actions[0].delay = 0.1,
                1 => rejected.actions.push(EmoteAction {
                    r#type: 67,
                    ..Default::default()
                }),
                2 => rejected.category = 10,
                3 => rejected.probability = 0.5,
                4 => rejected.quest = Some("condition".into()),
                _ => rejected.actions[0].message = Some("%mn".into()),
            }
            source.properties.emotes = vec![rejected];
            assert!(ItemQuestProgram::prepare(&source, ItemTrigger::Drop).is_none());
        }
    }
}
