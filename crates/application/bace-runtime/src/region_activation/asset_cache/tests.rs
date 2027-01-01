use super::*;

#[test]
fn decoded_heavy_animation_consumes_its_decoded_weight() {
    let frames = 12;
    let mut encoded = Vec::new();
    for value in [0x0300_0001_u32, 0, 0, frames] {
        encoded.extend(value.to_le_bytes());
    }
    for _ in 0..frames {
        // One Empty hook per frame. Per-frame vectors and inline enum storage
        // consume substantially more memory than these three encoded words.
        for value in [1_u32, 4, 0] {
            encoded.extend(value.to_le_bytes());
        }
    }
    let animation = Animation::decode(&encoded).unwrap();
    let weight = animation_weight(&animation, encoded.len());
    assert!(weight >= frames as usize * (size_of::<AnimationFrame>() + size_of::<AnimationHook>()));
    assert!(weight > encoded.len());

    let encoded_only = MAX_CACHE_BYTES - encoded.len();
    let mut used = encoded_only;
    assert!(!charge(&mut used, 0, weight));
    assert_eq!(used, encoded_only);

    let mut used = MAX_CACHE_BYTES - weight;
    assert!(charge(&mut used, 0, weight));
    assert_eq!(used, MAX_CACHE_BYTES);
}
