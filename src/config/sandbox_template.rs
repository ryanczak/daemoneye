//! The `[sandbox.profile.<name>]` template keys — `template` and `pull` —
//! checked lexically before any `sbx` call, the way `sandbox_env` checks the
//! environment keys. Each problem is one message plus its severity; the
//! caller decides what to do with it. Pure.

use crate::config::diagnostic::Severity;

/// `^[a-z0-9][a-z0-9._/-]*(:[A-Za-z0-9_][A-Za-z0-9_.-]{0,127})?$`.
fn template_tag_is_valid(tag: &str) -> bool {
    let mut name = tag;
    let mut tag_part = None;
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
        tag_part = Some(version);
    }
    let mut chars = name.chars();
    if !matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return false;
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '/' | '-'))
    {
        return false;
    }
    tag_part.is_some() || !name.contains('/')
}

const PULL_POLICIES: &[&str] = &["always", "missing", "never"];

/// One profile's template problems, as `(key, message, severity)` triples in
/// template-then-pull order. A cloud profile reports only the cloud message
/// for each key it sets. Pure.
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
    out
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

    #[test]
    fn template_tags_are_image_refs() {
        for tag in ["my-env:v1", "ghcr.io/o/x:v2", "plain"] {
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
