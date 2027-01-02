# bace-inventory

Authoritative inventory proposals over immutable item/container views. No packet,
SQL, wall-clock or physical-state owner lives in this crate.

`propose_inventory` covers pickup/container movement, drop, equipment replacement,
stack split to container/world/equipment and stack merge. It checks explicit
world-owner range/geometry/access verdicts, view generations, quantities, attunement,
trade reservations, active pets, quest/unique restrictions, wield eligibility,
capacities, burden and revision overflow. It returns changed item snapshots and
reserved ancestor identities; it does not adopt changes before durable success.
Conflicting equipped items return to the pack atomically. Main and backpack
placement lanes shift independently using pinned `Container.cs` ordering.

`InventoryItem::transfer_amount` checks signed quantities against the current
source. Splits must leave at least one unit. A full merge retires its source.
`InventoryProposal::validate_transfer_quantities` checks every resulting row
against the exact request, including the one permitted new identity and any
unchanged quantities on reindexed siblings. The bounded check covers up to
4,096 visible rows and one fresh split. It runs per transfer, outside steady
physics updates. See pinned ACE `Player_Inventory.cs` and `tests/actions.rs`.
BetterACE rechecks quantities at the storage boundary and rejects a stale
view even when its proposed debits and credits balance.

A container's `root_owner` denotes carried/equipped character inventory only.
Housing storage, hooks, chests and corpses use None, even if privately owned.
Their access/open/view generation comes from their authoritative subsystem. This
keeps stored contents out of player burden and prevents dropping attuned items
into housing. Attuned world rewards may still be picked up, as pinned ACE permits.

Server-only `propose_grant`, `propose_take`, `propose_take_items` and
`propose_take_template` support rewards/payment/hand-ins. Native emote TakeItems
uses inventory first and only falls back to equipped items if inventory has none;
it caps the requested amount at available units, matching ACE. Exact-ID payments
and spell component requirements instead fail atomically on any shortage.

`propose_vendor_purchase` joins an exact server-selected currency-stack debit
and fully prepared fresh leaf grants in one inventory proposal. It validates
the quoted cost, ownership, duplicate identities, available pack slots and
post-payment burden before returning participant revisions.
`select_vendor_currency_debits` traverses accepted direct stacks before side
containers in pinned ACE placement order, returning exact IDs and quantities.
The simulation owner can reserve this proposal with the Shop marker; the
runtime must still freeze every item and the player's currency property in one
durable operation and publish success only after the exact receipt. Live
vendor Buy remains unsupported.

`propose_component_use` receives ACE-mapped WCIDs, required quantities and the
magic owner's already sampled burn subset. It reserves all requirements while
mutating only burned stacks. Empty burns still validate the reservation and do
not imply a database write. Formula ID mapping and random draws do not occur here.

Reference: official ACE at `47edade3bd3f6044b676d4eb877c4965c7eda62b`,
`WorldObjects/Player_Inventory.cs`, `Container.cs`, and `Managers/EmoteManager.cs`.
`oracle/generate.py` verifies pinned source bytes and compiles unchanged placement
shift statements. Seven independent vectors cover main/backpack insertion/removal;
proposal tests cover atomic failure, quantity conservation, equipment swaps,
attunement and required-versus-burned components. These are not a complete
stock-client inventory-handler or physical-drop compatibility claim. Physical
placement, reach revalidation after animation, typed wire projection and mutation
adoption remain responsibilities of their existing owners.

`propose_stack_split` requires a separate fresh template instance, matching ACE
`Player_Inventory` (2243–2838 at the baseline pin). The source retains instance
mutations and enchantments; the new stack starts with factory state. Checked
capacity, whole-source acquisition burden, vendor/stuck/corpse restrictions and
attuned wield rules run before reservations. Counts of zero or the entire source
are rejected. The generic inventory entry point cannot substitute a source clone.

World splits additionally require prepared collision geometry in the simulation
owner. Exact receipts adopt inventory and the physical body together; a blocked
post-commit placement retains the pending operation for retry. Definite rejection
releases preparation with both accepted stacks unchanged. No placeholder or
unknown stack state is published. The unchanged C# stack-value methods generate
`tests/fixtures/split*`; runtime factory and simulation world-split tests cover
fresh properties, conservation and receipt failures. This evidence does not by
itself qualify stock-client motion or packet ordering.

Physical use distance and pickup height selection use the pinned ACE
`Physics/Common/Position.CylinderDistance` and
`WorldObjects/Player_Inventory.GetPickupMotion` methods. The independent compiled
C# oracle in `oracle/physical/generate.py` produces 140 fixtures, including
cylinder overlap, vertical separation, corpse height, and all pickup thresholds.
Simulation supplies accepted geometry and rechecks after the actual prepared
animation callback. Non-finite dimensions fail closed.

`WieldCriterion::from_ints` reads ACE PropertyInt 158–160 and 270–278
regardless of row order. The same skill predicate serves equipment admission
and the additional simulation check on the equipped ammunition revision before
firing. That check revalidates base Fletching, Missile Weapons and training so
a restored stack cannot bypass a skill change. The simulation regression
`equipped_deadly_prismatic_ammo_requires_specialization_and_both_base_skills`
checks specialization, each threshold and rejection without reserving a shot.

`check_wield_requirements` implements the same source file's four ordered
requirements, heritage and AllowedWielder gates, and the source configuration
bypass. `oracle/wield/generate.py` compiles both unchanged source methods and
produces 1,272 vectors covering every requirement kind, each slot, signed limits,
heritages, locations, ownership and bypass. Missing authoritative attributes or
vitals return an explicit error instead of ACE's null-reference failure. Runtime
login preparation supplies source-correct retired skill mapping and raw vital
formula values. This policy does not authorize a slot-only live equipment change:
combat, enchantment, vital, attachment and item-experience owners must compose the
full durable transition before live equipment ingress is enabled.

Equipment activation requirements preserve pinned
`WorldObject_Use.CheckUseRequirements` evaluation order, signed limits, training,
heritage/subtype restrictions and cooldown rejection. The compiled unchanged ACE
method produces 404 oracle vectors (`oracle/activation/generate.py`); typed errors
retain source message families. Missing authoritative qualities fail explicitly.
The simulation evaluates these predicates from its accepted character and registry
owners; a cold adapter does not authorize activation by supplying a boolean.

Live equipment checks use the complete revision-fenced gear roster and accepted
combat/Aetheria values. Source slot policy rejects conflicting equipment; its
proposal entry point does not implicitly dequip another item. Pinned ACE
`Player_Inventory.CheckWeaponCollision` and `Creature_Equipment` coverage/parent
occupancy methods are exercised by 2,112 compiled-original vectors in
`oracle/wield_slots`. Clothing normalization and Aetheria regression cases are
source-reviewed separately. The older generic proposal API retains its existing
replacement semantics; the live equipment owner uses the explicit checked path.

`propose_healing_kit_charge` freezes ACE `Healer.DoHealing` Structure/Value
accounting for an owned healing kit. One completed attempt decrements Structure
even when Healing fails; the final use removes the item. The Value decrement
uses cached template `Value / MaxStructure`, with a zero floor. The caller
provides the accepted template values and only calls this after the heal motion.
Focused tests cover final charge depletion and impossible/stale Structure; the
simulation owns Healing skill, target and motion admission, vital effects and
durable receipt.

`propose_mana_stone_use` models the pinned ACE `ManaStone.cs` empty-stone
extraction, charged single-target pour, equipped-item rationing, item mana
augmentation, unlimited-use refill and destroy roll. `propose_mana_stone_inventory`
reserves the affected stone/target item revisions in one proposal. The runtime
currently routes only one owned-item target per UseWithTarget. Full equipped-item
distribution and consuming an equipped target are still unsupported live actions;
the pure decision tests alone do not qualify a retail transcript.

## Item lifespan

At ACE `47edade3`, `WorldObject.cs` sets Int98 on creation.
`WorldObject_Tick.GetRemainingLifespan` subtracts current UTC from that timestamp
plus Int267 seconds. Offline time counts. The signed result truncates to whole
seconds before the spent check. `AppraiseInfo.cs` derives Int268 when examining
the item. Neither Int268 nor Int363 supplies a separate countdown.

`tests/lifespan.rs` covers timestamps, missing values, rounding and the
separate `WorldObject_Decay.cs` policy for Float44. The [ground retirement path](../../../docs/ground-items.md#ground-decay)
applies that policy to saved drops. Simulation reserves the tree and runtime
waits for the exact placement receipt.

## Item creation gems

`propose_use_create_item` checks slots and burden while the player still
carries the gem. One proposal covers the new stack, spent unit and any slot
changes. [Item Use](../../../docs/item-use-triggers.md) lists the accepted
templates and the simulation and UDP tests.
