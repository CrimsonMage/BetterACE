//! ACE 47edade3 Scroll.ActOnUse and Player_Skills.CanReadScroll.
//! DAT power, not the displayed spell level, determines the training check.
use super::HealingKitError as E;
use bace_gameplay_api::SkillAdvancement as Advancement;
use bace_magic::MagicSchool;

#[derive(Clone, Debug)]
pub struct PreparedScroll {
    pub spell: u16,
    pub name: String,
    pub school: MagicSchool,
    pub power: u32,
    pub stance: Option<std::sync::Arc<bace_motion::PreparedMotionChain>>,
}

impl PreparedScroll {
    pub fn skill(&self) -> u32 {
        match self.school {
            MagicSchool::War => 34,
            MagicSchool::Life => 33,
            MagicSchool::Item => 32,
            MagicSchool::Creature => 31,
            MagicSchool::Void => 43,
        }
    }

    pub(crate) fn check_skill(&self, skill: Option<(Advancement, u32)>) -> Result<(), E> {
        if !(50..300).contains(&self.power) {
            return Ok(());
        }
        match skill {
            Some((Advancement::Trained | Advancement::Specialized, current)) => {
                if current < self.power - 50 {
                    Err(E::SchoolTooLow)
                } else {
                    Ok(())
                }
            }
            Some(_) => Err(E::SchoolUntrained),
            None => Err(E::Content),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ace_reading_power_and_training_boundaries() {
        let mut scroll = PreparedScroll {
            spell: 1,
            name: "Strength Other I".into(),
            school: MagicSchool::Creature,
            power: 49,
            stance: None,
        };
        let untrained = Some((Advancement::Untrained, 500));
        assert_eq!(scroll.check_skill(untrained), Ok(()));
        scroll.power = 50;
        assert_eq!(scroll.check_skill(untrained), Err(E::SchoolUntrained));
        assert_eq!(scroll.check_skill(Some((Advancement::Trained, 0))), Ok(()));
        scroll.power = 299;
        assert_eq!(
            scroll.check_skill(Some((Advancement::Specialized, 248))),
            Err(E::SchoolTooLow)
        );
        assert_eq!(
            scroll.check_skill(Some((Advancement::Trained, 249))),
            Ok(())
        );
        assert_eq!(scroll.check_skill(None), Err(E::Content));
        scroll.power = 300;
        assert_eq!(scroll.check_skill(untrained), Ok(()));
    }
}
