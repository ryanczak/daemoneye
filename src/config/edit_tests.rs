//! Unit tests for the config edit core (`plan_edit` and
//! `write_config_atomically`). Fixtures are inline texts with a minimal
//! valid `[models.default]` block; writes go to a `tempfile::tempdir()`
//! only — never `config_dir()`.

use std::path::Path;

use super::{Edit, EditError, plan_edit, write_config_atomically};

const BASE: &str = "#:schema ./config.schema.json\n\
                    # the user's notes\n\
                    [models.default]\n\
                    provider = \"anthropic\"\n\
                    model = \"claude-sonnet-4-6\"\n";

fn plan(current: &str, edit: &Edit) -> Result<super::EditPlan, EditError> {
    plan_edit(Path::new("config.toml"), current, edit)
}

fn set(current: &str, key: &str, value: &str) -> Result<super::EditPlan, EditError> {
    plan(
        current,
        &Edit::Set {
            key: key.to_string(),
            value: value.to_string(),
        },
    )
}

fn unset(current: &str, key: &str) -> Result<super::EditPlan, EditError> {
    plan(
        current,
        &Edit::Unset {
            key: key.to_string(),
        },
    )
}

fn invalid(result: Result<super::EditPlan, EditError>) -> String {
    match result {
        Err(EditError::Invalid(reason)) => reason,
        Err(EditError::Refused(errors)) => panic!("refused, not invalid: {errors:?}"),
        Ok(p) => panic!("expected Invalid, got a plan: {:?}", p.candidate),
    }
}

fn refused(result: Result<super::EditPlan, EditError>) -> String {
    match result {
        Err(EditError::Refused(errors)) => errors
            .iter()
            .map(|d| d.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
        Err(EditError::Invalid(reason)) => panic!("invalid, not refused: {reason}"),
        Ok(p) => panic!("expected Refused, got a plan: {:?}", p.candidate),
    }
}

fn ok(result: Result<super::EditPlan, EditError>) -> super::EditPlan {
    match result {
        Ok(p) => p,
        Err(e) => panic!("expected a plan, got: {e}"),
    }
}

// ── Set: preservation ────────────────────────────────────────────────────

#[test]
fn a_set_keeps_the_comments_order_and_schema_line() {
    let text = format!("{BASE}[webhook]\nport = 9393\n");
    let plan = ok(set(&text, "webhook.port", "9500"));
    assert!(
        plan.candidate
            .starts_with("#:schema ./config.schema.json\n")
    );
    assert!(plan.candidate.contains("# the user's notes\n"));
    let webhook = plan
        .candidate
        .find("[webhook]")
        .expect("webhook stays after models");
    assert!(plan.candidate.find("[models.default]").unwrap() < webhook);
    assert!(plan.candidate.contains("port = 9500"));
    assert!(!plan.diff.is_empty());
}

#[test]
fn a_set_on_an_existing_key_keeps_its_trailing_comment() {
    let text = format!("{BASE}[webhook]\nport = 9393 # the port\n");
    let plan = ok(set(&text, "webhook.port", "9500"));
    assert!(
        plan.candidate.contains("port = 9500 # the port"),
        "the trailing comment survives: {}",
        plan.candidate
    );
}

#[test]
fn a_set_creates_implicit_parents_without_a_hosts_header() {
    let plan = ok(set(BASE, "hosts.web01.ssh", "\"me@web01\""));
    assert!(
        plan.candidate.contains("[hosts.web01]"),
        "{}",
        plan.candidate
    );
    assert!(
        !plan.candidate.contains("\n[hosts]\n"),
        "no bare [hosts] header: {}",
        plan.candidate
    );
}

#[test]
fn a_set_inside_an_inline_table_reaches_the_leaf() {
    let text = format!("{BASE}provider = {{ openai = {{ base_url = \"http://a\" }} }}\n");
    let text = text.replace("provider = \"anthropic\"\n", "");
    let plan = ok(set(
        &text,
        "models.default.provider.openai.base_url",
        "\"http://b\"",
    ));
    assert!(
        plan.candidate.contains("base_url = \"http://b\""),
        "{}",
        plan.candidate
    );
}

#[test]
fn a_set_on_an_array_element_and_an_out_of_range_index() {
    let text = format!(
        "{BASE}[[notifications.route]]\nsink = \"history\"\n[[notifications.route]]\nsink = \"chat_notice\"\n"
    );
    let plan = ok(set(&text, "notifications.route[1].sink", "\"analyze\""));
    assert!(
        plan.candidate.contains("sink = \"analyze\""),
        "{}",
        plan.candidate
    );
    assert!(plan.candidate.contains("sink = \"history\""));
    let reason = invalid(set(&text, "notifications.route[5].sink", "\"analyze\""));
    assert!(
        reason.contains("[5]") && reason.contains("holds 2"),
        "{reason}"
    );
}

#[test]
fn a_bare_word_is_a_string_and_a_number_is_an_integer() {
    let plan = ok(set(BASE, "models.default.model", "sre"));
    assert!(
        plan.candidate.contains("model = \"sre\""),
        "{}",
        plan.candidate
    );
    let plan = ok(set(BASE, "webhook.port", "9500"));
    assert!(plan.candidate.contains("port = 9500"), "{}", plan.candidate);
    assert!(!plan.candidate.contains("port = \"9500\""));
}

#[test]
fn a_bare_duration_word_needs_no_quotes() {
    let plan = ok(set(BASE, "webhook.dedup_window", "1h"));
    assert!(
        plan.candidate.contains("dedup_window = \"1h\""),
        "{}",
        plan.candidate
    );
}

// ── Unset ────────────────────────────────────────────────────────────────

#[test]
fn an_unset_removes_a_key_a_table_and_an_array_element() {
    let text = format!(
        "{BASE}[webhook]\nport = 9500\n\n[[notifications.route]]\nsink = \"history\"\n[[notifications.route]]\nsink = \"chat_notice\"\n"
    );
    let plan = ok(unset(&text, "webhook.port"));
    assert!(
        !plan.candidate.contains("port = 9500"),
        "{}",
        plan.candidate
    );
    assert!(plan.candidate.contains("[webhook]"));

    let plan = ok(unset(&text, "webhook"));
    assert!(!plan.candidate.contains("[webhook]"), "{}", plan.candidate);

    let plan = ok(unset(&text, "notifications.route[0]"));
    assert!(
        !plan.candidate.contains("sink = \"history\""),
        "{}",
        plan.candidate
    );
    assert!(plan.candidate.contains("sink = \"chat_notice\""));
}

#[test]
fn an_unset_of_an_absent_key_is_refused() {
    let text = format!("{BASE}[webhook]\nport = 9500\n");
    let reason = invalid(unset(&text, "webhook.bind_addr"));
    assert!(
        reason.contains("is not set in config.toml"),
        "names the absence: {reason}"
    );
}

// ── The check and the refusals ───────────────────────────────────────────

#[test]
fn a_bad_value_is_refused_with_a_diagnostic_naming_the_key() {
    let text = format!("{BASE}[webhook]\nport = 9500\n");
    let rendered = refused(set(&text, "webhook.port", "\"x\""));
    assert!(
        rendered.contains("webhook.port"),
        "the diagnostic names the key: {rendered}"
    );
}

#[test]
fn an_unknown_key_is_refused_with_a_did_you_mean() {
    let text = format!("{BASE}[webhook]\nport = 9500\n");
    let reason = invalid(set(&text, "webhook.prot", "9500"));
    assert!(reason.contains("did you mean `port`"), "{reason}");
}

#[test]
fn setting_a_table_is_refused() {
    let text = format!("{BASE}[webhook]\nport = 9500\n");
    let reason = invalid(set(&text, "webhook", "1"));
    assert!(reason.contains("set its keys one by one"), "{reason}");
}

// ── Secrets ──────────────────────────────────────────────────────────────

#[test]
fn a_secret_literal_is_refused_and_the_env_form_is_accepted() {
    let text = format!("{BASE}[webhook]\nport = 9500\n");
    let reason = invalid(set(&text, "webhook.secret", "\"sk-live-123\""));
    assert!(
        reason.contains("a secret is never set as a literal"),
        "{reason}"
    );
    let plan = ok(set(&text, "webhook.secret", "{ env = \"WEBHOOK_SECRET\" }"));
    assert!(
        plan.candidate.contains("env = \"WEBHOOK_SECRET\""),
        "{}",
        plan.candidate
    );
}

#[test]
fn a_secret_literal_inside_an_inline_table_is_refused() {
    let text = format!("{BASE}api_key = {{ env = \"ANTHROPIC_API_KEY\" }}\n");
    let reason = invalid(set(&text, "models.default.api_key", "\"sk-inline-secret\""));
    assert!(
        reason.contains("a secret is never set as a literal"),
        "{reason}"
    );
    let plan = ok(set(&text, "models.default.api_key", "{ env = \"A\" }"));
    assert!(plan.candidate.contains("env = \"A\""), "{}", plan.candidate);
}

#[test]
fn the_same_secret_literal_already_in_the_file_is_accepted() {
    let text = format!("{BASE}[webhook]\nsecret = \"sk-already-there\"\n");
    let plan = ok(set(&text, "webhook.port", "9500"));
    assert!(
        plan.candidate.contains("sk-already-there"),
        "{}",
        plan.candidate
    );
}

#[test]
fn a_diff_never_shows_a_secret_already_in_the_file() {
    let text = format!("{BASE}[webhook]\nsecret = \"sk-live-abcdef\"\nport = 9500\n");
    let plan = ok(set(&text, "webhook.port", "9501"));
    assert!(
        !plan.diff.contains("sk-live-abcdef"),
        "the diff masks the secret: {}",
        plan.diff
    );
    assert!(plan.diff.contains("<secret>"), "{}", plan.diff);
    assert!(
        plan.candidate.contains("sk-live-abcdef"),
        "the candidate is unmasked — only the diff is: {}",
        plan.candidate
    );
}

// ── The plan's metadata ──────────────────────────────────────────────────

#[test]
fn the_plan_reports_the_reload_class_and_carries_the_warnings() {
    let text = format!(
        "{BASE}input_cost_per_mtok = 3.0\noutput_cost_per_mtok = 15.0\n[webhook]\nport = 9500\n"
    );
    let plan = ok(set(&text, "webhook.port", "9501"));
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    assert!(matches!(plan.reload, super::ReloadClass::Restart));
    let plan = ok(set(
        &format!("{BASE}input_cost_per_mtok = 3.0\noutput_cost_per_mtok = 15.0\n"),
        "models.default.model",
        "\"claude-opus-4-6\"",
    ));
    assert!(matches!(plan.reload, super::ReloadClass::Live));
}

// ── The write ────────────────────────────────────────────────────────────

#[test]
fn an_atomic_write_leaves_mode_0600_and_no_tmp_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, BASE).expect("write");

    write_config_atomically(&path, BASE, &format!("{BASE}# new\n")).expect("the write succeeds");
    let written = std::fs::read_to_string(&path).expect("read back");
    assert!(written.contains("# new"));
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "the file is 0600: {mode:o}");
    let count = std::fs::read_dir(dir.path())
        .expect("dir")
        .filter_map(|e| e.ok())
        .count();
    assert_eq!(count, 1, "no temporary file is left behind");
}

#[test]
fn a_write_is_refused_when_the_file_changed_since_it_was_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, BASE).expect("write");
    let error = write_config_atomically(&path, "[stale]\nold = 1\n", "[fresh]\nnew = 2\n")
        .expect_err("the write refuses");
    assert!(
        error.to_string().contains("changed since it was read"),
        "{error}"
    );
    let on_disk = std::fs::read_to_string(&path).expect("read");
    assert_eq!(on_disk, BASE, "nothing was written");
}

#[test]
fn a_write_to_a_missing_file_treats_it_as_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    write_config_atomically(&path, "", "[models.default]\n").expect("the write succeeds");
    let written = std::fs::read_to_string(&path).expect("read back");
    assert_eq!(written, "[models.default]\n");
}

// ── Every accepted candidate checks clean with the real check ────────────

#[test]
fn every_accepted_candidate_checks_clean() {
    let cases: Vec<(&str, Edit)> = vec![
        (
            "webhook.port",
            Edit::Set {
                key: "webhook.port".into(),
                value: "9500".into(),
            },
        ),
        (
            "hosts.web01.ssh",
            Edit::Set {
                key: "hosts.web01.ssh".into(),
                value: "\"me@web01\"".into(),
            },
        ),
        (
            "notifications.route[0].sink",
            Edit::Set {
                key: "notifications.route[0].sink".into(),
                value: "\"analyze\"".into(),
            },
        ),
        (
            "webhook",
            Edit::Unset {
                key: "webhook".into(),
            },
        ),
    ];
    for (name, edit) in cases {
        let text = format!(
            "{BASE}[webhook]\nport = 9500\n\n[[notifications.route]]\nsink = \"history\"\n"
        );
        let plan = plan(&text, &edit).unwrap_or_else(|e| panic!("{name}: {e}"));
        let check = crate::config::check_config_text(Path::new("config.toml"), &plan.candidate);
        let errors: Vec<String> = check
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::Severity::Error)
            .map(|d| d.to_string())
            .collect();
        assert!(
            errors.is_empty(),
            "{name}: the candidate must check clean: {errors:?}\n{}",
            plan.candidate
        );
        assert!(
            check.config.is_some(),
            "{name}: no config from the candidate"
        );
    }
}

const DOTTED: &str = "[models.default]\n\
                      provider = \"anthropic\"\n\
                      model = \"claude-sonnet-4-6\"\n\
                      [models.\"gpt-4.1\"]\n\
                      provider = \"openai\"\n\
                      model = \"gpt-4.1\"\n\
                      api_key = \"sk-dotted-literal\"\n";

#[test]
fn a_literal_under_a_dotted_table_name_does_not_block_an_unrelated_edit() {
    let plan = ok(set(DOTTED, "webhook.port", "9501"));
    assert!(plan.candidate.contains("port = 9501"), "{}", plan.candidate);
    assert!(!plan.diff.is_empty());
    assert!(!plan.diff.contains("sk-dotted-literal"), "{}", plan.diff);
}

#[test]
fn a_new_literal_under_a_dotted_table_name_is_refused() {
    let reason = invalid(set(DOTTED, "models.\"gpt-4.1\".api_key", "sk-other"));
    assert!(reason.contains("never set as a literal"), "{reason}");
    assert!(!reason.contains("sk-other"), "{reason}");
    let plan = ok(set(
        DOTTED,
        "models.\"gpt-4.1\".api_key",
        "{ env = \"OPENAI_API_KEY\" }",
    ));
    assert!(!plan.diff.contains("sk-dotted-literal"), "{}", plan.diff);
}

#[test]
fn an_inline_array_element_is_set_and_unset_by_index() {
    let text = format!(
        "{BASE}[notifications]\nroute = [{{ sink = \"history\" }}, {{ sink = \"chat_notice\" }}]\n"
    );
    let plan = ok(set(&text, "notifications.route[1].sink", "analyze"));
    assert!(
        plan.candidate
            .contains("route = [{ sink = \"history\" }, { sink = \"analyze\" }]"),
        "{}",
        plan.candidate
    );
    let plan = ok(unset(&text, "notifications.route[0]"));
    assert!(
        plan.candidate
            .contains("route = [ { sink = \"chat_notice\" }]")
            || plan
                .candidate
                .contains("route = [{ sink = \"chat_notice\" }]"),
        "{}",
        plan.candidate
    );
    assert!(!plan.candidate.contains("history"), "{}", plan.candidate);
    let reason = invalid(set(&text, "notifications.route[2].sink", "history"));
    assert!(reason.contains("holds 2"), "{reason}");
}

// ── Set: whole elements of an array of tables (M46 09c) ──────────────────

fn routes_text() -> String {
    format!(
        "{BASE}# note\n[[notifications.route]]\nsink = \"history\"\n[[notifications.route]]\nsink = \"chat_notice\"\n[webhook]\nport = 9393\n"
    )
}

#[test]
fn an_array_of_tables_element_is_appended_after_the_last() {
    let plan = ok(set(
        &routes_text(),
        "notifications.route[2]",
        "{ sink = \"analyze\", min_severity = \"info\" }",
    ));
    let candidate = &plan.candidate;
    let first = candidate
        .find("[[notifications.route]]")
        .unwrap_or_else(|| panic!("no route header: {candidate}"));
    let second = candidate[first + 1..]
        .find("[[notifications.route]]")
        .map(|i| i + first + 1)
        .unwrap_or_else(|| panic!("only one route header: {candidate}"));
    let third = candidate[second + 1..]
        .find("[[notifications.route]]")
        .map(|i| i + second + 1)
        .unwrap_or_else(|| panic!("only two route headers: {candidate}"));
    let webhook = candidate
        .find("[webhook]")
        .expect("webhook stays after the routes");
    assert!(
        second < third && third < webhook,
        "the new element comes after the last old one and before [webhook]: {candidate}"
    );
    assert!(
        candidate[third..webhook].contains("sink = \"analyze\""),
        "{candidate}"
    );
    assert!(
        candidate.contains("# note\n[[notifications.route]]"),
        "the note stays directly above the first header: {candidate}"
    );
    assert!(
        candidate[second..third].contains("sink = \"chat_notice\""),
        "the second route is untouched: {candidate}"
    );
    assert!(
        matches!(plan.reload, super::ReloadClass::Live),
        "the route's reload class is live: {:?}",
        plan.reload
    );
    assert!(
        !candidate.lines().any(|l| l.ends_with(' ')),
        "no line ends in a space: {candidate}"
    );
}

#[test]
fn an_array_of_tables_element_is_replaced_in_place() {
    let plan = ok(set(
        &routes_text(),
        "notifications.route[0]",
        "{ sink = \"analyze\", min_severity = \"info\" }",
    ));
    let candidate = &plan.candidate;
    let first = candidate
        .find("[[notifications.route]]")
        .expect("a route header stays");
    let second = candidate[first + 1..]
        .find("[[notifications.route]]")
        .map(|i| i + first + 1)
        .expect("both routes stay");
    assert!(
        candidate[first..second].contains("sink = \"analyze\""),
        "the first element's keys are replaced: {candidate}"
    );
    assert!(
        candidate[first..second].contains("min_severity = \"info\""),
        "{candidate}"
    );
    assert!(
        !candidate[first..second].contains("history"),
        "the old keys are gone: {candidate}"
    );
    assert!(
        candidate.contains("# note\n[[notifications.route]]"),
        "the note stays above the replaced header: {candidate}"
    );
    assert!(
        candidate[second..].contains("sink = \"chat_notice\""),
        "the second route is unchanged: {candidate}"
    );
}

#[test]
fn a_whole_element_must_be_a_table() {
    let reason = invalid(set(&routes_text(), "notifications.route[0]", "history"));
    assert!(
        reason.contains('{'),
        "the reason shows the {{ key = value }} form: {reason}"
    );
}

#[test]
fn an_index_past_the_end_is_refused_for_a_new_element() {
    let reason = invalid(set(
        &routes_text(),
        "notifications.route[3]",
        "{ sink = \"analyze\" }",
    ));
    assert!(
        reason.contains("holds 2"),
        "the reason names the length: {reason}"
    );
}

#[test]
fn an_appended_route_is_checked() {
    let reason = refused(set(
        &routes_text(),
        "notifications.route[2]",
        "{ sink = \"nowhere\" }",
    ));
    assert!(
        reason.contains("notifications.route[2]"),
        "the refusal names the route's key path: {reason}"
    );
}

#[test]
fn an_inline_array_takes_an_appended_element() {
    let text = format!("{BASE}[notifications]\nroute = [{{ sink = \"history\" }}]\n");
    let plan = ok(set(
        &text,
        "notifications.route[1]",
        "{ sink = \"analyze\" }",
    ));
    let candidate = &plan.candidate;
    let route = candidate
        .find("route = [")
        .expect("the inline array stays inline");
    let end = candidate[route..]
        .find("]")
        .map(|i| i + route)
        .expect("the array closes");
    let element = &candidate[route..=end];
    assert!(
        element.matches("sink").count() == 2,
        "two elements, both inline: {candidate}"
    );
    assert!(element.contains("analyze"), "{candidate}");
}

#[test]
fn the_first_route_creates_an_array_of_tables() {
    let plan = ok(set(
        BASE,
        "notifications.route[0]",
        "{ sink = \"analyze\", min_severity = \"info\" }",
    ));
    assert!(
        plan.candidate.matches("[[notifications.route]]").count() == 1,
        "one [[notifications.route]] header: {}",
        plan.candidate
    );
    let reason = invalid(set(
        BASE,
        "notifications.route[1]",
        "{ sink = \"analyze\" }",
    ));
    assert!(reason.contains("holds 0"), "{reason}");
}

#[test]
fn an_unset_keeps_the_other_tables_and_their_comments() {
    let text = format!(
        "{BASE}[[notifications.route]]\nsink = \"history\"\n# keep\n[[notifications.route]]\nsink = \"chat_notice\"\n"
    );
    let plan = ok(unset(&text, "notifications.route[0]"));
    let candidate = &plan.candidate;
    assert!(
        !candidate.contains("history"),
        "the first route is gone: {candidate}"
    );
    assert!(
        candidate.contains("# keep\n[[notifications.route]]"),
        "the note stays directly above the kept header: {candidate}"
    );
    assert!(
        candidate.contains("sink = \"chat_notice\""),
        "the second route survives: {candidate}"
    );
    assert!(
        candidate.matches("[[notifications.route]]").count() == 1,
        "one route header remains: {candidate}"
    );
}

#[test]
fn an_array_of_tables_element_appends_at_depth() {
    let text = format!(
        "{BASE}[sandbox]\n\n[[sandbox.profile.default.secrets]]\n\
         service = \"github\"\n\
         source = {{ from_env = \"GH_TOKEN\" }}\n"
    );
    let plan = ok(set(
        &text,
        "sandbox.profile.default.secrets[1]",
        "{ service = \"anthropic\", source = { from_env = \"ANTHROPIC_KEY\" } }",
    ));
    assert!(
        plan.candidate
            .matches("[[sandbox.profile.default.secrets]]")
            .count()
            == 2,
        "two secrets tables: {}",
        plan.candidate
    );
    assert!(
        plan.candidate.contains("service = \"anthropic\""),
        "{}",
        plan.candidate
    );
}
#[test]
fn an_unreadable_file_is_not_read_as_empty() {
    use std::os::unix::fs::PermissionsExt;
    if crate::util::effective_uid() == 0 {
        return; // root reads a mode-0000 file
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, BASE).expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    let result = write_config_atomically(&path, "", "[webhook]\nport = 1\n");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    assert!(
        result.is_err(),
        "an unreadable file must not count as empty"
    );
    assert_eq!(std::fs::read_to_string(&path).expect("read"), BASE);
}

#[test]
fn the_plan_debug_never_shows_a_literal_secret() {
    let plan = ok(set(DOTTED, "webhook.port", "9501"));
    let debug = format!("{plan:?}");
    assert!(!debug.contains("sk-dotted-literal"), "{debug}");
    assert!(debug.contains("bytes"), "{debug}");
}

#[test]
fn a_secret_literal_in_an_inline_table_set_at_a_model_is_refused() {
    let reason = invalid(set(
        BASE,
        "models.other",
        "{ provider = \"anthropic\", model = \"m\", api_key = \"sk-inline-literal\" }",
    ));
    assert!(reason.contains("never set as a literal"), "{reason}");
    let plan = ok(set(
        BASE,
        "models.other",
        "{ provider = \"anthropic\", model = \"m\", api_key = { env = \"X\" } }",
    ));
    assert!(
        plan.candidate.contains("[models.default]"),
        "{}",
        plan.candidate
    );
}

/// M46 08d: the pending-file allowance forgives only the named file's
/// read error; any other missing secret file is still a refusal.
#[test]
fn a_pending_secret_file_is_allowed_and_only_that_one() {
    let edit = |file: &str| Edit::Set {
        key: "models.default.api_key".to_string(),
        value: format!("{{ file = \"{file}\" }}"),
    };
    let pending = "/nonexistent-08d/secrets/models.default.api_key";
    let path = Path::new("config.toml");
    refused(plan(BASE, &edit(pending)));
    let plan = super::plan_edit_with_pending_secret_file(path, BASE, &edit(pending), pending)
        .expect("the pending file's own error is allowed");
    assert!(plan.candidate.contains(pending), "{}", plan.candidate);
    let other = "/nonexistent-08d/secrets/other";
    let refusal = super::plan_edit_with_pending_secret_file(path, BASE, &edit(other), pending)
        .expect_err("another missing file is still refused");
    assert!(matches!(refusal, EditError::Refused(_)), "{refusal}");
}

#[test]
fn a_list_inside_an_inline_table_takes_an_append_and_an_unset() {
    let text = format!(
        "{BASE}[sandbox.profile.web]\nnetwork = {{ proxy = {{ allow = [\"a.example\", \"b.example\"] }} }}\n"
    );
    let key = "sandbox.profile.web.network.proxy.allow";
    let plan = ok(set(&text, &format!("{key}[2]"), "\"c.example\""));
    let candidate = &plan.candidate;
    let a = candidate.find("a.example").expect("a.example stays");
    let b = candidate.find("b.example").expect("b.example stays");
    let c = candidate
        .find("c.example")
        .unwrap_or_else(|| panic!("c.example appended: {candidate}"));
    assert!(a < b && b < c, "the three hosts in order: {candidate}");

    let plan = ok(unset(&text, &format!("{key}[0]")));
    assert!(
        plan.candidate.contains("b.example") && !plan.candidate.contains("a.example"),
        "element 0 removed, element 1 kept: {}",
        plan.candidate
    );
    assert!(
        plan.candidate.contains("allow = [\"b.example\"]"),
        "the new first element takes the old one's spacing: {}",
        plan.candidate
    );

    let reason = invalid(set(&text, &format!("{key}[3]"), "\"d.example\""));
    assert!(reason.contains("holds 2"), "{reason}");
    assert!(
        !reason.contains("[3][3]"),
        "the index is named once: {reason}"
    );
}
