//! The literal-secret readable-file warning (M46 phase 06a), driven through
//! the production `Config::check_file` on a real config.toml.

use std::os::unix::fs::PermissionsExt;

#[test]
fn check_file_warns_on_a_literal_secret_in_a_readable_file() {
    let _guard = daemoneye::test_home_guard();
    daemoneye::config::Config::ensure_dirs().expect("ensure_dirs");
    let path = daemoneye::config::etc_dir().join("config.toml");
    std::fs::write(
        &path,
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"m\"\n\
         input_cost_per_mtok = 3.0\noutput_cost_per_mtok = 15.0\n\
         api_key = \"sk-literal-e2e\"\n",
    )
    .expect("write config.toml");

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod 644");
    let out = daemoneye::config::Config::check_file();
    let hit = out
        .diagnostics
        .iter()
        .find(|d| d.path.to_string() == "models.default.api_key")
        .unwrap_or_else(|| panic!("0o644 must warn: {:?}", out.diagnostics));
    assert_eq!(
        hit.severity,
        daemoneye::config::Severity::Warning,
        "a readable literal warns, never refuses"
    );

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod 600");
    let out = daemoneye::config::Config::check_file();
    assert!(
        !out.diagnostics
            .iter()
            .any(|d| d.path.to_string() == "models.default.api_key"),
        "0o600 warns on nothing: {:?}",
        out.diagnostics
    );
}
