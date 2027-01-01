//! ACE 47edade3 EmoteManager.CreateTreasure and LootGenerationFactory.RollWcid.
//! An explicit class skips the profile selection draw and yields one mutated item.
use crate::{
    TreasureAssets, TreasureError, TreasureRandom, death_treasure::MutationContext,
    treasure_selection::select_item_class,
};
use bace_content::{TreasureDeathRowV1, WeenieV1};

/// Attached by the loot owner only after mutation succeeds. The inventory
/// owner checks the pending script, not just a caller-supplied template ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmoteTreasureGrant {
    ticket: u64,
    tier: i32,
    category: i32,
    class: i32,
    wcid: u32,
}
impl EmoteTreasureGrant {
    pub fn matches(self, ticket: u64, tier: i32, category: i32, class: i32, wcid: u32) -> bool {
        self == Self {
            ticket,
            tier,
            category,
            class,
            wcid,
        }
    }
}

/// Limit NPC grants to the explicit jewelry, weapon and armor routes in the
/// approved pack. Missing or unsupported terms never fall back to ordinary loot.
pub fn create_emote_treasure<R: TreasureRandom>(
    ticket: u64,
    tier: i32,
    category: i32,
    class: i32,
    assets: &TreasureAssets,
    random: &mut R,
) -> Result<(WeenieV1, EmoteTreasureGrant), TreasureError> {
    if ticket == 0
        || !(1..=8).contains(&tier)
        || !matches!(category, 1 | 2)
        || !matches!(class, 3 | 5 | 6)
    {
        return Err(TreasureError::Bounds);
    }
    let profile = TreasureDeathRowV1 {
        id: 0,
        treasure_type: 0,
        tier,
        loot_quality_mod: 0.0,
        unknown_chances: 21,
        item_chance: 100,
        item_min_amount: 1,
        item_max_amount: 1,
        item_treasure_type_selection_chances: 0,
        magic_item_chance: 100,
        magic_item_min_amount: 1,
        magic_item_max_amount: 1,
        magic_item_treasure_type_selection_chances: 0,
        mundane_item_chance: 100,
        mundane_item_min_amount: 1,
        mundane_item_max_amount: 1,
        mundane_item_type_selection_chances: 0,
        last_modified: String::new(),
    };
    let mut cursor = random.clone();
    let roll = select_item_class(&profile, class, &mut cursor)?;
    let item = MutationContext {
        assets,
        profile: &profile,
        random: &mut cursor,
    }
    .materialize(roll, category == 2)?;
    let grant = EmoteTreasureGrant {
        ticket,
        tier,
        category,
        class,
        wcid: item.weenie_id,
    };
    *random = cursor;
    Ok((item, grant))
}
