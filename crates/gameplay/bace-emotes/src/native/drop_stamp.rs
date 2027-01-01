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
    goto_draw: Option<u64>,
    direct: Option<String>,
    actions: Vec<ItemQuestAction>,
}
impl ItemQuestProgram {
    pub fn prepare(source: &WeenieV1, trigger: ItemTrigger) -> Option<Self> {
        Self::prepare_inner(source, trigger, None)
    }

    pub fn prepare_transition(source: &WeenieV1, trigger: ItemTrigger, draw: f64) -> Option<Self> {
        Self::prepare_inner(source, trigger, Some(draw))
    }

    pub fn matches_source(&self, source: &WeenieV1, trigger: ItemTrigger) -> bool {
        Self::prepare_inner(source, trigger, self.goto_draw.map(f64::from_bits)).as_ref()
            == Some(self)
    }

    pub fn direct(&self) -> Option<&str> {
        self.direct.as_deref()
    }

    fn prepare_inner(source: &WeenieV1, trigger: ItemTrigger, draw: Option<f64>) -> Option<Self> {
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
        let mut goto_draw = None;
        let mut direct = None;
        for (i, action) in row.actions.iter().enumerate() {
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
                // One tail Goto, with a single atomic message/stamp branch.
                67 if trigger == ItemTrigger::Pickup && i + 1 == row.actions.len() => {
                    let draw = draw?;
                    let (message, key) = pickup_branch(source, quest, draw)?;
                    goto_draw = Some(draw.to_bits());
                    direct = Some(message.to_owned());
                    ItemQuestAction::Stamp(key.to_owned())
                }
                _ => return None,
            });
        }
        Some(Self {
            template: source.weenie_id,
            trigger,
            threshold: f64::from(row.probability).to_bits(),
            actions,
            goto_draw,
            direct,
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

fn pickup_branch<'a>(source: &'a WeenieV1, name: &str, draw: f64) -> Option<(&'a str, &'a str)> {
    let trigger = super::NativeTrigger {
        category: 32,
        quest: Some(name.to_owned()),
        random: true,
        ..Default::default()
    };
    let sets = &source.properties.emotes;
    let index = super::NativeProgram::select_set(sets, &trigger, Some(draw)).ok()??;
    let set = &sets[index];
    let [text, stamp] = set.actions.as_slice() else {
        return None;
    };
    let message = text.message.as_deref()?;
    let key = stamp.message.as_deref()?;
    if !set.probability.is_finite()
        || set.probability > 1.
        || set.vendor_type.is_some()
        || set.weenie_class_id.is_some()
        || set.style.is_some()
        || set.substyle.is_some()
        || set.min_health.is_some()
        || set.max_health.is_some()
        || text.r#type != 13
        || stamp.r#type != 22
        || text.delay != 0.
        || stamp.delay != 0.
        || message.is_empty()
        || message.len() > 1024
        || message.contains(['%', '\0'])
        || key.is_empty()
        || key.len() > 256
        || key.contains(['%', '@', '\0'])
    {
        return None;
    }
    Some((message, key))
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
