//! ACE EmoteManager.OnDrop selects category 11. Only a single unconditional
//! StampQuest can join the inventory receipt without a script continuation.
use bace_content::WeenieV1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DropStamp {
    template: u32,
    quest: String,
}
impl DropStamp {
    pub fn prepare(source: &WeenieV1) -> Option<Self> {
        let mut candidates = source
            .properties
            .emotes
            .iter()
            .filter(|row| row.category == 11);
        let row = candidates.next()?;
        if candidates.next().is_some()
            || row.probability != 1.0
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
        if action.r#type != 22 || action.delay != 0.0 {
            return None;
        }
        let quest = action.message.as_ref()?;
        if quest.is_empty() || quest.len() > 256 || quest.contains(['%', '@', '\0']) {
            return None;
        }
        Some(Self {
            template: source.weenie_id,
            quest: quest.clone(),
        })
    }
    pub fn template(&self) -> u32 {
        self.template
    }
    pub fn quest(&self) -> &str {
        &self.quest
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
            DropStamp::prepare(&source).unwrap().quest(),
            "MemoryGameDroppedAxe"
        );
        source.properties.emotes.push(row.clone());
        assert!(DropStamp::prepare(&source).is_none());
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
            assert!(DropStamp::prepare(&source).is_none());
        }
    }
}
