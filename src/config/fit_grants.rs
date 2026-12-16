//! The draft's grants in plain words (M49 phase 07b1): what a
//! [`FitDraft`] would let its target reach, read or write, one line per
//! grant, for the trial prompt (07b2 sends it) and phase 09's binding
//! panel. Pure: no file system, no `HOME` read, and never a secret value
//! — a kit holds none.

use super::fit_drafts::FitDraft;
use super::sandbox::{SandboxNetwork, SandboxProfile};

/// The draft's grants, one plain-language line each: the profile's
/// workload, mixins, network, mounts and cloud, then each kit capability's
/// grants in capability order. Pure, reads only the draft's `name`,
/// `profile_toml` and `kit_yaml`, and never panics: an unreadable profile
/// or kit becomes one line naming it.
pub fn draft_grants(draft: &FitDraft) -> Vec<String> {
    let mut grants = Vec::new();
    profile_grants(draft, &mut grants);
    kit_grants(draft, &mut grants);
    grants
}

/// The profile's grants: `workload`, `mixin`, the network, `mount` and
/// `cloud`, in that order. One `profile: unreadable` line when the profile
/// text does not parse, and nothing else from the profile.
fn profile_grants(draft: &FitDraft, grants: &mut Vec<String>) {
    let Ok(profile) = toml::from_str::<SandboxProfile>(&draft.profile_toml) else {
        grants.push("profile: unreadable".to_string());
        return;
    };
    grants.push(format!("workload: {}", profile.kit));
    for mixin in &profile.mixins {
        if mixin != &draft.name {
            grants.push(format!("mixin: {mixin}"));
        }
    }
    match &profile.network {
        SandboxNetwork::None => grants.push("network: none (no host is reachable)".to_string()),
        SandboxNetwork::Proxy(rules) => {
            grants.push("network: through the sbx proxy".to_string());
            for host in &rules.deny {
                grants.push(format!("host denied: {host}"));
            }
        }
    }
    mount_lines(&profile.mounts, grants);
    if profile.cloud.is_some() {
        grants.push("cloud: a cloud profile (a trial runs it locally)".to_string());
    }
}

/// The network's plain-language lines, shared with the sandbox-shell
/// prompt's panel: one `network:` line naming the mode, then one
/// `host denied:` line per proxy-denied host.
pub(super) fn network_lines(network: &SandboxNetwork, out: &mut Vec<String>) {
    match network {
        SandboxNetwork::None => out.push("network: none (no host is reachable)".to_string()),
        SandboxNetwork::Proxy(rules) => {
            out.push("network: through the sbx proxy".to_string());
            for host in &rules.deny {
                out.push(format!("host denied: {host}"));
            }
        }
    }
}

/// One `mount: <host> at <path>, read-only|read-write` line per mount,
/// shared with the sandbox-shell prompt's panel.
pub(super) fn mount_lines(
    mounts: &[crate::config::sandbox_mount::SandboxMount],
    out: &mut Vec<String>,
) {
    for mount in mounts {
        let writable = if mount.writable {
            "read-write"
        } else {
            "read-only"
        };
        out.push(format!(
            "mount: {} at {}, {writable}",
            mount.host, mount.path
        ));
    }
}

/// The kit's grants, in capability order by its type suffix. One
/// `kit: unreadable` line when the kit text does not parse as YAML. A
/// capability with no `type` string is skipped.
fn kit_grants(draft: &FitDraft, grants: &mut Vec<String>) {
    let Ok(kit) = serde_saphyr::from_str::<serde_json::Value>(&draft.kit_yaml) else {
        grants.push("kit: unreadable".to_string());
        return;
    };
    let Some(capabilities) = kit
        .get("capabilities")
        .and_then(serde_json::Value::as_array)
    else {
        return;
    };
    for capability in capabilities {
        let Some(capability_type) = capability.get("type").and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        let suffix = capability_type
            .rsplit_once('/')
            .map_or(capability_type, |(_, suffix)| suffix);
        let config = capability.get("config");
        match suffix {
            "network-policy@1" | "network-policy@2" => {
                network_policy_grants(config, grants);
            }
            "credential@1" => {
                let service = config
                    .and_then(|c| c.get("service"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("?");
                // Not `secret: …`: the masker reads `secret:` as a secret
                // assignment and would hide the service name (M49 10e F4).
                let mut line = format!("secret {service}");
                let domains: Vec<String> = config
                    .and_then(|c| c.get("apiKey"))
                    .and_then(|k| k.get("inject"))
                    .and_then(serde_json::Value::as_array)
                    .map(|inject| {
                        inject
                            .iter()
                            .filter_map(|i| i.get("domain").and_then(serde_json::Value::as_str))
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                if !domains.is_empty() {
                    line.push_str(&format!(", sent to {}", domains.join(", ")));
                }
                grants.push(line);
            }
            "volume@1" => {
                let path = config
                    .and_then(|c| c.get("path"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("?");
                let tmpfs = config
                    .and_then(|c| c.get("tmpfs"))
                    .and_then(serde_json::Value::as_bool)
                    == Some(true);
                grants.push(format!(
                    "scratch: {path}{}",
                    if tmpfs { " (tmpfs)" } else { "" }
                ));
            }
            other => grants.push(format!("capability: {other}")),
        }
    }
}

/// One network-policy capability's grants: `runtime` first, then
/// `install`; each phase's `allow` entries, then its `deny` entries.
fn network_policy_grants(config: Option<&serde_json::Value>, grants: &mut Vec<String>) {
    for (phase, build) in [("runtime", false), ("install", true)] {
        let Some(phase) = config.and_then(|c| c.get(phase)) else {
            continue;
        };
        for (list, denied) in [("allow", false), ("deny", true)] {
            let Some(entries) = phase.get(list).and_then(serde_json::Value::as_array) else {
                continue;
            };
            for entry in entries {
                let (verb, prefix) = match (build, denied) {
                    (false, false) => ("host", ""),
                    (true, false) => ("host", "build "),
                    (false, true) => ("host denied", ""),
                    (true, true) => ("host denied", "build "),
                };
                let detail = entry_detail(entry);
                grants.push(format!("{prefix}{verb}: {detail}"));
            }
        }
    }
}

/// One network-policy entry: a host string, or a bounded object's `hosts`
/// joined with `, `, then ` (methods: …)` and ` (methods: …; paths: …)`
/// when those lists are non-empty.
fn entry_detail(entry: &serde_json::Value) -> String {
    if let Some(host) = entry.as_str() {
        return host.to_string();
    }
    let hosts: Vec<String> = entry
        .get("hosts")
        .and_then(serde_json::Value::as_array)
        .map(|h| {
            h.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let methods: Vec<String> = entry
        .get("methods")
        .and_then(serde_json::Value::as_array)
        .map(|m| {
            m.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let paths: Vec<String> = entry
        .get("paths")
        .and_then(serde_json::Value::as_array)
        .map(|p| {
            p.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut detail = hosts.join(", ");
    if !methods.is_empty() {
        detail.push_str(&format!(" (methods: {}", methods.join(", ")));
        if !paths.is_empty() {
            detail.push_str(&format!("; paths: {}", paths.join(", ")));
        }
        detail.push(')');
    }
    detail
}

#[cfg(test)]
mod tests {
    use super::super::fit_drafts::{FitTarget, write_draft};
    use super::*;

    #[test]
    fn a_secret_grant_line_survives_masking() {
        crate::ai::filter::init_masking(&[]);
        let line = "grant: secret livefit, sent to httpbin.org";
        assert_eq!(
            crate::ai::filter::mask_sensitive(line),
            line,
            "the panel names the service, not <REDACTED>"
        );
    }

    /// Write a draft for `job:a1` (draft name `fit-job-a1`) in `tmp` and
    /// return it — the same store `write_draft` gives production.
    fn draft_in(tmp: &tempfile::TempDir, kit_yaml: &str, profile_toml: &str) -> FitDraft {
        let target = FitTarget::Job("a1".into());
        write_draft(tmp.path(), &target, kit_yaml, profile_toml).expect("draft written")
    }

    #[test]
    fn draft_grants_names_every_grant_in_order() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let kit_yaml = r#"schemaVersion: "3"
kind: mixin
capabilities:
  - type: com.docker.sandbox/network-policy@2
    config:
      runtime:
        allow:
          - api.example.com:443
          - hosts: [api.github.com]
            methods: [GET]
            paths: ["/repos/**"]
        deny:
          - evil.example.com
      install:
        allow: [deb.debian.org]
  - type: com.docker.sandbox/credential@1
    config:
      service: gh
      phase: runtime
      apiKey:
        name: gh
        proxyManaged: true
        inject:
          - domain: api.github.com
            header: Authorization
            format: Bearer
          - domain: uploads.github.com
            header: Authorization
            format: Bearer
  - type: com.docker.sandbox/volume@1
    config:
      path: /scratch
      tmpfs: true
  - type: com.docker.sandbox/lifecycle@1
"#;
        let profile_toml = "kit = \"shell\"\n\
                            mixins = [\"fit-job-a1\", \"other\"]\n\
                            network = { proxy = { deny = [\"bad.example.com\"] } }\n\n\
                            [[mounts]]\n\
                            host = \"/srv/data\"\n\
                            path = \"/data\"\n\n\
                            [[mounts]]\n\
                            host = \"/srv/out\"\n\
                            path = \"/out\"\n\
                            writable = true\n";
        let grants = draft_in(&tmp, kit_yaml, profile_toml);
        let lines = draft_grants(&grants);
        assert_eq!(
            lines,
            vec![
                "workload: shell",
                "mixin: other",
                "network: through the sbx proxy",
                "host denied: bad.example.com",
                "mount: /srv/data at /data, read-only",
                "mount: /srv/out at /out, read-write",
                "host: api.example.com:443",
                "host: api.github.com (methods: GET; paths: /repos/**)",
                "host denied: evil.example.com",
                "build host: deb.debian.org",
                "secret gh, sent to api.github.com, uploads.github.com",
                "scratch: /scratch (tmpfs)",
                "capability: lifecycle@1",
            ]
        );
    }

    #[test]
    fn draft_grants_says_when_the_network_is_none_or_a_text_is_unreadable() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let plain = draft_in(
            &tmp,
            "kind: mixin\ncapabilities: []\n",
            "kit = \"shell\"\nmixins = [\"fit-job-a1\"]\n",
        );
        assert_eq!(
            draft_grants(&plain),
            vec![
                "workload: shell".to_string(),
                "network: none (no host is reachable)".to_string()
            ]
        );

        let bad_profile = draft_in(&tmp, "kind: mixin\n", "kit = [");
        let lines = draft_grants(&bad_profile);
        assert_eq!(
            lines.first().map(String::as_str),
            Some("profile: unreadable")
        );

        let bad_kit = draft_in(&tmp, "capabilities: [", "kit = \"shell\"\n");
        let lines = draft_grants(&bad_kit);
        assert_eq!(lines.last().map(String::as_str), Some("kit: unreadable"));
    }

    #[test]
    fn draft_grants_reads_a_bounded_entry_without_paths_and_a_cloud_profile() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let kit_yaml = "kind: mixin\ncapabilities:\n  \
                        - type: com.docker.sandbox/network-policy@2\n    config:\n      \
                        runtime:\n        allow:\n          \
                        - hosts: [a.example.com, b.example.com]\n            \
                        methods: [GET, HEAD]\n";
        let profile_toml = "kit = \"shell\"\ncloud = { ttl = \"1h\" }\n";
        let lines = draft_grants(&draft_in(&tmp, kit_yaml, profile_toml));
        assert!(
            lines
                .iter()
                .any(|l| l == "host: a.example.com, b.example.com (methods: GET, HEAD)"),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l == "cloud: a cloud profile (a trial runs it locally)"),
            "{lines:?}"
        );
    }
}
