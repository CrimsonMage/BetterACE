use bace_config::{PlayerCommandsConfig, ServerConfig};

#[test]
fn player_command_flags_default_to_ace_policy_and_reject_typos() {
    let source = include_str!("../../../../tests/fixtures/config/server.toml");
    let defaults = ServerConfig::parse(source).unwrap().player_commands;
    assert_eq!(
        defaults,
        PlayerCommandsConfig {
            player_config_command: false,
            quest_info_enabled: false,
            version_info_enabled: false,
            reportbug_enabled: false,
        }
    );
    let source = format!("{source}\n[player_commands]\nquest_info_enabled = true\n");
    let enabled = ServerConfig::parse(&source).unwrap().player_commands;
    assert_eq!(
        enabled,
        PlayerCommandsConfig {
            quest_info_enabled: true,
            ..defaults
        }
    );
    assert!(ServerConfig::parse(&format!("{source}enable_all=true\n")).is_err());
}
