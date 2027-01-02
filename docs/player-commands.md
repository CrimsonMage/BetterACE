# BetterACE player commands

A character in the world can use either `@pop` or `/pop`. The same prefix substitution and case-insensitive matching apply to all 14 server names below. The [pinned ACE handlers](https://github.com/ACEmulator/ACE/tree/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/Command/Handlers) declare no further Player-level chat aliases. Retail commands such as `/hou` and `/all` also produce separate game actions. See [recalls](player-recalls.md), [housing permissions](housing-permissions.md) and [staff access](staff-command-matrix.md).

| Command | Result |
| --- | --- |
| `@acehelp [command]` | Usage for one accessible command. `@acehelp commands` opens the catalog. |
| `@acecommands [level or search]` | Filter the catalog within the account's access. Entries identify unsupported commands. |
| `@pop` | Count of connected, entered characters. |
| `@passwd <old> <new>` | Change the signed-in account's password through the account service. |
| `@fixbusy` | Send the caller a successful UseDone to clear the client's busy cursor. |
| `@debugcast` | Show native casting, motion and animation state. ACE's C# animation pointers and move-manager queue details are unavailable. |
| `@fixcast` | Clear a stuck, unpaid cast after more than five simulated seconds. Pending payments, releases and accepted effects remain protected. |
| `@castmeter [on/off]` | Toggle or set a private meter for this session. It compares elapsed simulation time with the nominal final gesture duration. |
| `@objsend [creatures]` | Refresh still-visible known objects on the next visibility update. Five-minute cooldown per session. |
| `@myquests` | Optional. Show completed quest counts, timestamps, messages, limits and base timers from the accepted pack. Unknown definitions are skipped. |
| `@config list` or `@config <setting> [on/off]` | Optional. List the settings below or update one option, refresh the player description and save changes. Omitting the value toggles the option. |
| `@aceversion` | Optional. Show the BetterACE package version. |
| `@reportbug <category> <description>` | Optional. Display a private ACCPP bug-report URL. The server makes no external request. |
| `@house-select <index>` | **Unsupported legacy migration.** ACE uses this to choose which of several old houses to keep. BetterACE admits one house per account and replies with a notice without changing ownership. |

## Host settings

These defaults follow [ACE PropertyManager](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/Managers/PropertyManager.cs). Enable individual entries in `server.toml` before startup.

```toml
[player_commands]
quest_info_enabled = false
player_config_command = false
version_info_enabled = false
reportbug_enabled = false
```

Opening or sharing a bug-report link discloses the world name, character name, location, server version, category and description. Creature, NPC and item reports may also include an owned or visible target's template and GUID. The fields are Base64 encoded and readable. Avoid putting private information in reports.

## Character option aliases

The [option table](../crates/application/bace-admin/src/player_options.rs) maps the 53 names from `PlayerCommands.translateOptions` to the two client option words. `HearPKDeaths` maps to ACE's singular `HearPKDeath` bit. `HearRoleplayChat` uses the actual `ListenToRoleplayChat` bit, correcting a spelling mismatch in the pinned translation table.

- **Common settings** — `ConfirmVolatileRareUse`, `MainPackPreferred`, `SalvageMultiple`, `SideBySideVitals`, `UseCraftSuccessDialog`
- **Interaction settings** — `AcceptLootPermits`, `AllowGive`, `AppearOffline`, `AutoAcceptFellowRequest`, `DragItemOnPlayerOpensSecureTrade`, `FellowshipShareLoot`, `FellowshipShareXP`, `IgnoreAllegianceRequests`, `IgnoreFellowshipRequests`, `IgnoreTradeRequests`, `UseDeception`
- **UI settings** — `CoordinatesOnRadar`, `DisableDistanceFog`, `DisableHouseRestrictionEffects`, `DisableMostWeatherEffects`, `FilterLanguage`, `LockUI`, `PersistentAtDay`, `ShowCloak`, `ShowHelm`, `ShowTooltips`, `SpellDuration`, `TimeStamp`, `ToggleRun`, `UseMouseTurning`
- **Chat settings** — `HearAllegianceChat`, `HearGeneralChat`, `HearLFGChat`, `HearRoleplayChat`, `HearSocietyChat`, `HearTradeChat`, `HearPKDeaths`, `StayInChatMode`
- **Combat settings** — `AdvancedCombatUI`, `AutoRepeatAttack`, `AutoTarget`, `LeadMissileTargets`, `UseChargeAttack`, `UseFastMissiles`, `ViewCombatTarget`, `VividTargetingIndicator`
- **Character display settings** — `DisplayAge`, `DisplayAllegianceLogonNotifications`, `DisplayChessRank`, `DisplayDateOfBirth`, `DisplayFishingSkill`, `DisplayNumberCharacterTitles`, `DisplayNumberDeaths`

## Verification

The [frozen Player attributes](../crates/application/bace-admin/src/command_catalog/player.rs) identify each handler in PlayerCommands, HelpCommands, AccountCommands or DeveloperCommands. [Parser tests](../crates/application/bace-admin/tests/commands.rs) exercise both prefixes and reject escalation. [Runtime tests](../crates/application/bace-runtime/src/game_runtime/staff/player/tests.rs) check private quest lines, session counts, role-filtered help, disabled settings and authenticated option changes. [Visibility tests](../crates/application/bace-runtime/src/visibility_service/tests/resend.rs) cover resend filtering and stale bindings. [Casting tests](../crates/simulation/bace-simulation/src/magic/portals/tests.rs) cover the five-second boundary, protected payments and event backpressure.

With approved DATs and an accepted world pack, run the authenticated replay with `cargo test -p bace-runtime --lib player_commands_over_udp_refresh_options_and_preserve_the_dirty_save -- --ignored`. This exercises the server's UDP path with a scripted client. A retail-client playthrough remains separate.
