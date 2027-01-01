//! ACE 47edade3 EmoteManager.GetEmoteSet lines 1547–1553 takes the
//! smallest threshold strictly above the random draw, without normalizing.
use bace_content::Emote;
use bace_emotes::{NativeLimits, NativeProgram, NativeTrigger};

fn program(values: &[f32]) -> Result<NativeProgram, bace_emotes::NativeError> {
    NativeProgram::prepare(
        values
            .iter()
            .map(|&probability| Emote {
                category: 7,
                probability,
                ..Default::default()
            })
            .collect(),
        NativeLimits::default(),
    )
}

#[test]
fn authored_thresholds_above_one_keep_their_order() {
    let trigger = NativeTrigger {
        category: 7,
        ..Default::default()
    };
    let cases = program(&[100., 16., 8., 0.5]).unwrap();
    assert_eq!(cases.select(&trigger, Some(0.25)), Ok(Some(3)));
    assert_eq!(cases.select(&trigger, Some(0.5)), Ok(Some(2)));
    assert_eq!(cases.select(&trigger, Some(0.99999)), Ok(Some(2)));
    for invalid in [-1., f32::NAN, f32::INFINITY] {
        assert!(program(&[invalid]).is_err());
    }
}
