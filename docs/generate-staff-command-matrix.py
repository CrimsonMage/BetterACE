"""Regenerate the in-world staff audit from the pinned oracle and reviewed owner tests."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
ADMIN = ROOT / "crates/application/bace-admin"
RUNTIME = ROOT / "crates/application/bace-runtime"
SIM = ROOT / "crates/simulation/bace-simulation"
STAFF = RUNTIME / "src/game_runtime/staff"
KERNEL = SIM / "src/kernel"
PIN = tomllib.loads((ROOT / "docs/baselines.toml").read_text())["ace"]["commit"]
ROLES = ["Player", "Advocate", "Sentinel", "Envoy", "Developer", "Admin"]
REPORT = ROOT / "docs/staff-command-matrix.md"


def check(condition, issue):
    if not condition:
        raise SystemExit(issue)


def pinned_attributes(repo, declarations):
    """Optional independent cross-check. Read pinned blobs even in a dirty checkout."""
    # Discover all files with command attributes including Mods/ModCommands.cs.
    output = subprocess.check_output([
        "git", "-C", repo, "grep", "-l", "CommandHandler(", PIN, "--", "Source/ACE.Server"
    ], text=True)
    found = Counter()
    for blob in output.splitlines():
        data = subprocess.check_output(["git", "-C", repo, "show", blob], text=True)
        data = re.sub(r"^\s*/\*.*?\*/", "", data, flags=re.S | re.M)
        found.update(re.findall(
            r'^\s*\[CommandHandler\(\s*"([^"]+)"\s*,\s*AccessLevel\.(\w+)', data, re.M
        ))
    expected = Counter((d["name"], ROLES[d["access"]]) for d in declarations)
    check(found == expected, f"ACE and oracle differ {found - expected} {expected - found}")


def specs():
    result = {}
    for path in sorted((ADMIN / "src/command_catalog").glob("*.rs")):
        for block in re.findall(r"    CommandSpec \{\n(.*?)\n    \},", path.read_text(), re.S):
            values = dict(re.findall(r'^        (\w+): (.*),$', block, re.M))
            for field in ("name", "source", "handler"):
                values[field] = json.loads(values[field])
            values["access"] = values["access"].split("::")[1]
            name = values["name"]
            check(name not in result, f"Duplicate BetterACE command {name}")
            result[name] = values
    return result


def inventory(repo):
    data = json.loads((ADMIN / "tests/fixtures/commands.json").read_text())["declarations"]
    if repo:
        pinned_attributes(repo, data)
    catalog = specs()
    check(len(data) == 324 and len(catalog) == 321, "Re-review the baseline")
    check(set(catalog) == {d["name"] for d in data}, "Oracle/catalog name mismatch")
    for name, s in catalog.items():
        flags = int(s["console_only"] == "true") + 2 * int(s["requires_world"] == "true")
        check(any(d["name"] == name and ROLES[d["access"]] == s["access"]
                  and d["flags"] == flags and d["min_args"] == int(s["min_args"])
                  and d["include_raw"] == (s["include_raw"] == "true") for d in data),
              f"Oracle/catalog mismatch for {name}")
        s["channel"] = ["Either", "Console", "World"][flags]
    return [d for d in data if d["access"] >= 2], {
        k: v for k, v in catalog.items() if v["access"] in ROLES[2:]
    }


def routes():
    rows = {}

    def add(names, owner, details, test=None, udp=False):
        check(owner.is_file(), owner)
        evidence = ""
        if test:
            path, name = test
            check(f"fn {name}(" in path.read_text(), f"Missing proof {name} in {path}")
            evidence = f" [`{name}`](../{path.relative_to(ROOT)})"
        for n in names.split():
            check(n not in rows, f"Duplicate evidence {n}")
            rows[n] = ("UDP" if udp else "Owner" if test else "Untested",
                       f"[{details}](../{owner.relative_to(ROOT)}){evidence}")

    def runtime(names, module, details, test=None):
        path = STAFF / f"{module}.rs"
        nested = STAFF / module / "tests.rs"
        add(names, path, details, ((nested if nested.exists() else path), test) if test else None)

    def sim(names, module, details, test=None, source=None):
        path = KERNEL / f"{module}.rs"
        add(names, path, details, (source or path, test) if test else None)

    runtime("accountcreate", "account", "SQLite account creation",
            "live_account_lane_waits_for_commit_and_retains_missing_private_recipient")
    add("set-accountaccess set-accountpassword", STAFF / "account.rs", "SQLite reset, credential check and demotion",
        (RUNTIME / "tests/staff_commands.rs",
         "account_commands_preserve_exact_pending_write_through_cancel_and_recheck_authority"))
    runtime("ban", "ban", "Durable ban precedes Audit and reply",
            "ban_waits_for_durable_receipt_before_audit_and_private_output")
    runtime("unban", "ban", "SQLite account verdict and Audit text",
            "sentinel_unban_clears_the_durable_verdict_before_acknowledgement")
    runtime("banlist", "ban", "Retail sudo, empty list", "pinned_banlist_row_uses_server_local_date_and_original_reason")
    add("boot", STAFF / "boot.rs", "Ordered response, disconnect and retained Audit",
        (STAFF / "tests.rs", "staff_boot_orders_the_issuer_result_before_the_target_disconnect_and_audit"))
    runtime("gag", "gag", "Online receipt and baseline",
            "online_gag_baseline_changes_only_after_correlated_owner_receipt")
    runtime("ungag", "gag", "Offline release through SQLite",
            "offline_ungag_clears_the_saved_player_on_the_next_exact_revision")
    runtime("listplayers", "listplayers", "Bound online players",
            "entered_developer_lists_only_bound_online_players_in_private_source_packet")
    runtime("time", "time", "World clock and three output strings",
            "ace_time_three_world_broadcast_texts_at_epoch")
    add("cancel-shutdown set-shutdown-interval stop-now shutdown world",
        RUNTIME / "src/shard_control.rs", "Compiled ACE command vectors",
        (RUNTIME / "src/shard_control/tests.rs", "unchanged_compiled_ace_handlers_and_interval_parser"))
    sim("gamecast gamecastlocal gamecastemote gamecastlocalemote we", "staff_broadcast",
        "Pinned global audience and log vectors",
        "five_staff_broadcast_aliases_match_original_handlers_including_exact_log_text",
        SIM / "tests/staff_broadcast.rs")
    sim("heal", "staff", "Player targets only", "heal_is_authorized_player_only_and_retains_output",
        SIM / "tests/staff.rs")
    sim("regen", "staff", "Retire a current member and enqueue one replacement",
        "envoy_regen_retires_the_existing_member_and_requests_one_replacement", SIM / "tests/staff/regen.rs")
    sim("pk", "player_death/staff_pk", "Self status and level",
        "staff_pk_matches_handle_pk_status_level_and_audit_vectors",
        KERNEL / "player_death/staff_pk/tests.rs")
    sim("pktimer", "player_death/staff_pk", "Issuer activity only",
        "staff_pktimer_only_updates_the_issuers_live_pk_activity",
        KERNEL / "player_death/staff_pk/tests.rs")
    sim("myiid", "staff_inspection", "Private identity",
        "envoy_myiid_rechecks_owner_authority_and_emits_exact_line")
    sim("whoami", "staff_inspection", "Padded GUID line", "ace_whoami_uses_padded_guid_and_distinct_source_line")
    add("mrt", KERNEL / "staff.rs", "Session-only house bypass, public bool and private reply",
        (STAFF / "tests/mrt.rs", "sentinel_mrt_toggles_public_property_and_private_broadcast_over_udp"), udp=True)
    add("dist", KERNEL / "staff_inspection/distances.rs", "Combatants and active statics use accepted positions. A carried item replaces the target silently",
        (STAFF / "tests/positions.rs", "developer_distance_static_and_carried_items_over_udp"), udp=True)
    sim("fellow-dist", "staff_inspection/distances", "Live fellowship, accepted poses and kill XP scalar",
        "developer_fellow_dist_reports_self_and_members_in_join_order", SIM / "tests/staff.rs")
    sim("gps", "staff_inspection", "Accepted pose",
        "developer_gps_emits_one_source_line_from_accepted_world_state")
    sim("myloc", "staff_inspection", "Accepted pose",
        "developer_myloc_emits_three_source_lines_from_accepted_world_state")
    sim("targetloc", "staff_inspection", "Selected target only, explicit GUID rejected",
        "developer_targetloc_selected_emits_four_source_lines")
    sim("getenchantments", "staff_inspection", "Selected target with resident registry",
        "staff_self_buff_installs_an_inspectable_timed_enchantment", SIM / "tests/staff_magic.rs")
    sim("addspell", "staff_spells", "Learn receipt and rollback",
        "spellbook_is_unchanged_until_exact_receipt_and_rejection_releases", SIM / "tests/staff_magic.rs")
    sim("removespell", "staff_spells", "Forget receipt and stale replay",
        "staff_removespell_waits_for_the_exact_forget_receipt", SIM / "tests/staff_magic.rs")
    sim("castspell", "staff_magic", "Targeted timed enchantment",
        "staff_castspell_releases_only_at_the_accepted_target", SIM / "tests/staff_magic.rs")
    sim("run", "staff_magic", "Run on and off",
        "run_and_buff_fail_atomically_on_missing_assets_then_use_timed_registry", SIM / "tests/staff_magic.rs")
    add("buff", KERNEL / "staff_buffs.rs", "Level 7 player spells and equipped clothing saved separately",
        (STAFF / "tests/positions.rs", "sentinel_buff_seven_saves_equipped_clothing_separately_from_player_spells"), udp=True)
    sim("fellowbuff", "staff_buffs", "Remote and fellowship gear, including repeat buffs",
        "remote_and_fellow_banes_follow_each_wearers_gear_and_revisions", SIM / "tests/staff/fellowbuff.rs")
    sim("grantxp", "staff_rewards", "Direct XP receipt and Audit",
        "admin_xp_waits_for_durable_receipt_before_granted_text_and_audit", SIM / "tests/staff_magic.rs")
    sim("grantluminance", "staff_rewards", "Direct luminance receipt",
        "developer_luminance_waits_for_exact_receipt_and_never_shares_or_awards_xp",
        KERNEL / "allegiances/tests/rewards.rs")
    add("barbershop", STAFF / "output.rs", "Private window with role and sequence checks",
        (SIM / "tests/staff.rs", "barber_authorization_rechecks_current_role_and_action_sequence"))
    add("home save teletype", KERNEL / "staff/positions.rs", "Sanctuary, Save1, Save9 and Audit across regions",
        (STAFF / "tests/positions.rs", "developer_saves_recalls_and_reads_quick_slots_across_regions"), udp=True)
    sim("teleto", "staff/teleport", "Online target and accepted pose",
        "sentinel_teleto_reads_online_pose_and_cannot_inject_an_arbitrary_destination",
        SIM / "tests/staff/teleports.rs")
    sim("teletome telereturn", "staff/teleport", "Online target and durable placement",
        "sentinel_bring_and_return_require_the_right_binding_and_a_durable_receipt",
        SIM / "tests/staff/teleports.rs")
    add("telexyz", STAFF / "teleport.rs", "Decimal cell and XYZW placement",
        (STAFF / "destinations/travel.rs", "developer_telexyz_places_decimal_cell_and_xyzw_orientation"), udp=True)
    add("teledungeon", STAFF / "destinations.rs", "Approved portal placement",
        (STAFF / "destinations/travel.rs", "developer_teledungeon_places_the_authored_portal_destination"), udp=True)
    for names, module, description, test in [
        ("telepoi", "teleport", "Holtburg via sudo", "developer_telepoi_uses_accepted_poi_and_account_sudo"),
        ("teleloc", "teleport", "Holtburg placement", "developer_teleloc_uses_admitted_holtburg_and_durable_placement"),
        ("addtitle addalltitles", "titles", "Single and bulk grants", "developer_title_grants_cross_the_owner_sqlite_and_udp"),
    ]:
        add(names, STAFF / f"{module}.rs", description, (STAFF / "tests.rs", test), udp=True)
    return rows


def render(repo):
    attributes, catalog = inventory(repo)
    proof = routes()
    gate = (STAFF / "help.rs").read_text().split("fn live_in_world_name", 1)[1].split("\n}", 1)[0]
    allowed = set(re.findall(r'"([^"]+)"', gate))
    live = {n for n, s in catalog.items() if n in allowed and s["channel"] != "Console"}
    authorization = (ADMIN / "src/command_parser.rs").read_text()
    check(all(predicate in authorization for predicate in
              ["if spec.console_only", "principal.allows(spec.access, sudo)",
               "if spec.requires_world", "if spec.source_stub", "command_compatibility(spec)"]),
          "Re-review changed staff authorization")
    check(set(proof) == live, f"Re-review changed ingress {set(proof) ^ live}")
    exclusions = (ADMIN / "src/command_compatibility.rs").read_text().split("match spec.name {", 1)[1]
    excluded = set(re.findall(r'^(?: +\| )? *"([^"]+)"(?=\s*(?:\||=>|$))', exclusions, re.M))
    for line in exclusions.splitlines():
        if "=>" in line:
            excluded.update(re.findall(r'"([^"]+)"', line.split("=>")[0]))
    check(not excluded.intersection(live), "Excluded name admitted")
    for name, spec in catalog.items():
        if spec["source_stub"] == "true":
            note = "ACE stub"
        elif name in excluded:
            note = "Incompatible backend"
        elif spec["channel"] == "Console":
            note = "Console only"
        else:
            note = "No in-world dispatch"
        proof.setdefault(name, ("Unsupported", note))

    text = [
        "# BetterACE staff command audit",
        "",
        "See [player commands and aliases](player-commands.md) for the Player access level.",
        "",
        f"The [ACE pin](https://github.com/ACEmulator/ACE/tree/{PIN}/Source/ACE.Server/Command) "
        f"has **{len(attributes)} attributes and {len(catalog)} unique names** at Sentinel through Admin. "
        "The rows count each spelling once at its minimum access. Both availability and evidence refer to "
        "entered game sessions. A separately authenticated host console does not grant a character game rights.",
        "",
        "| Minimum access | Attributes | Names | UDP | Owner | Untested | Unsupported |",
        "|---|---:|---:|---:|---:|---:|---:|",
    ]
    for role in ROLES[2:] + ["Total"]:
        names = [n for n, s in catalog.items() if role == "Total" or role == s["access"]]
        count = sum(role == "Total" or ROLES[x["access"]] == role for x in attributes)
        totals = Counter(proof[n][0] for n in names)
        text.append(f"| {role} | {count} | {len(names)} | {totals['UDP']} | {totals['Owner']} "
                    f"| {totals['Untested']} | {totals['Unsupported']} |")
    text += [
        "",
        "- **UDP** means an authenticated runtime test completed a successful command through SQLite and UDP using approved assets.",
        "- **Owner** means a positive test exercises the indicated implementation or output. These tests stop short of a complete client session.",
        "- **Untested** means a reachable owner lacks a successful case in this audit. Parser, negative and preparation tests alone remain in this group.",
        "- **Unsupported** means the command cannot execute through the game session. Reasons distinguish source stubs, incompatible implementations, console restrictions and missing dispatch.",
        "",
        "A separate private-shard retail smoke test of `@sudo banlist` returned the empty list in green. "
        "Reproduce with a privileged test account on an isolated shard with no active bans. "
        "The owner row links to the automated populated-row formatting test. The retail observation does not verify "
        "ban removal or a populated list in the client.",
        "",
        "A positive case covers the named behavior only. The ACE channel column distinguishes world-only, console-only "
        "and either-context declarations. BetterACE rejects console-only commands even under `@sudo`, including "
        "`accountget` despite its presence in the ingress list. The raw column records ACE raw-parameter delivery. "
        "A dash in Min means the declaration omits an explicit argument minimum.",
        "",
        "[ACE Player_Spells.CreateSentinelBuffPlayers](https://github.com/ACEmulator/ACE/blob/47edade3bd3f6044b676d4eb877c4965c7eda62b/Source/ACE.Server/WorldObjects/Player_Spells.cs#L203-L294) "
        "checks each recipient’s equipped clothing and shields. BetterACE resolves "
        "the online name or decimal IID, checks each wearer’s inventory against the current equipment revisions "
        "and applies banes only below ResistMagic 9999. A stale second member prevents "
        "the entire group update. Live retail playback remains unverified.",
        "",
        "## Aliases and collisions",
        "",
        "The broadcast family includes `@gamecast`, `@gamecastlocal`, `@gamecastemote`, `@gamecastlocalemote` "
        "and `@we`. Each has a row and the compiled ACE oracle tests each spelling. The local variants retain "
        "the pinned global audience. The [ACE command manager](https://github.com/ACEmulator/ACE/blob/"
        f"{PIN}/Source/ACE.Server/Command/CommandManager.cs) treats `sudo` as an account-access wrapper. "
        "Prefixes and case variants do not create extra commands. A comment in `AdminCommands.cs` calls "
        "`@recall` an alias of `@home`, but the pinned attributes register only `home`. BetterACE dispatches the registered spelling.",
        "",
        "Three duplicate names account for the extra attributes. BetterACE selects the implemented "
        "`DeveloperCommands.HandleKnownObjs` over the empty handler in AdminCommands, the one-argument "
        "content `nudge` over the zero-argument world version, and the two-argument `deaf` stub over "
        "the one-argument stub. No duplicate adds a separate live route.",
        "",
        "## Saved positions",
        "",
        "Pinned `AdminCommands.HandleSave` and `HandleHome` use the first character of the first argument. "
        "Omitting it or passing 0 selects Sanctuary (position 4). Digits 1 through 9 select Save1 through Save9 "
        "(positions 17 through 25 in `ACE.Entity/Enum/Properties/PositionType.cs`). The simulation captures "
        "the accepted pose. A failed save leaves the previous slot and Sanctuary in place. Recalling a slot "
        "uses ordinary destination admission. Private success and travel Audit follow the durable receipt.",
        "",
        "Pinned `DeveloperCommands.HandleTeleType` takes the first three characters. BetterACE resolves "
        "Location from accepted physics and reads Sanctuary, quick slots, portal and lifestone links, "
        "LastPortal and TeleportedCharacter from the live position owner. Other position types are unavailable. "
        "The `Player_Location.TeleToPosition` dungeon adjustment and exact float string formatting remain unverified.",
        "",
        "The UDP test travels between the Academy and Holtburg, checks missing-slot replies, "
        "the saved SQLite positions and one Audit message per teleport. "
        "[Simulation tests](../crates/simulation/bace-simulation/tests/staff/teleports.rs) exercise "
        "the Sentinel role, rejected writes, repeated Sanctuary saves and the Developer access check.",
        "",
        "## Reproduction",
        "",
        "The [Sentinel housing toggle](housing-permissions.md#sentinel-barrier-toggle) lasts for one session. "
        "Separate simulation and SQLite tests cover restricted crossings, authority changes and storage transfers.",
        "",
        "At the pin, `WorldObjects/Player.cs:254–302` updates the appraisal target. "
        "`DeveloperCommands.HandleDist` requires a physics object. "
        "`WorldObjects/Container.cs:558` clears the carried object's location and "
        "`Landblock.cs:978–981` removes its physics on pickup. "
        "BetterACE checks the static root, region epoch and content revision again before reporting distances.",
        "",
        "Run `python3 docs/generate-staff-command-matrix.py --check` with Python 3.11 or later. "
        "Add `--ace PATH` to compare the original attribute names and access at the pin via read-only Git. "
        "Omit `--check` to regenerate. The script checks the [C# oracle](../crates/application/bace-admin/tests/fixtures/commands.json), "
        "[catalog](../crates/application/bace-admin/src/command_catalog), [compatibility decisions](../crates/application/bace-admin/src/command_compatibility.rs), "
        "[authorization](../crates/application/bace-admin/src/command_parser.rs) and "
        "[ingress list](../crates/application/bace-runtime/src/game_runtime/staff/help.rs) against the reviewed routes. "
        "It checks file and test references. Run the tests separately to verify behavior.",
        "",
        "```sh",
        "cargo test -p bace-admin --test commands --test command_compatibility",
        "cargo test -p bace-simulation --test staff --test staff_broadcast --test staff_magic",
        "cargo test -p bace-simulation --lib -- staff developer_luminance_waits",
        "cargo test -p bace-runtime --test staff_commands --test staff_compatibility --test staff_magic_assets",
        "cargo test -p bace-runtime --lib -- staff shard",
        "# With approved DATs and full native world and creation manifests",
        "# Use a fresh process per test because the treasure tables install once.",
        "cargo test -p bace-runtime --lib developer_distance_reads_the_identified_body_over_udp -- --ignored",
        "cargo test -p bace-runtime --lib developer_distance_static_and_carried_items_over_udp -- --ignored",
        "cargo test -p bace-runtime --lib sentinel_mrt_toggles_public_property_and_private_broadcast_over_udp -- --ignored",
        "cargo test -p bace-runtime --lib sentinel_buff_seven_saves_equipped_clothing_separately_from_player_spells -- --ignored",
        "cargo test -p bace-runtime --lib developer_saves_recalls_and_reads_quick_slots_across_regions -- --ignored",
        "cargo test -p bace-runtime --lib developer_title_grants_cross_the_owner_sqlite_and_udp -- --ignored",
        "cargo test -p bace-runtime --lib developer_teleloc_uses_admitted_holtburg_and_durable_placement -- --ignored",
        "cargo test -p bace-runtime --lib developer_telepoi_uses_accepted_poi_and_account_sudo -- --ignored",
        "cargo test -p bace-runtime --lib developer_telexyz_places_decimal_cell_and_xyzw_orientation -- --ignored",
        "cargo test -p bace-runtime --lib developer_teledungeon_places_the_authored_portal_destination -- --ignored",
        "```",
        "",
        "For an authorized Developer account, `@sudo telepoi Holtburg` exercises the verified destination. "
        "The lookup uses the accepted pack and the placement still requires admitted geometry.",
    ]
    for role in ROLES[2:]:
        text += [
            "", f"## {role}", "",
            "| Name | ACE channel | Min | Raw | ACE handler | Status | Scope and evidence |",
            "|---|---|---:|---|---|---|---|",
        ]
        for name, spec in sorted(catalog.items(), key=lambda item: item[0].lower()):
            if spec["access"] != role:
                continue
            status, note = proof[name]
            url = f"https://github.com/ACEmulator/ACE/blob/{PIN}/Source/ACE.Server/{spec['source']}"
            handler = f"[{spec['source'].split('/')[-1][:-3]}.{spec['handler']}]({url})"
            minimum = spec["min_args"].replace("-1", "–")
            raw = "Yes" if spec["include_raw"] == "true" else "No"
            text.append(f"| `{name}` | {spec['channel']} | {minimum} | {raw} | {handler} | {status} | {note} |")
    return "\n".join(text) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ace", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    result = render(args.ace)
    if args.check:
        check(REPORT.read_text() == result, "Refresh the staff matrix")
    else:
        REPORT.write_text(result)
