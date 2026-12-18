use super::super::load::check_config_text;
use super::{ApprovalMode, GATE_NAMES};
use crate::config::Severity;

fn approvals(text: &str) -> crate::config::Config {
    let full = format!(
        "{}\n[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n",
        text
    );
    check_config_text(std::path::Path::new("config.toml"), &full)
        .config
        .unwrap_or_else(|| panic!("config should have loaded: {text}"))
}

#[test]
fn every_gate_has_its_table_default() {
    let check = check_config_text(
        std::path::Path::new("config.toml"),
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n",
    );
    let cfg = check.config.as_ref().expect("empty approvals load");
    assert!(
        check
            .diagnostics
            .iter()
            .all(|d| !d.path.to_string().starts_with("approvals")),
        "an empty config gives no approvals diagnostic: {:?}",
        check.diagnostics
    );
    assert!(!cfg.approvals.yolo);
    assert!(cfg.approvals.safe_commands.add.is_empty());
    assert!(cfg.approvals.safe_commands.remove.is_empty());
    assert!(!cfg.approvals.ghost_commands);

    let gates = cfg.approvals.gates();
    assert_eq!(
        gates.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        GATE_NAMES.to_vec(),
        "the walk yields the 24 names in table order"
    );
    for (name, gate) in gates {
        let expected = if name == "commands" {
            ApprovalMode::Safe
        } else {
            ApprovalMode::Ask
        };
        assert_eq!(gate.mode(), expected, "{name}'s table default");
    }
}

#[test]
fn a_legacy_boolean_loads_with_a_warning() {
    let check = check_config_text(
        std::path::Path::new("config.toml"),
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n\n[approvals]\ncommands = true\nfile_edits = false\n",
    );
    let cfg = check
        .config
        .as_ref()
        .expect("a boolean must not refuse the load");
    assert_eq!(cfg.approvals.commands.mode(), ApprovalMode::Allow);
    assert_eq!(cfg.approvals.file_edits.mode(), ApprovalMode::Ask);

    let warnings: Vec<_> = check
        .diagnostics
        .iter()
        .filter(|d| {
            d.path.to_string() == "approvals.commands"
                || d.path.to_string() == "approvals.file_edits"
        })
        .collect();
    assert_eq!(warnings.len(), 2, "one warning per boolean: {:?}", warnings);
    for d in &warnings {
        assert_eq!(d.severity, Severity::Warning);
    }
    let commands = warnings
        .iter()
        .find(|d| d.path.to_string() == "approvals.commands")
        .unwrap();
    let file_edits = warnings
        .iter()
        .find(|d| d.path.to_string() == "approvals.file_edits")
        .unwrap();
    assert!(
        commands.message.contains("\"allow\""),
        "{}",
        commands.message
    );
    assert!(
        file_edits.message.contains("\"ask\""),
        "{}",
        file_edits.message
    );
    assert!(
        commands.location.is_some(),
        "the warning carries a line number"
    );
}

#[test]
fn safe_is_refused_outside_the_command_gates() {
    for (key, load, errors) in [
        ("commands", true, 0),
        ("remote_commands", true, 0),
        ("sudo", false, 1),
        ("mcp", false, 1),
    ] {
        let text = format!(
            "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n\n[approvals]\n{key} = \"safe\"\n"
        );
        let check = check_config_text(std::path::Path::new("config.toml"), &text);
        let errors_at_key: Vec<_> = check
            .diagnostics
            .iter()
            .filter(|d| {
                d.path.to_string() == format!("approvals.{key}") && d.severity == Severity::Error
            })
            .collect();
        assert_eq!(
            errors_at_key.len(),
            errors,
            "{key} = \"safe\": expected {errors} error(s), got {:?}",
            check.diagnostics
        );
        assert_eq!(
            check.config.is_some(),
            load,
            "{key} = \"safe\" and the load"
        );
        if load {
            let cfg = approvals(&format!("[approvals]\n{key} = \"safe\"\n"));
            let gate = cfg
                .approvals
                .gates()
                .into_iter()
                .find(|(name, _)| *name == key)
                .expect("the gate exists");
            assert_eq!(gate.1.mode(), ApprovalMode::Safe, "{key}");
        }
    }
}

#[test]
fn allow_on_a_floor_gate_is_an_error() {
    for (setting, errors) in [
        ("restart = \"allow\"", 1),
        ("new_hosts = true", 1),
        ("sandbox_escape = \"allow\"", 1),
        ("restart = \"deny\"", 0),
        ("new_hosts = \"ask\"", 0),
    ] {
        let text = format!(
            "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n\n[approvals]\n{setting}\n"
        );
        let check = check_config_text(std::path::Path::new("config.toml"), &text);
        let key = setting.split_whitespace().next().unwrap();
        let errors_at_key: Vec<_> = check
            .diagnostics
            .iter()
            .filter(|d| {
                d.path.to_string() == format!("approvals.{key}") && d.severity == Severity::Error
            })
            .collect();
        assert_eq!(
            errors_at_key.len(),
            errors,
            "{setting}: expected {errors} error(s), got {:?}",
            check.diagnostics
        );
        assert_eq!(
            check.config.is_some(),
            errors == 0,
            "{setting} and the load"
        );
    }
}

#[test]
fn an_unknown_mode_is_refused() {
    for setting in ["commands = \"maybe\"", "sudo = 1", "bogus = \"ask\""] {
        let text = format!(
            "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n\n[approvals]\n{setting}\n"
        );
        let check = check_config_text(std::path::Path::new("config.toml"), &text);
        assert!(
            check.config.is_none(),
            "{setting} must refuse the load: {:?}",
            check.config
        );
        assert!(
            check
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error),
            "{setting} carries an Error: {:?}",
            check.diagnostics
        );
    }
}

#[test]
fn ignored_safe_commands_entries_warn() {
    let text = "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n\n[approvals.safe_commands]\nadd = [\"htop\", \"\", \"/bin/x\"]\nremove = [\"git log\"]\n";
    let check = check_config_text(std::path::Path::new("config.toml"), text);
    let warnings: Vec<_> = check
        .diagnostics
        .iter()
        .filter(|d| {
            d.severity == Severity::Warning
                && d.path.to_string().starts_with("approvals.safe_commands")
        })
        .collect();
    assert_eq!(warnings.len(), 2, "exactly two warnings: {:?}", warnings);
    let paths: Vec<String> = warnings.iter().map(|d| d.path.to_string()).collect();
    assert!(
        paths.contains(&"approvals.safe_commands.add[1]".to_string()),
        "{paths:?}"
    );
    assert!(
        paths.contains(&"approvals.safe_commands.add[2]".to_string()),
        "{paths:?}"
    );
    assert!(check.config.is_some(), "a warning never refuses the load");
}

#[test]
fn a_gate_setting_round_trips_as_written() {
    let cfg = approvals("[approvals]\ncommands = true\nsudo = \"deny\"\n");
    let value = serde_json::to_value(&cfg.approvals).expect("serialize");
    assert_eq!(value["commands"], serde_json::Value::Bool(true));
    assert_eq!(value["sudo"], serde_json::Value::String("deny".into()));
}

// ── The tests moved from config/tests.rs, in modes ──────────────────────

#[test]
fn default_approvals_match_current_behavior() {
    let cfg = super::ApprovalsConfig::default();
    assert_eq!(
        cfg.commands.mode(),
        ApprovalMode::Safe,
        "read-only commands are approved without a prompt (M51 decision 3)"
    );
    assert_eq!(cfg.sudo.mode(), ApprovalMode::Ask);
    assert_eq!(cfg.scripts.mode(), ApprovalMode::Ask);
    assert_eq!(cfg.runbooks.mode(), ApprovalMode::Ask);
    assert_eq!(cfg.file_edits.mode(), ApprovalMode::Ask);
    assert!(!cfg.ghost_commands);
}

#[test]
fn approvals_config_parses_all_fields() {
    let check = check_config_text(
        std::path::Path::new("config.toml"),
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n\n[approvals]\ncommands = \"safe\"\nsudo = \"deny\"\nscripts = \"allow\"\nrunbooks = \"deny\"\nfile_edits = \"allow\"\nghost_commands = true\n",
    );
    let cfg = check
        .config
        .as_ref()
        .expect("every field as a string loads");
    assert_eq!(cfg.approvals.commands.mode(), ApprovalMode::Safe);
    assert_eq!(cfg.approvals.sudo.mode(), ApprovalMode::Deny);
    assert_eq!(cfg.approvals.scripts.mode(), ApprovalMode::Allow);
    assert_eq!(cfg.approvals.runbooks.mode(), ApprovalMode::Deny);
    assert_eq!(cfg.approvals.file_edits.mode(), ApprovalMode::Allow);
    assert!(cfg.approvals.ghost_commands);
    assert!(
        check
            .diagnostics
            .iter()
            .all(|d| !d.path.to_string().starts_with("approvals")),
        "no approvals diagnostic: {:?}",
        check.diagnostics
    );
}

#[test]
fn missing_approvals_section_uses_defaults() {
    let cfg = approvals("");
    assert_eq!(cfg.approvals.commands.mode(), ApprovalMode::Safe);
    assert_eq!(cfg.approvals.sudo.mode(), ApprovalMode::Ask);
    assert_eq!(cfg.approvals.scripts.mode(), ApprovalMode::Ask);
    assert_eq!(cfg.approvals.runbooks.mode(), ApprovalMode::Ask);
    assert_eq!(cfg.approvals.file_edits.mode(), ApprovalMode::Ask);
    assert!(!cfg.approvals.ghost_commands);
}

#[test]
fn partial_approvals_section_fills_remaining_defaults() {
    let cfg = approvals("[approvals]\nsudo = \"allow\"\n");
    assert_eq!(
        cfg.approvals.commands.mode(),
        ApprovalMode::Safe,
        "commands must still default to safe"
    );
    assert_eq!(cfg.approvals.sudo.mode(), ApprovalMode::Allow);
    assert_eq!(cfg.approvals.scripts.mode(), ApprovalMode::Ask);
    assert!(!cfg.approvals.ghost_commands);
}

#[test]
fn the_commands_default_is_safe() {
    assert_eq!(
        super::super::ApprovalsConfig::default().commands.mode(),
        ApprovalMode::Safe,
        "the commands gate defaults to safe"
    );
    // A config with no `[approvals]` table loads the same default.
    let cfg = approvals("");
    assert_eq!(
        cfg.approvals.commands.mode(),
        ApprovalMode::Safe,
        "no [approvals] table reads as the safe default"
    );
}
