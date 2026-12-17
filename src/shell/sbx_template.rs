//! The `sbx template` subcommands: argv builders for save / ls / rm, the
//! `template ls --json` parser, and the create-time template flags. Pure —
//! callers spawn. A child module of `src/shell/mod.rs`, re-exported from
//! `shell::sbx`, the way `sbx_env` is.

/// Argv for `sbx --no-input template save <name> <tag>`. Local sandboxes
/// only: a template is built from a stopped local sandbox, so no
/// `cloud_first`.
pub fn template_save_args(name: &str, tag: &str) -> Vec<String> {
    vec![
        "--no-input".to_string(),
        "template".to_string(),
        "save".to_string(),
        name.to_string(),
        tag.to_string(),
    ]
}

/// Argv for `sbx template ls --json`.
pub fn template_ls_args() -> Vec<String> {
    vec![
        "template".to_string(),
        "ls".to_string(),
        "--json".to_string(),
    ]
}

/// Argv for `sbx template rm --force <tag>`.
pub fn template_rm_args(tag: &str) -> Vec<String> {
    vec![
        "template".to_string(),
        "rm".to_string(),
        "--force".to_string(),
        tag.to_string(),
    ]
}

/// One image from `sbx template ls --json`: a saved template or one of
/// sbx's own kit-source images. `flavor` is present on saved templates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateImage {
    pub repository: String,
    pub tag: String,
    pub id: String,
    pub created_at: String,
    pub size: u64,
    pub flavor: Option<String>,
}

impl TemplateImage {
    /// The tag a profile's `template` key names: `<repository>:<tag>`,
    /// with the default registry's library prefix removed.
    pub fn short_ref(&self) -> String {
        let repository = self
            .repository
            .strip_prefix("docker.io/library/")
            .unwrap_or(&self.repository);
        format!("{repository}:{}", self.tag)
    }
}

#[derive(serde::Deserialize)]
struct RawTemplateImage {
    repository: String,
    tag: String,
    id: String,
    created_at: String,
    size: u64,
    flavor: Option<String>,
}

/// Parse one `sbx template ls --json` answer: a bare array of images.
/// Unknown keys are ignored; an entry without `repository` or `tag` is
/// unparsable. `None` on unparseable JSON; `Some(vec![])` for `[]`.
pub fn parse_template_ls_json(stdout: &str) -> Option<Vec<TemplateImage>> {
    let entries: Vec<RawTemplateImage> = serde_json::from_str(stdout.trim()).ok()?;
    Some(
        entries
            .into_iter()
            .map(|t| TemplateImage {
                repository: t.repository,
                tag: t.tag,
                id: t.id,
                created_at: t.created_at,
                size: t.size,
                flavor: t.flavor,
            })
            .collect(),
    )
}

/// The effective pull policy of a create with `template` and `pull` set:
/// an explicit `pull` wins; unset means `never` with a template and
/// `missing` without one.
pub fn effective_pull(template: Option<&str>, pull: Option<&str>) -> &'static str {
    match pull {
        Some("always") => "always",
        Some("missing") => "missing",
        Some("never") => "never",
        Some(_) | None if template.is_some() => "never",
        _ => "missing",
    }
}

/// Apply a profile's template and pull policy to a `sbx create` argv:
/// set the value after the existing `--pull` to the effective policy (a
/// cloud argv has no `--pull` and is left alone), and, when `template` is
/// set, insert `-t <template>` before the workload (the argv's last
/// element).
pub fn apply_template_args(argv: &mut Vec<String>, template: Option<&str>, pull: Option<&str>) {
    let policy = effective_pull(template, pull);
    if let Some(index) = argv.iter().position(|a| a == "--pull")
        && let Some(slot) = argv.get_mut(index + 1)
    {
        *slot = policy.to_string();
    }
    if let Some(template) = template {
        let workload = argv.pop();
        argv.push("-t".to_string());
        argv.push(template.to_string());
        if let Some(workload) = workload {
            argv.push(workload);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_argv() -> Vec<String> {
        [
            "create",
            "--name",
            "n",
            "--no-progress",
            "--pull",
            "missing",
            "--memory",
            "1g",
            "shell",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn cloud_argv() -> Vec<String> {
        [
            "--cloud",
            "create",
            "--name",
            "n",
            "--no-progress",
            "--ttl",
            "1h",
            "shell",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn one(flavor: Option<&str>) -> TemplateImage {
        TemplateImage {
            repository: "docker.io/library/m50-probe-tpl".to_string(),
            tag: "v1".to_string(),
            id: "sha256:7235e6218a9a1a6d3d531503151bf8268137dfff30443181b9523cf24c5887a7"
                .to_string(),
            created_at: "2026-12-17T07:07:44Z".to_string(),
            size: 233444261,
            flavor: flavor.map(str::to_string),
        }
    }

    #[test]
    fn template_argv_builders() {
        assert_eq!(
            template_save_args("n", "my-env:v1"),
            ["--no-input", "template", "save", "n", "my-env:v1"]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            template_ls_args(),
            ["template", "ls", "--json"]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            template_rm_args("my-env:v1"),
            ["template", "rm", "--force", "my-env:v1"]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn template_ls_parses_the_captured_shapes() {
        let with_flavor = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/sbx/v0.56.0/template-ls-one.json"
        ))
        .unwrap_or_else(|e| panic!("the fixture reads: {e}"));
        assert_eq!(
            parse_template_ls_json(&with_flavor),
            Some(vec![one(Some("shell"))])
        );
        let without_flavor = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/sbx/v0.56.0/template-ls-kit-src.json"
        ))
        .unwrap_or_else(|e| panic!("the fixture reads: {e}"));
        assert_eq!(
            parse_template_ls_json(&without_flavor),
            Some(vec![TemplateImage {
                repository: "docker.io/library/sbx-kit-src".to_string(),
                tag: "kit-fff265eb6e39".to_string(),
                id: "sha256:28084281030cdd748620658338e05e43723f3980af65a9091cb469330a988f71"
                    .to_string(),
                created_at: "2026-12-13T21:49:31Z".to_string(),
                size: 8730,
                flavor: None,
            }])
        );
        assert_eq!(parse_template_ls_json("[]"), Some(vec![]));
    }

    #[test]
    fn template_ls_parses_the_v0_57_0_captures() {
        let with_flavor = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/sbx/v0.57.0/template-ls-one.json"
        ))
        .unwrap_or_else(|e| panic!("the fixture reads: {e}"));
        assert_eq!(
            parse_template_ls_json(&with_flavor),
            Some(vec![TemplateImage {
                repository: "docker.io/library/m57-probe-tpl".to_string(),
                tag: "v1".to_string(),
                id: "sha256:f5746e94107257c1fc1b6b8af1af8dd2d139fd1e31929a8956292d5671102c84"
                    .to_string(),
                created_at: "2026-12-17T16:00:39Z".to_string(),
                size: 233471212,
                flavor: Some("shell".to_string()),
            }]),
            "the saved template carries its flavor"
        );
        let without_flavor = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/sbx/v0.57.0/template-ls-kit-src.json"
        ))
        .unwrap_or_else(|e| panic!("the fixture reads: {e}"));
        assert_eq!(
            parse_template_ls_json(&without_flavor),
            Some(vec![TemplateImage {
                repository: "docker.io/library/sbx-kit-src".to_string(),
                tag: "kit-0f8af3858040".to_string(),
                id: "sha256:80b4c80a42eeb6a791f2f5ebeeb7285da1ec3d124191e5dd3227114abfba68d4"
                    .to_string(),
                created_at: "2026-12-13T21:49:14Z".to_string(),
                size: 5920,
                flavor: None,
            }]),
            "a kit-source image has no flavor"
        );
    }

    #[test]
    fn template_ls_rejects_garbage() {
        assert_eq!(parse_template_ls_json("not json"), None);
        assert_eq!(parse_template_ls_json("[{\"tag\":\"v1\"}]"), None);
    }

    #[test]
    fn a_short_ref_drops_the_default_registry() {
        assert_eq!(one(None).short_ref(), "m50-probe-tpl:v1");
        let hosted = TemplateImage {
            repository: "ghcr.io/o/x".to_string(),
            tag: "v2".to_string(),
            ..one(None)
        };
        assert_eq!(hosted.short_ref(), "ghcr.io/o/x:v2");
    }

    #[test]
    fn template_args_set_the_pull_policy_and_the_tag() {
        let mut argv = base_argv();
        apply_template_args(&mut argv, Some("my-env:v1"), None);
        assert_eq!(
            argv,
            [
                "create",
                "--name",
                "n",
                "--no-progress",
                "--pull",
                "never",
                "--memory",
                "1g",
                "-t",
                "my-env:v1",
                "shell"
            ]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
        );

        let mut argv = base_argv();
        apply_template_args(&mut argv, None, Some("always"));
        assert_eq!(
            argv,
            [
                "create",
                "--name",
                "n",
                "--no-progress",
                "--pull",
                "always",
                "--memory",
                "1g",
                "shell"
            ]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
        );

        let mut argv = base_argv();
        apply_template_args(&mut argv, None, None);
        assert_eq!(argv, base_argv());

        let mut argv = base_argv();
        apply_template_args(&mut argv, Some("my-env:v1"), Some("missing"));
        assert_eq!(
            argv,
            [
                "create",
                "--name",
                "n",
                "--no-progress",
                "--pull",
                "missing",
                "--memory",
                "1g",
                "-t",
                "my-env:v1",
                "shell"
            ]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_cloud_argv_keeps_no_pull() {
        let mut argv = cloud_argv();
        apply_template_args(&mut argv, None, Some("never"));
        assert_eq!(argv, cloud_argv());
    }
}
