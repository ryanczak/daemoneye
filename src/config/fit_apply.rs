//! The pure plan for applying a fit draft (M49 phase 09a): everything
//! `apply_sandbox_fit` (phase 09b) will write, computed here as texts, plus
//! the plain-language lines the panel shows. Nothing is written: this
//! module reads no file and no `HOME`, and never panics. No secret value
//! appears anywhere — a kit holds none and the binding file holds none.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::edit::{Edit, plan_edit};
use super::fit_drafts::FitDraft;
use super::fit_grants::draft_grants;

/// One `credential@1` capability of a kit: the sbx service whose key is
/// injected, and the domains it may be sent to, in kit order with
/// duplicates dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialGrant {
    pub service: String,
    pub domains: Vec<String>,
}

/// The kit's credential grants, in capability order. One entry for each
/// capability whose `type` ends in `credential@1`. A kit that does not
/// parse, a credential capability with no `service` string or no domain,
/// or a service or domain outside their name rules is `Err` naming it.
pub fn kit_credentials(kit_yaml: &str) -> Result<Vec<CredentialGrant>, String> {
    let kit: serde_json::Value =
        serde_saphyr::from_str(kit_yaml).map_err(|e| format!("kit.yaml: {e}"))?;
    let capabilities = kit
        .get("capabilities")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut grants = Vec::new();
    for (index, capability) in capabilities.iter().enumerate() {
        let Some(capability_type) = capability.get("type").and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        let suffix = capability_type
            .rsplit_once('/')
            .map_or(capability_type, |(_, suffix)| suffix);
        if suffix != "credential@1" {
            continue;
        }
        let config = capability.get("config");
        let service = config
            .and_then(|c| c.get("service"))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                format!("kit.yaml: capability {index} (credential@1) has no service string")
            })?;
        if !service_name_is_valid(service) {
            return Err(format!(
                "kit.yaml: capability {index}: invalid service name '{service}'"
            ));
        }
        let inject = config
            .and_then(|c| c.get("apiKey"))
            .and_then(|k| k.get("inject"))
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| {
                format!("kit.yaml: capability {index} (credential@1) has no domain to inject")
            })?;
        let mut domains = Vec::new();
        for entry in inject {
            let domain = entry
                .get("domain")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| {
                    format!("kit.yaml: capability {index} (credential@1) has an inject entry with no domain")
                })?;
            if !domain_name_is_valid(domain) {
                return Err(format!(
                    "kit.yaml: capability {index}: invalid domain '{domain}'"
                ));
            }
            if !domains.iter().any(|d| d == domain) {
                domains.push(domain.to_string());
            }
        }
        if domains.is_empty() {
            return Err(format!(
                "kit.yaml: capability {index} (credential@1) has no domain to inject"
            ));
        }
        grants.push(CredentialGrant {
            service: service.to_string(),
            domains,
        });
    }
    Ok(grants)
}

/// A service name for the binding file: `[A-Za-z0-9_.-]+`.
fn service_name_is_valid(service: &str) -> bool {
    !service.is_empty()
        && service
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// A domain for the binding file: `[A-Za-z0-9.*-]+` holding a `.`.
fn domain_name_is_valid(domain: &str) -> bool {
    !domain.is_empty()
        && domain.contains('.')
        && domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '*' | '-'))
}

/// The sbx credentials file's shape: per service, the domains its key may
/// be sent to. Unknown fields are refused — a file DaemonEye does not
/// understand is left alone, never rewritten.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialsFile {
    bindings: BTreeMap<String, SbxServiceBinding>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SbxServiceBinding {
    #[serde(rename = "apiKey")]
    api_key: SbxApiKeyBinding,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SbxApiKeyBinding {
    domains: Vec<String>,
}

fn credentials_parse_error(e: serde_saphyr::Error, left_alone: bool) -> String {
    let suffix = if left_alone {
        ", so it was left alone"
    } else {
        ""
    };
    format!("~/.config/sbx/credentials.yaml holds what DaemonEye does not understand{suffix}: {e}")
}

fn parse_credentials(text: &str, left_alone: bool) -> Result<CredentialsFile, String> {
    serde_saphyr::from_str(text).map_err(|e| credentials_parse_error(e, left_alone))
}

/// Merge the draft's credential grants into the sbx binding file's text.
/// `existing` is the file's text, or `None` when there is no file; empty
/// or whitespace-only text counts as no bindings. Each grant's domains are
/// unioned into its service's list, keeping the existing domain order and
/// appending new ones in grant order. A file that does not parse into the
/// measured shape is refused, never rewritten. `Ok(None)` when nothing
/// changes, else the new rendered text.
pub fn merge_bindings(
    existing: Option<&str>,
    grants: &[CredentialGrant],
) -> Result<Option<String>, String> {
    let file: CredentialsFile = match existing {
        Some(text) if !text.trim().is_empty() => parse_credentials(text, true)?,
        _ => CredentialsFile {
            bindings: BTreeMap::new(),
        },
    };
    let mut bindings = file.bindings;
    let mut changed = false;
    for grant in grants {
        let entry = bindings
            .entry(grant.service.clone())
            .or_insert_with(|| SbxServiceBinding {
                api_key: SbxApiKeyBinding {
                    domains: Vec::new(),
                },
            });
        for domain in &grant.domains {
            if !entry.api_key.domains.iter().any(|d| d == domain) {
                entry.api_key.domains.push(domain.clone());
                changed = true;
            }
        }
    }
    if !changed {
        return Ok(None);
    }
    Ok(Some(render_bindings(&bindings)))
}

/// The binding file's service names, in key order. Empty or
/// whitespace-only text is no bindings; text that does not parse into the
/// measured shape is refused with the same message `merge_bindings` uses.
pub fn bound_services(text: &str) -> Result<Vec<String>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let file: CredentialsFile = parse_credentials(text, false)?;
    Ok(file.bindings.into_keys().collect())
}

/// Render the binding file the way sbx writes it: 4-space indents, every
/// service and domain in double quotes. With no bindings at all it writes
/// `bindings: {}`.
fn render_bindings(bindings: &BTreeMap<String, SbxServiceBinding>) -> String {
    if bindings.is_empty() {
        return "bindings: {}\n".to_string();
    }
    let mut out = String::from("bindings:\n");
    for (service, binding) in bindings {
        out.push_str(&format!("    {}:\n", yaml_quoted(service)));
        out.push_str("        apiKey:\n");
        out.push_str("            domains:\n");
        for domain in &binding.api_key.domains {
            out.push_str(&format!("                - {}\n", yaml_quoted(domain)));
        }
    }
    out
}

/// One scalar in YAML double quotes. JSON's string escapes are a subset of
/// YAML's double-quoted ones, so a `"`, a `\` or a control character in an
/// entry kept from the user's file survives the rewrite.
fn yaml_quoted(text: &str) -> String {
    serde_json::Value::String(text.to_string()).to_string()
}

/// Set the runbook's `profile:` frontmatter key. With frontmatter, the
/// first `profile:` line is replaced, or the key is appended as the
/// frontmatter's last line; the body is untouched, byte for byte. With no
/// frontmatter, a minimal one is prepended. Setting the same profile twice
/// gives the same text.
pub fn set_runbook_profile(runbook: &str, profile: &str) -> String {
    let Some(after_open) = runbook.strip_prefix("---\n") else {
        return format!("---\nprofile: {profile}\n---\n{runbook}");
    };
    let Some(rel) = after_open.find("\n---\n") else {
        return format!("---\nprofile: {profile}\n---\n{runbook}");
    };
    let frontmatter = &after_open[..rel];
    let body = &after_open[rel + "\n---\n".len()..];
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in frontmatter.split('\n') {
        if !replaced && line.starts_with("profile:") {
            lines.push(format!("profile: {profile}"));
            replaced = true;
        } else {
            lines.push(line.to_string());
        }
    }
    if !replaced {
        lines.push(format!("profile: {profile}"));
    }
    format!("---\n{}\n---\n{}", lines.join("\n"), body)
}

/// The config edits that write `sandbox.profile.<name>` from the draft's
/// `profile.toml`: an `Unset` of the profile table first when the config
/// already has one (found with `toml_edit`), then one `Set` per top-level
/// key of the profile, in the table's order, the value rendered as its TOML
/// text. A profile or a config that does not parse is `Err`.
pub fn profile_edits(
    config_text: &str,
    name: &str,
    profile_toml: &str,
) -> Result<Vec<Edit>, String> {
    let table: toml::Table =
        toml::from_str(profile_toml).map_err(|e| format!("profile.toml: {e}"))?;
    let document: toml_edit::DocumentMut = config_text
        .parse()
        .map_err(|e| format!("config.toml does not parse: {e}"))?;
    let mut edits = Vec::new();
    if has_profile_table(&document, name) {
        edits.push(Edit::Unset {
            key: format!("sandbox.profile.{name}"),
        });
    }
    for (key, value) in table {
        edits.push(Edit::Set {
            key: format!("sandbox.profile.{name}.{key}"),
            value: value.to_string(),
        });
    }
    Ok(edits)
}

/// Whether `config_text` already holds a `sandbox.profile.<name>` table.
fn has_profile_table(document: &toml_edit::DocumentMut, name: &str) -> bool {
    document
        .as_table()
        .get("sandbox")
        .and_then(|item| item.as_table())
        .and_then(|sandbox| sandbox.get("profile"))
        .and_then(|item| item.as_table())
        .is_some_and(|profiles| profiles.contains_key(name))
}

/// Everything `apply_sandbox_fit` needs to plan one fit apply. All texts;
/// the module reads nothing itself.
pub struct ApplyInputs<'a> {
    pub draft: &'a FitDraft,
    pub config_path: &'a Path,
    pub config_text: &'a str,
    pub kits_dir: &'a Path,
    pub existing_kit: Option<&'a str>,
    pub credentials_text: Option<&'a str>,
    pub runbook_text: Option<&'a str>,
}

/// The plan: every new text `apply_sandbox_fit` will write, plus the
/// panel's plain-language lines. Nothing is written by planning.
pub struct ApplyPlan {
    /// The draft name — the profile's name.
    pub profile: String,
    /// `kits_dir/<name>/kit.yaml`.
    pub kit_path: PathBuf,
    /// The kit text to write.
    pub kit_text: String,
    /// True when a kit is already there and differs.
    pub kit_replaces: bool,
    /// The new `config.toml` text.
    pub config_candidate: String,
    /// The masked diff of the original config text against the candidate:
    /// the per-edit diffs `plan_edit` produced, joined (its diff helper is
    /// private, so the whole-text diff is not reachable from here).
    pub config_diff: String,
    /// The new sbx binding text, or `None` when nothing changes.
    pub credentials: Option<String>,
    /// The kit's credential grants.
    pub bindings: Vec<CredentialGrant>,
    /// The new runbook text, for a runbook target only.
    pub runbook_text: Option<String>,
    /// The panel's plain-language lines, in panel order.
    pub lines: Vec<String>,
}

impl std::fmt::Debug for ApplyPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApplyPlan")
            .field("profile", &self.profile)
            .field("kit_path", &self.kit_path)
            .field("kit_text", &format_args!("<{} bytes>", self.kit_text.len()))
            .field("kit_replaces", &self.kit_replaces)
            .field(
                "config_candidate",
                &format_args!("<{} bytes>", self.config_candidate.len()),
            )
            .field(
                "config_diff",
                &format_args!("<{} bytes>", self.config_diff.len()),
            )
            .field(
                "credentials",
                &self
                    .credentials
                    .as_ref()
                    .map(|t| format!("<{} bytes>", t.len())),
            )
            .field("bindings", &self.bindings)
            .field(
                "runbook_text",
                &self
                    .runbook_text
                    .as_ref()
                    .map(|t| format!("<{} bytes>", t.len())),
            )
            .field("lines", &self.lines)
            .finish()
    }
}

/// Plan the apply of `inputs.draft`: the kit's credential grants, the
/// merged sbx binding text, the config edits planned in turn with
/// `plan_edit`, the runbook text for a runbook target, and the panel's
/// lines. Writes nothing; `Err` when any part is refused.
pub fn plan_apply(inputs: &ApplyInputs) -> Result<ApplyPlan, String> {
    let draft = inputs.draft;
    let name = &draft.name;
    let bindings = kit_credentials(&draft.kit_yaml)?;
    let credentials = merge_bindings(inputs.credentials_text, &bindings)?;
    let edits = profile_edits(inputs.config_text, name, &draft.profile_toml)?;
    let mut config_candidate = inputs.config_text.to_string();
    let mut diffs = Vec::new();
    let mut replaced_profile = false;
    for edit in &edits {
        if matches!(edit, Edit::Unset { .. }) {
            replaced_profile = true;
        }
        let plan = plan_edit(inputs.config_path, &config_candidate, edit)
            .map_err(|e| format!("config.toml: {e}"))?;
        diffs.push(plan.diff);
        config_candidate = plan.candidate;
    }
    let config_diff = diffs
        .into_iter()
        .filter(|d| !d.is_empty())
        .collect::<Vec<String>>()
        .join("\n");
    let kit_path = inputs.kits_dir.join(name).join("kit.yaml");
    let kit_replaces = inputs
        .existing_kit
        .is_some_and(|existing| existing != draft.kit_yaml);
    let runbook_text = match &draft.target {
        super::fit_drafts::FitTarget::Runbook(runbook_name) => {
            let Some(text) = inputs.runbook_text else {
                return Err(format!("runbook {runbook_name} not found"));
            };
            Some(set_runbook_profile(text, name))
        }
        super::fit_drafts::FitTarget::Job(_) => None,
    };
    let mut lines = Vec::new();
    let mut profile_line = format!("profile {name}: written to config.toml");
    if replaced_profile {
        profile_line.push_str(" (replacing the one there)");
    }
    lines.push(profile_line);
    let mut kit_line = format!("kit {name}: written to {}", kit_path.display());
    if kit_replaces {
        kit_line.push_str(" (replacing the one there)");
    }
    lines.push(kit_line);
    match &draft.target {
        super::fit_drafts::FitTarget::Job(id) => {
            lines.push(format!("job {id}: runs in sandbox profile {name}"));
        }
        super::fit_drafts::FitTarget::Runbook(runbook_name) => {
            lines.push(format!("runbook {runbook_name}: profile: {name}"));
        }
    }
    for grant in draft_grants(draft) {
        lines.push(format!("grant: {grant}"));
    }
    for binding in &bindings {
        let mut line = format!(
            "sbx credential binding: {} may be sent to {}",
            binding.service,
            binding.domains.join(", ")
        );
        line.push_str(" (in ~/.config/sbx/credentials.yaml)");
        lines.push(line);
    }
    if credentials.is_some() {
        for binding in &bindings {
            lines.push(format!(
                "note: store each secret's value with `sbx secret set {}`; \
                 DaemonEye never sees it",
                binding.service
            ));
        }
    }
    Ok(ApplyPlan {
        profile: name.clone(),
        kit_path,
        kit_text: draft.kit_yaml.clone(),
        kit_replaces,
        config_candidate,
        config_diff,
        credentials,
        bindings,
        runbook_text,
        lines,
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::fit_drafts::{FitTarget, write_draft};
    use super::*;

    /// The binding file text sbx writes (measured at the phase 01 review,
    /// `tests/fixtures/sbx/v0.56.0/README.md`): 4-space indents, quoted
    /// scalars, and it holds no secret value.
    const SBX_FILE: &str = concat!(
        "bindings:\n",
        "    m49probe:\n",
        "        apiKey:\n",
        "            domains:\n",
        "                - httpbin.org\n",
    );

    #[test]
    fn kit_credentials_reads_each_credential_capability() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let kit_yaml = "kind: mixin\ncapabilities:\n  \
                        - type: com.docker.sandbox/credential@1\n    config:\n      \
                        service: gh\n      apiKey:\n        inject:\n          \
                        - domain: api.github.com\n          \
                        - domain: api.github.com\n          \
                        - domain: uploads.github.com\n  \
                        - type: com.docker.sandbox/network-policy@2\n    config:\n      \
                        runtime:\n        allow: [api.github.com]\n  \
                        - type: com.docker.sandbox/credential@1\n    config:\n      \
                        service: hf\n      apiKey:\n        inject:\n          \
                        - domain: api.github.com\n";
        let draft = write_draft(
            tmp.path(),
            &FitTarget::Job("a1".into()),
            kit_yaml,
            "kit = \"shell\"\n",
        )
        .expect("draft written");
        let grants = kit_credentials(&draft.kit_yaml).expect("kit parses");
        assert_eq!(
            grants,
            vec![
                CredentialGrant {
                    service: "gh".into(),
                    domains: vec!["api.github.com".into(), "uploads.github.com".into()],
                },
                CredentialGrant {
                    service: "hf".into(),
                    domains: vec!["api.github.com".into()],
                },
            ]
        );
    }

    #[test]
    fn kit_credentials_refuses_a_bad_service_or_domain() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let bad_service = write_draft(
            tmp.path(),
            &FitTarget::Job("a1".into()),
            "capabilities:\n  \
             - type: com.docker.sandbox/credential@1\n    config:\n      \
             service: \"a b\"\n      apiKey:\n        inject:\n          \
             - domain: api.github.com\n",
            "kit = \"shell\"\n",
        )
        .expect("draft written");
        let error = kit_credentials(&bad_service.kit_yaml).expect_err("bad service refused");
        assert!(error.contains("invalid service name 'a b'"), "{error}");

        let bad_domain = write_draft(
            tmp.path(),
            &FitTarget::Job("a1".into()),
            "capabilities:\n  \
             - type: com.docker.sandbox/credential@1\n    config:\n      \
             service: gh\n      apiKey:\n        inject:\n          \
             - domain: \"x;y\"\n",
            "kit = \"shell\"\n",
        )
        .expect("draft written");
        let error = kit_credentials(&bad_domain.kit_yaml).expect_err("bad domain refused");
        assert!(error.contains("invalid domain 'x;y'"), "{error}");

        let no_inject = write_draft(
            tmp.path(),
            &FitTarget::Job("a1".into()),
            "capabilities:\n  \
             - type: com.docker.sandbox/credential@1\n    config:\n      service: gh\n",
            "kit = \"shell\"\n",
        )
        .expect("draft written");
        let error = kit_credentials(&no_inject.kit_yaml).expect_err("no inject refused");
        assert!(error.contains("capability 0"), "{error}");
    }

    #[test]
    fn merge_bindings_adds_to_the_file_sbx_wrote() {
        let grants = [CredentialGrant {
            service: "github".into(),
            domains: vec!["api.github.com".into()],
        }];
        let merged = merge_bindings(Some(SBX_FILE), &grants)
            .expect("the file sbx wrote parses")
            .expect("a change");
        assert!(merged.contains("m49probe"), "{merged}");
        assert!(merged.contains("github"), "{merged}");
        let parsed: CredentialsFile = serde_saphyr::from_str(&merged).expect("parses back");
        assert_eq!(
            parsed.bindings["github"].api_key.domains,
            vec!["api.github.com".to_string()]
        );
        let again = merge_bindings(Some(&merged), &grants).expect("parses");
        assert_eq!(again, None);
    }

    #[test]
    fn merge_bindings_refuses_a_file_it_does_not_understand() {
        let grants = [CredentialGrant {
            service: "github".into(),
            domains: vec!["api.github.com".into()],
        }];
        let extra_key = "version: 2\nbindings:\n    m49probe:\n        apiKey:\n            \
                         domains:\n                - httpbin.org\n";
        let error = merge_bindings(Some(extra_key), &grants).expect_err("extra key refused");
        assert!(error.contains("left alone"), "{error}");

        let array = "bindings: [1, 2]\n";
        let error = merge_bindings(Some(array), &grants).expect_err("array refused");
        assert!(error.contains("left alone"), "{error}");
    }

    #[test]
    fn merge_bindings_quotes_a_wildcard_domain() {
        let grants = [CredentialGrant {
            service: "example".into(),
            domains: vec!["*.example.com".into()],
        }];
        let merged = merge_bindings(None, &grants)
            .expect("parses")
            .expect("changed");
        assert!(merged.contains("- \"*.example.com\""), "{merged}");
        let parsed: CredentialsFile = serde_saphyr::from_str(&merged).expect("parses back");
        assert_eq!(
            parsed.bindings["example"].api_key.domains,
            vec!["*.example.com".to_string()]
        );
    }

    #[test]
    fn merge_bindings_keeps_an_existing_entry_that_needs_escaping() {
        let existing = "bindings:\n    'sv\"c\\x':\n        apiKey:\n            domains:\n                - 'a\"b\\c.example.com'\n";
        let grants = [CredentialGrant {
            service: "github".into(),
            domains: vec!["api.github.com".into()],
        }];
        let merged = merge_bindings(Some(existing), &grants)
            .expect("parses")
            .expect("changed");
        let parsed: CredentialsFile = serde_saphyr::from_str(&merged).expect("parses back");
        assert_eq!(
            parsed.bindings["sv\"c\\x"].api_key.domains,
            vec!["a\"b\\c.example.com".to_string()],
            "{merged}"
        );
        assert_eq!(
            parsed.bindings["github"].api_key.domains,
            vec!["api.github.com".to_string()]
        );
    }

    #[test]
    fn set_runbook_profile_replaces_appends_or_prepends() {
        let replaced = set_runbook_profile("---\ntitle: x\nprofile: old\n---\nbody\n", "p1");
        assert_eq!(replaced, "---\ntitle: x\nprofile: p1\n---\nbody\n");
        let twice = set_runbook_profile(&replaced, "p1");
        assert_eq!(twice, replaced);

        let appended = set_runbook_profile("---\ntitle: x\n---\nbody\n", "p1");
        assert_eq!(appended, "---\ntitle: x\nprofile: p1\n---\nbody\n");
        let appended_twice = set_runbook_profile(&appended, "p1");
        assert_eq!(appended_twice, appended);

        let prepended = set_runbook_profile("body\n", "p1");
        assert_eq!(prepended, "---\nprofile: p1\n---\nbody\n");
        let prepended_twice = set_runbook_profile(&prepended, "p1");
        assert_eq!(prepended_twice, prepended);
    }

    #[test]
    fn profile_edits_unset_a_profile_already_there() {
        let config_text = "[sandbox]\n\n[sandbox.profile.fit-job-a1]\nkit = \"old\"\n";
        let edits = profile_edits(
            config_text,
            "fit-job-a1",
            "kit = \"shell\"\nmixins = [\"fit-job-a1\"]\n",
        )
        .expect("edits planned");
        assert_eq!(
            edits.first(),
            Some(&Edit::Unset {
                key: "sandbox.profile.fit-job-a1".into()
            })
        );
        let path = Path::new("/tmp/does-not-exist.toml");
        let mut candidate = config_text.to_string();
        for edit in &edits {
            let plan = plan_edit(path, &candidate, edit).expect("edit planned");
            candidate = plan.candidate;
        }
        let parsed: toml::Table = toml::from_str(&candidate).expect("candidate parses");
        let profile = &parsed["sandbox"]["profile"]["fit-job-a1"];
        let mixins = profile["mixins"].as_array().expect("mixins array");
        assert_eq!(
            mixins
                .iter()
                .filter_map(toml::Value::as_str)
                .collect::<Vec<_>>(),
            vec!["fit-job-a1"]
        );
        assert_eq!(
            profile.get("kit"),
            Some(&toml::Value::from("shell")),
            "{profile}"
        );
    }

    #[test]
    fn plan_apply_for_a_job_names_every_write_and_grant() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let kit_yaml = "kind: mixin\ncapabilities:\n  \
                        - type: com.docker.sandbox/credential@1\n    config:\n      \
                        service: github\n      apiKey:\n        inject:\n          \
                        - domain: api.github.com\n  \
                        - type: com.docker.sandbox/network-policy@2\n    config:\n      \
                        runtime:\n        allow: [api.github.com]\n";
        let profile_toml = "kit = \"shell\"\nmixins = [\"fit-job-a1\"]\n";
        let draft = write_draft(
            tmp.path(),
            &FitTarget::Job("a1".into()),
            kit_yaml,
            profile_toml,
        )
        .expect("draft written");
        let inputs = ApplyInputs {
            draft: &draft,
            config_path: &tmp.path().join("config.toml"),
            config_text: "",
            kits_dir: &tmp.path().join("kits"),
            existing_kit: None,
            credentials_text: None,
            runbook_text: None,
        };
        let plan = plan_apply(&inputs).expect("planned");
        assert!(
            plan.kit_path.ends_with("kits/fit-job-a1/kit.yaml"),
            "{:?}",
            plan.kit_path
        );
        assert!(plan.config_candidate.contains("sandbox.profile.fit-job-a1"));
        assert!(plan.credentials.is_some());
        let expected = [
            "profile fit-job-a1: written to config.toml",
            &format!("kit fit-job-a1: written to {}", plan.kit_path.display()),
            "job a1: runs in sandbox profile fit-job-a1",
        ];
        let positions: Vec<usize> = expected
            .iter()
            .map(|line| {
                plan.lines
                    .iter()
                    .position(|l| l == line)
                    .unwrap_or_else(|| panic!("missing line {line} in {:?}", plan.lines))
            })
            .collect();
        assert!(positions.windows(2).all(|w| w[0] < w[1]));
        assert!(plan.lines.iter().any(|l| l.starts_with("grant: ")));
        assert!(plan.lines.iter().any(|l| l
            == "sbx credential binding: github may be sent to api.github.com \
                           (in ~/.config/sbx/credentials.yaml)"));
        let debug = format!("{plan:?}");
        assert!(!debug.contains(&plan.config_candidate));
    }

    #[test]
    fn plan_apply_for_a_runbook_sets_its_profile() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let kit_yaml = "kind: mixin\ncapabilities: []\n";
        let profile_toml = "kit = \"shell\"\nmixins = [\"fit-rb-disk-check\"]\n";
        let draft = write_draft(
            tmp.path(),
            &FitTarget::Runbook("disk-check".into()),
            kit_yaml,
            profile_toml,
        )
        .expect("draft written");
        let inputs = ApplyInputs {
            draft: &draft,
            config_path: &tmp.path().join("config.toml"),
            config_text: "",
            kits_dir: &tmp.path().join("kits"),
            existing_kit: None,
            credentials_text: None,
            runbook_text: Some("---\ntitle: disk check\n---\nbody\n"),
        };
        let plan = plan_apply(&inputs).expect("planned");
        assert_eq!(
            plan.runbook_text.as_deref(),
            Some("---\ntitle: disk check\nprofile: fit-rb-disk-check\n---\nbody\n")
        );
        assert_eq!(plan.credentials, None);
        assert!(
            !plan
                .lines
                .iter()
                .any(|l| l.contains("sbx credential binding"))
        );
    }

    #[test]
    fn plan_apply_refuses_a_runbook_it_cannot_read() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let draft = write_draft(
            tmp.path(),
            &FitTarget::Runbook("disk-check".into()),
            "kind: mixin\ncapabilities: []\n",
            "kit = \"shell\"\n",
        )
        .expect("draft written");
        let inputs = ApplyInputs {
            draft: &draft,
            config_path: &tmp.path().join("config.toml"),
            config_text: "",
            kits_dir: &tmp.path().join("kits"),
            existing_kit: None,
            credentials_text: None,
            runbook_text: None,
        };
        let error = plan_apply(&inputs).expect_err("runbook missing");
        assert!(error.contains("not found"), "{error}");
    }

    #[test]
    fn bound_services_reads_the_binding_file() {
        assert_eq!(
            bound_services(
                "bindings:\n    github:\n        apiKey:\n            domains:\n                - \"api.github.com\"\n"
            )
            .expect("the measured shape parses"),
            vec!["github".to_string()]
        );
        assert_eq!(
            bound_services("  \n").expect("empty is no bindings"),
            Vec::<String>::new()
        );
        let error = bound_services("other: 1\n").expect_err("unknown text is refused");
        assert!(error.contains("does not understand"), "{error}");
    }

    #[test]
    fn bound_services_error_does_not_say_left_alone() {
        let error = bound_services("other: 1\n").expect_err("unknown text is refused");
        assert!(!error.contains("left alone"), "{error}");
    }
}
