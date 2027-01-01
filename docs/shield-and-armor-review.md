# Shield and armor review

This review uses the ACE and GDLE commits in [the baseline inventory](baselines.toml)
and the approved ACE-World 0.9.295 pack. BetterACE now uses ACE's two
armor bypass modifiers inside GDLE's armor calculation. The counts refer to authored templates. Live saved items
and custom content were outside the census.

## Shield specialization

Neither official ACE nor BetterACE applies the trained penalty twice.
With 300 current Shield and a neutral damage-type modifier, a 120 armor
shield supplies 120 for both classes. A 400 armor shield supplies 150
trained or 300 specialized. The 131 templates with CombatUse 4 include
61 with armor from 1 through 150 and 13 with zero or absent armor.

ACE `Creature_Combat.cs` lines 643–718 applies the cap after damage-type
adjustment, rounding half skill to even. BetterACE's live GDLE path caps
the enchanted shield value before applying the type multiplier and uses
integer division for trained Shield. Both use full current Shield when
specialized. Retain frontal coverage, combat mode and independent body
armor. Check odd skill values and multipliers above and below one when
testing cap order.

ACE `SpellProjectile.cs` lines 607–645 uses base Shield and a 433 cutoff.
This stops just below maximum absorption. BetterACE's live
`bace-magic/src/damage.rs` uses base skill, reaches the maximum at 434,
and scales the item maximum to 80% trained or 100% specialized. Skill
changes refresh the physical and magic profiles in
`bace-simulation/src/kernel/skill_refresh.rs`.

### Shield value and specialization

BetterACE identifies a shield by CombatUse 4 in the left slot. Ten
CombatUse 1 weapons, including Spectral Tachi (46373), share the shield
slot mask. An offhand weapon contributes no shield layer.

GDLE `Source/Monster.cpp` lines 995–998 and `Source/Player.cpp` lines
2955–2959 copy ArmorLevel (Int 28) into ShieldValue (Int 56). BetterACE
prefers ArmorLevel, including an explicit zero, with ShieldValue as the
fallback. The Prismatic Diamond Shield (33257) has 250 armor and a legacy
ShieldValue of 180. At 360 current Shield a neutral frontal hit now gets
180 protection trained and 250 specialized.

The retail DAT quality filter allows Int 28 and omits Int 56. After the
filter admits Int 28, player and creature equipment preparation derive a
single shield quality. The magic registry selects the strongest applicable
enchantment in each category across both keys. This retains legacy effects
and counts a spell affecting all integers once. Each refresh starts from the
item base. The damage calculation applies the skill cap and then the damage
type modifier. Rear hits and peace mode bypass the shield.

Indexed retail client da50a013, pack 09, `ItemExamineUI.cpp` lines 2804–2849
uses Int 28 for Base Shield Level. The client calculates Effective Shield
Level with current skill 48, dividing by two with integer truncation below
specialized. Both BetterACE physical paths follow that rounding. ACE
`Network/Structure/AppraiseInfo.cs` and `Network/Enum/ArmorMask.cs` define
the modified integer and highlight bit. Appraisal sends the uncapped level.

On an isolated local shard the retail client showed 20 base and 20 effective
for Round Shield (93), which only has ArmorLevel. Restoring its saved
Impenetrability VI effect (1486, +200) showed 220 in green and 115 effective
for the same specialized character. Prismatic Diamond Shield showed 250
and 115. This checked the restored effect and the client display. Damage
and the skill caps are checked separately by `tests/physical/shield.rs`.

## Armor Rending and Armor Cleaving

The indexed retail `ItemExamineUI.cpp` in pack 09 (lines 2473–2491 and
2554–2564) labels imbue bit 4 as Armor Rending and Float 155 as Armor
Cleaving. Int 292 determines the number of targets a swing can hit.
Salvaged Sunstone (21079 and 29582) and Foolproof Sunstone (30103 and
36627) describe a dependence on attack skill without specifying the
curve or whether buffs count.

The approved pack has 248 Float 155 templates, including 56 missile
weapon and 188 melee weapon templates. None has bit 4 in any of Int 179,
303, 304, 305 or 306. None has positive workmanship (Int 105). Both
Sunstone recipes (3865 and 8013) require at least one point of target
workmanship. The approved-pack regression in
`game_runtime/crafting/catalog/tests.rs` checks those requirements and
all five imbue fields. Float 155 equals 1.0 on 230 templates and exceeds
1.0 on 18. Interpreting it directly as a fraction would bypass all armor.

| Case | GDLE | ACE and BetterACE bypass |
| --- | ---: | ---: |
| Melee Rending at skill 250 | 0% ignored | 22.5% ignored |
| Missile Rending at skill 124 | 20% ignored | 0% ignored |
| Missile Rending at skill 125 | 0% ignored | 0% ignored |
| Armor Cleaving with highest spell level 6 | 0% ignored | 40% ignored |

The examples use equal base and effective attack skill and no other
armor adjustment. Percentages describe armor ignored before converting
armor to damage reduction.

GDLE `Source/PhatSDK/Support/CombatFormulas.cpp` lines 428–459 computes
both factors. Its melee cleaving branch falls through to missile.
`Source/Monster.cpp` lines 2940–2963 only uses the result when Rending
is present. This explains why a Weeping Axe (24198) or Weeping Bow
(24199) could display Armor Cleaving with no effect on armor.

ACE `WorldObject_Weapon.cs` lines 742–824 uses base attack skill.
Melee ignores `(skill − 160) / 400` and missile ignores
`(skill − 144) / 360`, both clamped to 0–60%. Armor Cleaving uses
10% plus five percentage points per highest spellbook level, obtained
by `WorldObject_Magic.cs` lines 1950–1958. ACE marks this rule as an
estimate. `DamageEvent.cs` lines 291–325 takes the strongest applicable
effect and handles the shield separately.

### How BetterACE applies the two modifiers

The combat owner retains base and current skill separately. The selected
attack uses base skill for Armor Rending. Verified spell formulas supply
the highest level for the weapon and creature independently. A marked
item with an empty spellbook ignores 10%. If several sources apply,
only the strongest bypass contributes.

Three creatures have innate Armor Cleaving. WCIDs 31013 and 31014 have
level VII spells and ignore 45% of armor. Bonescourge (31279) has an
empty spellbook and ignores 10%. Their skeleton motion table (0x09000025)
supports 42 of the 102 attacks in the generic table (0x30000000). For this
pair, BetterACE skips optional weapon attacks with no animation link and
still requires the unarmed attacks. The approved asset test in
`generator_equipment/tests.rs` loads all three creatures and restores a
Weeping Axe on 31013 without recasting its spell. Missing spell metadata
still blocks restoration.

BetterACE passes the retained fraction into GDLE's existing armor calculation.
It combines body armor, equipment and any eligible shield. A stronger
decreasing multiplier wins. Additive effects follow that multiplier.
Hollow weapons still use raw armor, and IgnoreAllArmor retains its separate
path. For example, 300 body armor plus a 100-point shield leaves 310
effective armor at 250 base melee skill with Armor Rending. A rear hit
omits the shield. Resistance Cleaving (Int 263 and Float 157) and the
number of cleave targets remain independent.

Appraisal preserves the authored Use, ShortDesc and LongDesc strings.
Retail supplies the effect labels from the imbue and cleaving properties.
BetterACE leaves the formulas out of item text. The regression in
`game_runtime/appraisal/authored_descriptions.rs` compares all three
strings with the approved pack for the four Sunstone variants, the
Weeping Axe and the Weeping Bow.

Run `python3 crates/gameplay/bace-combat/oracle/armor_bypass.py --source ../ace`
with the .NET 10 SDK to regenerate the 70 scalar vectors from the pinned
ACE methods. The integration tests in `tests/physical/armor_bypass.rs`
check the separate GDLE ordering.
