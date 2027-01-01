//! ACE 47edade3 EmoteManager.cs:96,223,397,1117. Select complete,
//! immediate Say and Say → GotoSet programs using independent draws.
use super::{NativeProgram, NativeTrigger, drop_stamp::ItemTrigger};
use bace_content::{Emote, EmoteAction, WeenieV1};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemContinuation {
    Direct(String),
    Cast(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemSpeech {
    draws: [u64; 2],
    pub template: u32,
    pub trigger: ItemTrigger,
    pub say: String,
    pub speaker: String,
    pub continuation: Option<ItemContinuation>,
}

fn literal(action: &EmoteAction) -> Option<&str> {
    action
        .message
        .as_deref()
        .filter(|v| !v.is_empty() && v.len() <= 1024 && !v.contains(['%', '\0']))
}

fn select(sets: &[Emote], category: u32, quest: Option<String>, draw: f64) -> Option<&Emote> {
    let trigger = NativeTrigger {
        category,
        quest,
        ..Default::default()
    };
    let row = &sets[NativeProgram::select_set(sets, &trigger, Some(draw)).ok()??];
    if row.vendor_type.is_some()
        || row.weenie_class_id.is_some()
        || row.style.is_some()
        || row.substyle.is_some()
        || row.min_health.is_some()
        || row.max_health.is_some()
        || row.quest.is_some() != trigger.quest.is_some()
        || !(0.0..=1.).contains(&row.probability)
        || row.actions.iter().any(|a| a.delay != 0.)
    {
        return None;
    }
    Some(row)
}

impl ItemSpeech {
    pub fn matches_source(&self, source: &WeenieV1) -> bool {
        let [draw, goto] = self.draws.map(f64::from_bits);
        Self::select(source, self.trigger, draw, goto).as_ref() == Some(self)
    }
    pub fn select(
        source: &WeenieV1,
        trigger: ItemTrigger,
        draw: f64,
        goto_draw: f64,
    ) -> Option<Self> {
        let sets = &source.properties.emotes;
        let set = select(sets, trigger as u32, None, draw)?;
        let [speech, tail @ ..] = set.actions.as_slice() else {
            return None;
        };
        if speech.r#type != 8 || speech.extent != 0. {
            return None;
        }
        let say = literal(speech)?.to_owned();
        let speaker = source
            .properties
            .strings
            .iter()
            .find(|p| p.id == 1)?
            .value
            .as_str();
        if speaker.is_empty() || speaker.len() > 256 || speaker.contains('\0') {
            return None;
        }
        let continuation = match tail {
            [] => None,
            [goto] if goto.r#type == 67 => {
                let branch = select(sets, 32, Some(literal(goto)?.to_owned()), goto_draw)?;
                let [action] = branch.actions.as_slice() else {
                    return None;
                };
                match action.r#type {
                    18 => Some(ItemContinuation::Direct(literal(action)?.to_owned())),
                    19 => Some(ItemContinuation::Cast(
                        u32::try_from(action.spell_id.filter(|v| *v > 0)?).ok()?,
                    )),
                    // ACE explicitly ignores AddCharacterTitle with Amount 0.
                    34 if action.amount == Some(0) => None,
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(Self {
            draws: [draw.to_bits(), goto_draw.to_bits()],
            template: source.weenie_id,
            trigger,
            say,
            speaker: speaker.to_owned(),
            continuation,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_missing_delayed_conditional_or_unhandled_goto_never_admits_say_alone() {
        let mut item = WeenieV1 {
            schema_version: 1,
            weenie_id: 6385,
            weenie_type: 6,
            class_name: "fixture".into(),
            last_modified: None,
            properties: Default::default(),
        };
        item.properties.strings.push(bace_content::Property {
            id: 1,
            value: "Sword".into(),
        });
        item.properties.emotes.push(Emote {
            category: 25,
            probability: 1.,
            actions: vec![
                EmoteAction {
                    r#type: 8,
                    message: Some("Odd".into()),
                    ..Default::default()
                },
                EmoteAction {
                    r#type: 67,
                    message: Some("branch".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let pick = |item: &WeenieV1| ItemSpeech::select(item, ItemTrigger::Wield, 0., 0.);
        assert!(pick(&item).is_none());
        item.properties.emotes.push(Emote {
            category: 32,
            quest: Some("Branch".into()),
            probability: 1.,
            actions: vec![EmoteAction {
                r#type: 34,
                amount: Some(0),
                ..Default::default()
            }],
            ..Default::default()
        });
        let program = pick(&item).unwrap();
        assert_eq!(program.continuation, None);
        assert!(program.matches_source(&item));
        item.properties.strings[0].value = "Changed".into();
        assert!(!program.matches_source(&item));
        item.properties.strings[0].value = "Sword".into();
        item.properties.emotes[1].actions[0].amount = Some(5);
        assert!(pick(&item).is_none());
        item.properties.emotes[1].actions[0] = EmoteAction {
            r#type: 19,
            spell_id: Some(2150),
            delay: 2.,
            ..Default::default()
        };
        assert!(pick(&item).is_none());
        item.properties.emotes[1].actions[0].delay = 0.;
        assert!(!program.matches_source(&item));
        assert_eq!(
            pick(&item).unwrap().continuation,
            Some(ItemContinuation::Cast(2150))
        );
        item.properties.emotes[1].style = Some(1);
        assert!(pick(&item).is_none());
        item.properties.emotes[1].style = None;
        item.properties.emotes[0].actions[0].message = Some("%n".into());
        assert!(pick(&item).is_none());
    }
}
