//! The `[sandbox.profile.<name>]` lifecycle keys — `template`, `pull`,
//! `keep` and `clone`, and the cloud table's `platform` and `volumes` —
//! checked lexically before any `sbx` call, the way `sandbox_env` checks the
//! environment keys. Each problem is one message plus its
//! severity; the caller decides what to do with it. Pure.

use crate::config::diagnostic::Severity;

/// `^[a-z0-9][a-z0-9._/-]*(:[A-Za-z0-9_][A-Za-z0-9_.-]{0,127})?$`.
pub fn template_tag_is_valid(tag: &str) -> bool {
    let mut name = tag;
    if let Some(index) = tag.find(':') {
        let (head, tail) = tag.split_at(index);
        if tail.len() < 2 || tail.len() > 129 {
            return false;
        }
        let version = &tail[1..];
        let mut chars = version.chars();
        if !matches!(chars.next(), Some(c) if c.is_ascii_alphanumeric() || c == '_') {
            return false;
        }
        if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
            return false;
        }
        name = head;
    }
    let mut chars = name.chars();
    if !matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return false;
    }
    chars
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '/' | '-'))
}

const PULL_POLICIES: &[&str] = &["always", "missing", "never"];

/// One profile's lifecycle problems, as `(key, message, severity)` triples
/// in template, pull, keep, clone, cloud.platform, cloud.volumes order. A
/// cloud profile reports only the cloud message for each local key it sets;
/// a local `clone` reports the missing `keep` before a bad path; the cloud
/// table's `platform` and `volumes` are checked only on a cloud profile.
/// Pure.
pub fn profile_template_problems(
    name: &str,
    profile: &crate::config::SandboxProfile,
) -> Vec<(String, String, Severity)> {
    let mut out = Vec::new();
    let cloud = profile.cloud.is_some();
    if let Some(tag) = &profile.template {
        if cloud {
            out.push((
                "template".to_string(),
                format!(
                    "[sandbox] profile.{name} template: a cloud sandbox is not built from a \
                     local template"
                ),
                Severity::Error,
            ));
        } else if !template_tag_is_valid(tag) {
            out.push((
                "template".to_string(),
                format!(
                    "[sandbox] profile.{name} template \"{tag}\": an image tag, such as my-env:v1"
                ),
                Severity::Error,
            ));
        }
    }
    if let Some(pull) = &profile.pull {
        if cloud {
            out.push((
                "pull".to_string(),
                format!("[sandbox] profile.{name} pull: a cloud sandbox takes no pull policy"),
                Severity::Error,
            ));
        } else if !PULL_POLICIES.contains(&pull.as_str()) {
            out.push((
                "pull".to_string(),
                format!("[sandbox] profile.{name} pull \"{pull}\": one of always, missing, never"),
                Severity::Error,
            ));
        } else if pull == "always" {
            out.push((
                "pull".to_string(),
                format!(
                    "[sandbox] profile.{name} pull \"always\": sbx reaches the registry on every \
                     create, which fails while the OS keychain is locked"
                ),
                Severity::Warning,
            ));
        }
    }
    if profile.keep {
        if cloud {
            out.push((
                "keep".to_string(),
                format!(
                    "[sandbox] profile.{name} keep: a cloud sandbox is not kept (its ttl ends it)"
                ),
                Severity::Error,
            ));
        } else if !profile_name_is_kept_sandbox_name(name) {
            out.push((
                "keep".to_string(),
                format!(
                    "[sandbox] profile.{name} keep: a kept sandbox is named \
                     de-shell-keep-{name}, so the profile name must be lowercase letters, digits \
                     and -, at most 49 characters"
                ),
                Severity::Error,
            ));
        }
    }
    if let Some(clone) = &profile.clone {
        if cloud {
            out.push((
                "clone".to_string(),
                format!("[sandbox] profile.{name} clone: a cloud sandbox has no host repository"),
                Severity::Error,
            ));
        } else {
            if !profile.keep {
                out.push((
                    "keep".to_string(),
                    format!(
                        "[sandbox] profile.{name} clone: needs keep = true — the agent's commits \
                         live only in the sandbox until fetched, and a sandbox that is not kept is \
                         removed when its shell ends"
                    ),
                    Severity::Error,
                ));
            }
            if !clone_is_a_host_path(clone) {
                out.push((
                    "clone".to_string(),
                    format!(
                        "[sandbox] profile.{name} clone \"{clone}\": an absolute path or ~/…, to \
                         a Git repository"
                    ),
                    Severity::Error,
                ));
            }
        }
    }
    if let Some(cloud) = &profile.cloud {
        if let Some(platform) = &cloud.platform
            && platform != "linux/amd64"
            && platform != "linux/arm64"
        {
            out.push((
                "cloud.platform".to_string(),
                format!(
                    "[sandbox] profile.{name} cloud.platform \"{platform}\": linux/amd64 or \
                         linux/arm64"
                ),
                Severity::Error,
            ));
        }
        for volume in &cloud.volumes {
            if !cloud_volume_is_valid(volume) {
                out.push((
                    "cloud.volumes".to_string(),
                    format!(
                        "[sandbox] profile.{name} cloud.volumes \"{volume}\": NAME:/path — a \
                         volume name (lowercase letters, digits, - and _) and an absolute path \
                         other than /"
                    ),
                    Severity::Error,
                ));
            }
        }
    }
    out
}

/// `<name>:<path>`, split at the first `:`; the name matches
/// `^[a-z0-9][a-z0-9_-]*$` and the path starts with `/`, is not `/`, and
/// holds no further `:`. Pure.
fn cloud_volume_is_valid(volume: &str) -> bool {
    let Some((name, path)) = volume.split_once(':') else {
        return false;
    };
    let mut chars = name.chars();
    if !matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return false;
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_')) {
        return false;
    }
    path.starts_with('/') && path != "/" && !path.contains(':')
}

/// An absolute path or `~/…`.
fn clone_is_a_host_path(clone: &str) -> bool {
    clone.get(..1) == Some("/") || clone.get(..2) == Some("~/")
}

/// `^[a-z0-9][a-z0-9-]{0,48}$` — the names that map to themselves under
/// `sandbox_name`'s lower-casing and `-` mapping, so that `a_b` and `a-b`
/// cannot share one kept sandbox, and a kept name stays within sbx's 63.
fn profile_name_is_kept_sandbox_name(name: &str) -> bool {
    let mut chars = name.chars();
    if !matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return false;
    }
    name.len() <= 49 && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SandboxProfile;

    fn problems(triples: Vec<(&str, String, Severity)>) -> Vec<(String, String, Severity)> {
        triples
            .into_iter()
            .map(|(k, m, s)| (k.to_string(), m, s))
            .collect()
    }

    fn profile_with(template: Option<&str>, pull: Option<&str>, cloud: bool) -> SandboxProfile {
        SandboxProfile {
            template: template.map(str::to_string),
            pull: pull.map(str::to_string),
            cloud: cloud.then(Default::default),
            ..Default::default()
        }
    }

    fn kept_profile(cloud: bool) -> SandboxProfile {
        SandboxProfile {
            keep: true,
            cloud: cloud.then(Default::default),
            ..Default::default()
        }
    }

    #[test]
    fn keep_needs_a_local_profile_with_a_sandbox_name() {
        assert_eq!(
            profile_template_problems("p", &kept_profile(true)),
            problems(vec![(
                "keep",
                "[sandbox] profile.p keep: a cloud sandbox is not kept (its ttl ends it)"
                    .to_string(),
                Severity::Error,
            )]),
            "a cloud profile reports only the cloud message"
        );
        for name in ["My_Prof", &"a".repeat(50)] {
            assert_eq!(
                profile_template_problems(name, &kept_profile(false)),
                problems(vec![(
                    "keep",
                    format!(
                        "[sandbox] profile.{name} keep: a kept sandbox is named \
                         de-shell-keep-{name}, so the profile name must be lowercase letters, \
                         digits and -, at most 49 characters"
                    ),
                    Severity::Error,
                )]),
                "name {name} cannot be a kept sandbox's name"
            );
        }
        assert_eq!(
            profile_template_problems(&"a".repeat(49), &kept_profile(false)),
            vec![],
            "a 49-character name round-trips"
        );
        assert_eq!(
            profile_template_problems("web", &kept_profile(false)),
            vec![],
            "web is a fine kept name"
        );
    }

    /// A cloud profile reports only the cloud message, even with a bad
    /// clone path (bug-12a-1).
    #[test]
    fn a_cloud_clone_reports_only_the_cloud_message() {
        let cloud_bad_clone = SandboxProfile {
            cloud: Some(Default::default()),
            clone: Some("src/x".to_string()),
            ..Default::default()
        };
        assert_eq!(
            profile_template_problems("p", &cloud_bad_clone),
            problems(vec![(
                "clone",
                "[sandbox] profile.p clone: a cloud sandbox has no host repository".to_string(),
                Severity::Error,
            )])
        );
    }

    #[test]
    fn clone_needs_keep_and_a_local_profile() {
        let cloud_clone = SandboxProfile {
            cloud: Some(Default::default()),
            clone: Some("/r".to_string()),
            ..Default::default()
        };
        assert_eq!(
            profile_template_problems("p", &cloud_clone),
            problems(vec![(
                "clone",
                "[sandbox] profile.p clone: a cloud sandbox has no host repository".to_string(),
                Severity::Error,
            )]),
            "a cloud profile reports only the cloud message"
        );
        let no_keep = SandboxProfile {
            clone: Some("/r".to_string()),
            ..Default::default()
        };
        assert_eq!(
            profile_template_problems("p", &no_keep),
            problems(vec![(
                "keep",
                "[sandbox] profile.p clone: needs keep = true — the agent's commits live only in \
                 the sandbox until fetched, and a sandbox that is not kept is removed when its \
                 shell ends"
                    .to_string(),
                Severity::Error,
            )]),
            "clone without keep"
        );
        let mut bad_path = kept_profile(false);
        bad_path.clone = Some("src/x".to_string());
        assert_eq!(
            profile_template_problems("p", &bad_path),
            problems(vec![(
                "clone",
                "[sandbox] profile.p clone \"src/x\": an absolute path or ~/…, to a Git repository"
                    .to_string(),
                Severity::Error,
            )]),
            "a relative path"
        );
        let both = SandboxProfile {
            clone: Some("src/x".to_string()),
            ..Default::default()
        };
        assert_eq!(
            profile_template_problems("p", &both),
            problems(vec![
                (
                    "keep",
                    "[sandbox] profile.p clone: needs keep = true — the agent's commits live only \
                     in the sandbox until fetched, and a sandbox that is not kept is removed when \
                     its shell ends"
                        .to_string(),
                    Severity::Error,
                ),
                (
                    "clone",
                    "[sandbox] profile.p clone \"src/x\": an absolute path or ~/…, to a Git \
                     repository"
                        .to_string(),
                    Severity::Error,
                ),
            ]),
            "no keep and a bad path, keep first"
        );
        let mut good = kept_profile(false);
        good.clone = Some("~/src/x".to_string());
        assert_eq!(
            profile_template_problems("p", &good),
            vec![],
            "keep and ~/… pass"
        );
    }

    #[test]
    fn template_tags_are_image_refs() {
        for tag in [
            "my-env:v1",
            "ghcr.io/o/x:v2",
            "plain",
            "my_env:v1",
            "ghcr.io/o/x",
            "a/b",
        ] {
            assert_eq!(
                profile_template_problems("p", &profile_with(Some(tag), None, false)),
                vec![],
                "tag {tag} passes"
            );
        }
        for tag in ["My-Env:v1", "a b", ":v1"] {
            assert_eq!(
                profile_template_problems("p", &profile_with(Some(tag), None, false)),
                problems(vec![(
                    "template",
                    format!(
                        "[sandbox] profile.p template \"{tag}\": an image tag, such as my-env:v1"
                    ),
                    Severity::Error,
                )]),
                "tag {tag} gives the whole message"
            );
        }
    }

    #[test]
    fn pull_is_one_of_three() {
        for pull in ["missing", "never"] {
            assert_eq!(
                profile_template_problems("p", &profile_with(None, Some(pull), false)),
                vec![],
                "pull {pull} passes"
            );
        }
        assert_eq!(
            profile_template_problems("p", &profile_with(None, Some("always"), false)),
            problems(vec![(
                "pull",
                "[sandbox] profile.p pull \"always\": sbx reaches the registry on every \
                 create, which fails while the OS keychain is locked"
                    .to_string(),
                Severity::Warning,
            )])
        );
        assert_eq!(
            profile_template_problems("p", &profile_with(None, Some("sometimes"), false)),
            problems(vec![(
                "pull",
                "[sandbox] profile.p pull \"sometimes\": one of always, missing, never".to_string(),
                Severity::Error,
            )])
        );
    }

    #[test]
    fn cloud_platform_and_volumes_are_checked() {
        let cloud = |platform: Option<&str>, volumes: &[&str]| SandboxProfile {
            cloud: Some(crate::config::CloudProfile {
                platform: platform.map(str::to_string),
                volumes: volumes.iter().map(|v| v.to_string()).collect(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            profile_template_problems(
                "p",
                &cloud(Some("linux/arm64"), &["cache:/cache", "a_b-1:/data/x"])
            ),
            vec![],
            "an arm64 platform and two well-formed volumes pass"
        );
        assert_eq!(
            profile_template_problems("p", &cloud(Some("arm64"), &[])),
            problems(vec![(
                "cloud.platform",
                "[sandbox] profile.p cloud.platform \"arm64\": linux/amd64 or linux/arm64"
                    .to_string(),
                Severity::Error,
            )]),
            "a bare architecture is not a platform"
        );
        assert_eq!(
            profile_template_problems(
                "p",
                &cloud(
                    None,
                    &["Cache:/c", "cache", "cache:rel", "cache:/", "cache:/a:b"]
                )
            ),
            problems(vec![
                (
                    "cloud.volumes",
                    "[sandbox] profile.p cloud.volumes \"Cache:/c\": NAME:/path — a volume name \
                     (lowercase letters, digits, - and _) and an absolute path other than /"
                        .to_string(),
                    Severity::Error,
                ),
                (
                    "cloud.volumes",
                    "[sandbox] profile.p cloud.volumes \"cache\": NAME:/path — a volume name \
                     (lowercase letters, digits, - and _) and an absolute path other than /"
                        .to_string(),
                    Severity::Error,
                ),
                (
                    "cloud.volumes",
                    "[sandbox] profile.p cloud.volumes \"cache:rel\": NAME:/path — a volume \
                     name (lowercase letters, digits, - and _) and an absolute path other than /"
                        .to_string(),
                    Severity::Error,
                ),
                (
                    "cloud.volumes",
                    "[sandbox] profile.p cloud.volumes \"cache:/\": NAME:/path — a volume name \
                     (lowercase letters, digits, - and _) and an absolute path other than /"
                        .to_string(),
                    Severity::Error,
                ),
                (
                    "cloud.volumes",
                    "[sandbox] profile.p cloud.volumes \"cache:/a:b\": NAME:/path — a volume \
                     name (lowercase letters, digits, - and _) and an absolute path other than /"
                        .to_string(),
                    Severity::Error,
                ),
            ]),
            "each bad volume reports, in order"
        );
    }

    #[test]
    fn local_profiles_ignore_cloud_only_keys() {
        assert_eq!(
            profile_template_problems("p", &SandboxProfile::default()),
            vec![],
            "a default local profile carries no cloud-only keys"
        );
    }

    #[test]
    fn a_cloud_profile_takes_no_template_or_pull() {
        assert_eq!(
            profile_template_problems("p", &profile_with(Some("my-env:v1"), Some("never"), true)),
            problems(vec![
                (
                    "template",
                    "[sandbox] profile.p template: a cloud sandbox is not built from a \
                     local template"
                        .to_string(),
                    Severity::Error,
                ),
                (
                    "pull",
                    "[sandbox] profile.p pull: a cloud sandbox takes no pull policy".to_string(),
                    Severity::Error,
                ),
            ])
        );
    }
}
