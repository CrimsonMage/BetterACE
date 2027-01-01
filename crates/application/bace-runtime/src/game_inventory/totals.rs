//! ACE 47edade3 Player.cs:123–126, Container.cs:167–191,
//! Creature_Equipment.cs:42 and Player_Commerce.cs:319–333.
//! The frozen inventory is flat and already contains every descendant once.
use bace_content::WeenieV1;
use bace_storage_codec::SaveCodecError as E;

pub(crate) fn carried_totals<'a>(
    items: impl Iterator<Item = &'a WeenieV1>,
) -> Result<(i32, i32), E> {
    let mut burden = 0i32;
    let mut coins = 0i32;
    for item in items {
        let int = |id| {
            item.properties
                .ints
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.value)
        };
        // A split or merge can change a stack's total. Prefer the same
        // unit burden and count the simulation uses at admission.
        let weight = match int(13) {
            Some(unit) => unit
                .checked_mul(int(12).unwrap_or(1))
                .ok_or(E::Invalid("stack burden overflow"))?,
            None => int(5).unwrap_or(0),
        };
        burden = burden
            .checked_add(weight)
            .ok_or(E::Invalid("carried burden overflow"))?;
        if item.weenie_type == 9 {
            coins = coins
                .checked_add(int(19).unwrap_or(0))
                .ok_or(E::Invalid("carried coin overflow"))?;
        }
    }
    Ok((burden, coins))
}
