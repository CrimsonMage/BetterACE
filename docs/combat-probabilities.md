# Defense and spell component probabilities

BetterACE keeps the existing skill checks through 99.9% evasion, spell
resistance or component conservation. Beyond that point each additional
skill point helps less.
These are server balance changes requested by the owner. No network
fields or authored spell or item data change.

## Melee, missile and magic defense

Let `d` be effective defense minus effective attack. Pinned GDLE
`353cbab5` in `Source/PhatSDK/Support/SkillChecks.cpp` uses a double
product. Pinned ACE `47edade3` in `Source/ACE.Server/WorldObjects/SkillCheck.cs`
and `WorldObject_Magic.cs` uses a single-precision product before the
exponential. The normal physical and magic branches keep these precision
choices and their respective roll comparisons.

At `t = ln(999) / 0.03`, approximately 230.2252, the original hit chance
is 0.001. For larger leads, the hit chance is
`0.001 / (1 + 0.999 × 0.03 × (d − t))`. This joins the original curve with
the same slope. Comparing the draw directly with the remaining hit chance
avoids subtracting a rounded evasion probability from one.

| Defense advantage | Evasion or spell resistance |
| ---: | ---: |
| 0 | 50% |
| 176 | 99.49334% |
| 177 | 99.50824% |
| 200 | 99.75274% |
| 230 | 99.89932% |
| 231 | 99.90227% |
| 300 | 99.96765% |
| 1,000 | 99.99585% |

Direct hostile spells, fellowship targets and spell projectile impacts
use the creature check. Item resistance, explicit immunities, lifestone
protection, spell success, mana conversion and unrelated skill rolls keep
their own rules.

## Spell component burn

ACE `Source/ACE.Server/Entity/Spell.cs` at the same pin supplies the
per-occurrence chance `r = loss × destruction modifier × min(1, power / skill)`.
GDLE `Source/SpellcastingManager.cpp` uses a different fizzle multiplier.
BetterACE retains ACE's skill scaling. When `0 < r < 0.001`, the adjusted
burn chance is `0.001 × sqrt(r / (0.002 − r))`. This also matches the value
and slope at the transition. Positive rates stay positive even at the
highest supported skill. The rule preserves explicit safe-component
settings and zero loss, destruction modifier or power.

For a power 10 spell with 25% loss and a destruction modifier of 1,
skill 500 burns 0.5% per occurrence, 2,500 burns 0.1% and 5,000 burns about
0.0577%. Separate occurrences still roll independently. A retry uses the
reserved burn plan.

## Verification

Physical checks already use 53-bit draws. Extended spell checks and
component rolls refine the usual 24 bits with 29 additional bits from
the same draw. This preserves the stream position. Actual probabilities
have finite resolution.

The regression suites are `bace-gameplay-api/tests/defense.rs`,
`bace-combat/tests/physical/evasion.rs`, `bace-magic/tests/defense.rs`,
`bace-magic/tests/components.rs` and the simulation test
`rare_rolls_refine_the_same_draw_without_shifting_the_next_roll`.
