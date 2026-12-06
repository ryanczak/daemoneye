//! The `Secret` config value type (M46 phase 06a): a literal string, a
//! daemon environment variable, or a file, for `models.<n>.api_key` and
//! `webhook.secret`. Its `Debug` and `Serialize` never print the value.

use std::path::Path;

use super::Config;
use super::diagnostic::KeyPath;

/// A secret value: a literal, `{ env = "NAME" }` (read at use) or
/// `{ file = "PATH" }` (read at load, trailing whitespace trimmed).
#[derive(Clone, PartialEq, Eq)]
pub enum Secret {
    /// The value written directly in `config.toml`.
    Literal(String),
    /// The daemon environment variable holding the value, read when used.
    Env(String),
    /// A file's content, read at load. `path` is as written in the config
    /// (absolute or `~/…`), so `Serialize` round-trips it.
    File { path: String, value: String },
}

impl Secret {
    /// A literal secret, for programmatic construction (tests, seeds).
    pub fn literal(value: impl Into<String>) -> Self {
        Secret::Literal(value.into())
    }

    /// An `{ env = "NAME" }` secret, for programmatic construction (tests,
    /// seeds).
    pub fn env(name: impl Into<String>) -> Self {
        Secret::Env(name.into())
    }

    /// The variable name when this is the `Env` form, `None` otherwise.
    pub fn env_name(&self) -> Option<&str> {
        match self {
            Secret::Env(name) => Some(name),
            _ => None,
        }
    }

    /// The secret's value: the literal, the file's content, or the
    /// environment variable (`""` when unset). The only way a value leaves
    /// this type.
    pub fn expose(&self) -> String {
        match self {
            Secret::Literal(value) => value.clone(),
            Secret::File { value, .. } => value.clone(),
            Secret::Env(name) => std::env::var(name).unwrap_or_default(),
        }
    }

    /// Parse the `{ file = "PATH" }` form: expand `~/`, read the file at
    /// load, trim trailing whitespace. Errors name the path, never the
    /// content.
    fn from_file(path: String) -> Result<Self, String> {
        let expanded = expand_home(&path)?;
        let raw = std::fs::read_to_string(&expanded)
            .map_err(|e| format!("cannot read secret file `{path}`: {e}"))?;
        let value = raw.trim_end();
        if value.is_empty() {
            return Err(format!("secret file `{path}` is empty"));
        }
        Ok(Secret::File {
            path,
            value: value.to_string(),
        })
    }
}

/// `PATH` is absolute, or `~/…` expanded against `HOME`. Anything else is a
/// parse error naming the path.
fn expand_home(path: &str) -> Result<std::path::PathBuf, String> {
    if let Some(rest) = path.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_default();
        if home.is_empty() {
            return Err(format!(
                "secret file `{path}` starts with `~/` but HOME is not set"
            ));
        }
        return Ok(Path::new(&home).join(rest));
    }
    if path.starts_with('/') {
        return Ok(std::path::PathBuf::from(path));
    }
    Err(format!(
        "secret file `{path}` is relative: use an absolute path or one starting with `~/`"
    ))
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Secret::Literal(_) => f.write_str("Secret(literal)"),
            Secret::Env(name) => write!(f, "Secret(env {name})"),
            Secret::File { path, .. } => write!(f, "Secret(file {path})"),
        }
    }
}

impl<'de> serde::Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        const FORMS: &str = "declare exactly one of `env` or `file`";
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Secret;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a literal string, { env = \"NAME\" } or { file = \"PATH\" }")
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(Secret::Literal(value.to_string()))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<Self::Value, A::Error> {
                let first = access
                    .next_key::<String>()?
                    .ok_or_else(|| serde::de::Error::custom(FORMS))?;
                match first.as_str() {
                    "env" => {
                        let name: String = access.next_value()?;
                        if access.next_key::<String>()?.is_some() {
                            return Err(serde::de::Error::custom(FORMS));
                        }
                        if name.is_empty() {
                            return Err(serde::de::Error::custom(
                                "`env` must name a non-empty environment variable",
                            ));
                        }
                        Ok(Secret::Env(name))
                    }
                    "file" => {
                        let path: String = access.next_value()?;
                        if access.next_key::<String>()?.is_some() {
                            return Err(serde::de::Error::custom(FORMS));
                        }
                        if path.is_empty() {
                            return Err(serde::de::Error::custom(
                                "`file` must name a non-empty path",
                            ));
                        }
                        Secret::from_file(path).map_err(serde::de::Error::custom)
                    }
                    other => Err(serde::de::Error::custom(format!(
                        "unknown key `{other}`: {FORMS}"
                    ))),
                }
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

/// A hash of the value keyed by one per-process random key, as 16 hex
/// digits. Stable inside one daemon (so a changed literal shows in a reload
/// diff), meaningless outside it.
fn digest(value: &str) -> String {
    use std::hash::BuildHasher;
    static KEYS: std::sync::OnceLock<std::collections::hash_map::RandomState> =
        std::sync::OnceLock::new();
    let state = KEYS.get_or_init(std::collections::hash_map::RandomState::new);

    format!("{:016x}", state.hash_one(value))
}

impl serde::Serialize for Secret {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            // A literal is never written back: a per-process digest stands
            // in for it, so a changed literal still shows in a reload diff.
            Secret::Literal(value) => {
                serializer.serialize_str(&format!("<secret:{}>", digest(value)))
            }
            Secret::Env(name) => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("env", name)?;
                map.end()
            }
            Secret::File { path, .. } => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("file", path)?;
                map.end()
            }
        }
    }
}

/// `deserialize_with` helper for the two secret fields: an empty literal
/// (`api_key = ""`, as the seeded config and existing user files carry)
/// means absent.
pub(crate) fn empty_literal_is_absent<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Secret>, D::Error> {
    let secret = serde::Deserialize::deserialize(deserializer)?;
    Ok(match secret {
        Some(Secret::Literal(value)) if value.is_empty() => None,
        other => other,
    })
}

/// The key paths of every literal `Secret` in `cfg` — `models.<n>.api_key`,
/// `webhook.secret`, each literal mcp http header and a literal mcp http
/// bearer token — sorted. `Config::check_file` warns on each when the file
/// is readable by group or other.
pub(crate) fn literal_key_paths(cfg: &Config) -> Vec<KeyPath> {
    let mut out = Vec::new();
    let mut names: Vec<&String> = cfg.models.keys().collect();
    names.sort();
    for name in names {
        if matches!(&cfg.models[name].api_key, Some(Secret::Literal(_))) {
            out.push(KeyPath::new().key("models").key(name).key("api_key"));
        }
    }
    if matches!(&cfg.webhook.secret, Some(Secret::Literal(_))) {
        out.push(KeyPath::new().key("webhook").key("secret"));
    }
    let mut servers: Vec<(&String, &super::McpServerEntry)> = cfg.mcp.servers.iter().collect();
    servers.sort_by(|a, b| a.0.cmp(b.0));
    for (name, entry) in servers {
        let super::McpServerTransport::Http(http) = &entry.transport else {
            continue;
        };
        let mut header_paths = Vec::new();
        for (header, secret) in &http.headers {
            if matches!(secret, Secret::Literal(_)) {
                header_paths.push(
                    KeyPath::new()
                        .key("mcp")
                        .key("servers")
                        .key(name)
                        .key("http")
                        .key("headers")
                        .key(header),
                );
            }
        }
        header_paths.sort_by_key(|a| a.to_string());
        out.extend(header_paths);
        if matches!(&http.bearer_token, Some(Secret::Literal(_))) {
            out.push(
                KeyPath::new()
                    .key("mcp")
                    .key("servers")
                    .key(name)
                    .key("http")
                    .key("bearer_token"),
            );
        }
    }
    out.sort_by_key(|a| a.to_string());
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    /// A holder so `Secret` can round-trip through a TOML document: the
    /// crate's `toml::to_string` serializes a table, not a bare value.
    #[derive(Serialize, Deserialize)]
    struct Holder {
        s: Secret,
    }

    fn parse(text: &str) -> Result<Holder, toml::de::Error> {
        toml::from_str(text)
    }

    fn parse_secret(text: &str) -> Secret {
        parse(text).expect("parses").s
    }

    #[test]
    fn config_secret_forms_parse() {
        let (_guard, home) = crate::test_home();
        std::fs::write(home.path().join("key.txt"), "file-secret\n\n  \n").expect("write");

        let literal = parse_secret("s = \"sk-literal\"\n");
        assert_eq!(literal, Secret::Literal("sk-literal".to_string()));
        assert_eq!(literal.expose(), "sk-literal");

        let env = parse_secret("s = { env = \"MY_VAR\" }\n");
        assert_eq!(env, Secret::Env("MY_VAR".to_string()));

        let file = parse_secret("s = { file = \"~/key.txt\" }\n");
        assert_eq!(
            file.expose(),
            "file-secret",
            "trailing whitespace is trimmed"
        );
        match &file {
            Secret::File { path, .. } => {
                assert_eq!(path, "~/key.txt", "the path is kept as written");
            }
            other => panic!("expected the file form, got {other:?}"),
        }
    }

    #[test]
    fn config_secret_env_is_read_at_use() {
        // Nothing sets this name, so parsing must succeed and expose() must
        // give "" — the same an unset provider variable gives today.
        let env = parse_secret("s = { env = \"DAEMONEYE_UNSET_SECRET_VAR_9F3A\" }\n");
        assert_eq!(env.expose(), "");
    }

    #[test]
    fn config_secret_bad_shapes_are_refused() {
        let cases: &[(&str, &str)] = &[
            ("s = {}", "exactly one of `env` or `file`"),
            (
                "s = { env = \"A\", file = \"/x\" }",
                "exactly one of `env` or `file`",
            ),
            ("s = { envv = \"A\" }", "unknown key `envv`"),
            ("s = { env = \"\" }", "non-empty"),
            (
                "s = { file = \"relative/path\" }",
                "absolute path or one starting with `~/`",
            ),
        ];
        for (text, needle) in cases {
            let err = match parse(text) {
                Err(err) => err,
                Ok(_) => panic!("{text}: expected a parse error"),
            };
            assert!(
                err.to_string().contains(needle),
                "{text}: expected `{needle}` in the error: {err}"
            );
        }

        let (_guard, home) = crate::test_home();
        let missing = match parse(&format!(
            "s = {{ file = \"{}/missing-secret-file\" }}",
            home.path().display()
        )) {
            Err(err) => err,
            Ok(_) => panic!("a missing file refuses"),
        };
        assert!(
            missing.to_string().contains("cannot read secret file"),
            "{missing}"
        );

        let empty_path = home.path().join("empty-secret-file");
        std::fs::write(&empty_path, "  \n\t\n").expect("write");
        let empty = match parse(&format!("s = {{ file = \"{}\" }}", empty_path.display())) {
            Err(err) => err,
            Ok(_) => panic!("an empty file refuses"),
        };
        assert!(
            empty.to_string().contains("is empty"),
            "the error names the empty file: {empty}"
        );
    }

    #[test]
    fn config_secret_never_prints_the_value() {
        let literal = Secret::literal("hunter2-value");
        let debug = format!("{literal:?}");
        assert!(
            !debug.contains("hunter2-value"),
            "Debug never prints the value: {debug}"
        );
        assert_eq!(debug, "Secret(literal)");

        let toml_text = toml::to_string(&Holder { s: literal.clone() }).expect("toml");
        assert!(
            !toml_text.contains("hunter2-value"),
            "Serialize never prints the value: {toml_text}"
        );
        let json_text = serde_json::to_string(&literal).expect("json");
        assert!(!json_text.contains("hunter2-value"), "{json_text}");

        let entry = crate::config::ModelEntry {
            api_key: Some(literal.clone()),
            ..crate::config::ModelEntry::default()
        };
        let entry_text = format!("{entry:?}");
        assert!(!entry_text.contains("hunter2-value"), "{entry_text}");
        let entry_toml = toml::to_string(&entry).expect("toml");
        assert!(!entry_toml.contains("hunter2-value"), "{entry_toml}");

        let webhook = crate::config::WebhookConfig {
            secret: Some(literal),
            ..crate::config::WebhookConfig::default()
        };
        let webhook_text = format!("{webhook:?}");
        assert!(!webhook_text.contains("hunter2-value"), "{webhook_text}");
        let webhook_toml = toml::to_string(&webhook).expect("toml");
        assert!(!webhook_toml.contains("hunter2-value"), "{webhook_toml}");
    }

    #[test]
    fn config_secret_serializes_as_it_parses() {
        let (_guard, home) = crate::test_home();
        let file_path = home.path().join("roundtrip-secret");
        std::fs::write(&file_path, "v\n").expect("write");
        let file_text = format!("s = {{ file = \"{}\" }}", file_path.display());
        for (text, expected) in [
            ("s = { env = \"NAME\" }", Secret::Env("NAME".to_string())),
            (
                file_text.as_str(),
                Secret::File {
                    path: file_path.display().to_string(),
                    value: "v".to_string(),
                },
            ),
        ] {
            let written = toml::to_string(&Holder {
                s: expected.clone(),
            })
            .expect("serializes");
            let reparsed = parse(&written).expect("round-trips");
            assert_eq!(reparsed.s, expected, "{text} round-trips");
            let body = written.trim().strip_prefix("[s]\n").expect("[s] table");
            let inline = format!("s = {{ {body} }}");
            assert_eq!(inline, text, "the table shape is preserved");
        }

        let a = toml::to_string(&Holder {
            s: Secret::literal("value-a"),
        })
        .expect("serializes");
        let b = toml::to_string(&Holder {
            s: Secret::literal("value-b"),
        })
        .expect("serializes");
        assert_ne!(
            a, b,
            "two literals serialize differently inside one process"
        );
        let a_again = toml::to_string(&Holder {
            s: Secret::literal("value-a"),
        })
        .expect("serializes");
        assert_eq!(a, a_again, "the same literal serializes the same");

        // The digest form still parses, as a literal.
        let reparsed = parse(&a).expect("the digest form re-parses");
        assert!(
            matches!(reparsed.s, Secret::Literal(_)),
            "a serialized literal parses back as a literal: {a}"
        );
    }

    #[test]
    fn config_secret_empty_literal_is_absent() {
        let cfg: crate::config::Config = toml::from_str(
            "[models.default]\nprovider = \"anthropic\"\nmodel = \"m\"\napi_key = \"\"\n\
             [webhook]\nsecret = \"\"\n",
        )
        .expect("empty literals parse");
        assert_eq!(
            cfg.models["default"].api_key, None,
            "api_key = \"\" means absent"
        );
        assert_eq!(cfg.webhook.secret, None, "secret = \"\" means absent");
    }

    #[test]
    fn config_secret_literal_in_readable_file_warns() {
        use crate::config::{Config, Severity};
        use std::os::unix::fs::PermissionsExt;

        let (_guard, _home) = crate::test_home();
        crate::config::Config::ensure_dirs().ok();
        let path = crate::config::etc_dir().join("config.toml");
        let literal = "[models.default]\nprovider = \"anthropic\"\nmodel = \"m\"\n\
                       api_key = \"sk-literal\"\n";
        std::fs::write(&path, literal).expect("write config.toml");

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let out = Config::check_file();
        let hit = out
            .diagnostics
            .iter()
            .find(|d| d.path.to_string() == "models.default.api_key")
            .unwrap_or_else(|| {
                panic!(
                    "a readable file warns on the literal: {:?}",
                    out.diagnostics
                )
            });
        assert_eq!(hit.severity, Severity::Warning);
        let remedies = format!("{} {:?}", hit.message, hit.hint);
        assert!(
            remedies.contains("env") && remedies.contains("file") && remedies.contains("chmod 600"),
            "the warning names the remedies: {remedies}"
        );

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        let out = Config::check_file();
        assert!(
            !out.diagnostics
                .iter()
                .any(|d| d.path.to_string() == "models.default.api_key"),
            "0o600 warns on nothing: {:?}",
            out.diagnostics
        );

        let env_form = "[models.default]\nprovider = \"anthropic\"\nmodel = \"m\"\n\
                        api_key = { env = \"MY_KEY_VAR\" }\n";
        std::fs::write(&path, env_form).expect("write config.toml");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let out = Config::check_file();
        assert!(
            !out.diagnostics
                .iter()
                .any(|d| d.path.to_string() == "models.default.api_key"),
            "the env form warns at no mode: {:?}",
            out.diagnostics
        );
    }

    fn mcp_with_http(http_line: &str) -> Config {
        toml::from_str(&format!(
            "[mcp.servers.remote]\nhttp = {{ url = \"https://x\", {http_line} }}\n"
        ))
        .expect("the entry parses")
    }

    #[test]
    fn mcp_secret_literals_are_listed() {
        let cfg = mcp_with_http(
            "headers = { X_Api = \"hdr-lit-1\", X_Env = { env = \"HDR_VAR\" } }, \
             bearer_token = \"tok-lit-1\"",
        );
        let paths = literal_key_paths(&cfg)
            .into_iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>();
        assert!(
            paths.contains(&"mcp.servers.remote.http.headers.X_Api".to_string()),
            "the literal header is listed: {paths:?}"
        );
        assert!(
            paths.contains(&"mcp.servers.remote.http.bearer_token".to_string()),
            "the literal bearer token is listed: {paths:?}"
        );
        assert!(
            !paths
                .iter()
                .any(|p| p.contains("X_Env") || p.contains("HDR_VAR")),
            "an {{ env = … }} header is not listed: {paths:?}"
        );
        let mut sorted = paths.clone();
        sorted.sort();
        assert_eq!(paths, sorted, "the list is sorted");
    }
}
