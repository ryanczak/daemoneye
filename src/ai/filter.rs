use crate::util::UnpoisonExt;
use regex::{Regex, Replacer};
use std::borrow::Cow;
use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(test)]
mod mask_counters {
    use std::cell::Cell;
    thread_local! {
        /// Counts per-pattern `is_match` calls in `mask_sensitive`'s loop; used
        /// by `clean_text_runs_no_pattern_scan` to pin the `RegexSet`
        /// pre-filter.
        pub static MASK_PATTERN_SCANS: Cell<usize> = const { Cell::new(0) };
    }
}
#[cfg(test)]
use mask_counters::MASK_PATTERN_SCANS;

/// The compiled pattern set plus its `RegexSet` pre-filter. Both come from the
/// same `compile_patterns` call, so the set can never disagree with `pats`.
pub struct Masker {
    set: Option<regex::RegexSet>,
    pats: Vec<(Regex, String, bool)>,
}

/// The compiled pattern set. An empty list means "not initialised yet" and
/// `mask_sensitive` builds the built-ins on first use; `init_masking`
/// replaces the whole list on every call, so a reload can re-apply it.
static PATTERNS: RwLock<Option<Masker>> = RwLock::new(None);

/// Serialises the tests that replace the process-wide pattern set with
/// `init_masking`. The lib-test binary runs its tests in parallel on one
/// `PATTERNS`, so two tests that install different sets interleave and fail
/// each other's assertions. Hold a guard for the whole test.
#[cfg(test)]
pub(crate) static MASKING_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// Per-type redaction counters (lifetime of the daemon process).
static REDACT_AWS_KEY: AtomicUsize = AtomicUsize::new(0);
static REDACT_PRIVATE_KEY: AtomicUsize = AtomicUsize::new(0);
static REDACT_GCP_KEY: AtomicUsize = AtomicUsize::new(0);
static REDACT_JWT: AtomicUsize = AtomicUsize::new(0);
static REDACT_GITHUB_TOKEN: AtomicUsize = AtomicUsize::new(0);
static REDACT_DB_URL: AtomicUsize = AtomicUsize::new(0);
static REDACT_GENERIC: AtomicUsize = AtomicUsize::new(0);
static REDACT_CARD: AtomicUsize = AtomicUsize::new(0);
static REDACT_SSN: AtomicUsize = AtomicUsize::new(0);
static REDACT_USER: AtomicUsize = AtomicUsize::new(0);
static REDACT_SSH_PUBKEY: AtomicUsize = AtomicUsize::new(0);
static REDACT_SSH_HOST: AtomicUsize = AtomicUsize::new(0);

fn counter_for(rep: &str) -> &'static AtomicUsize {
    match rep {
        "<AWS_KEY>" => &REDACT_AWS_KEY,
        "<PRIVATE_KEY>" => &REDACT_PRIVATE_KEY,
        "<GCP_KEY>" => &REDACT_GCP_KEY,
        "<JWT>" => &REDACT_JWT,
        "<GITHUB_TOKEN>" => &REDACT_GITHUB_TOKEN,
        "<DB_URL>" => &REDACT_DB_URL,
        "<CARD>" => &REDACT_CARD,
        "<SSN>" => &REDACT_SSN,
        "<SSH_PUBKEY>" => &REDACT_SSH_PUBKEY,
        "<SSH_HOST>" => &REDACT_SSH_HOST,
        _ => &REDACT_GENERIC,
    }
}

/// Returns a snapshot of redaction counts by type since daemon start.
/// All built-in types are always included, even when the count is zero.
pub fn get_redaction_counts() -> std::collections::HashMap<String, usize> {
    let raw = [
        ("AWS Key", REDACT_AWS_KEY.load(Ordering::Relaxed)),
        ("Private Key", REDACT_PRIVATE_KEY.load(Ordering::Relaxed)),
        ("GCP Key", REDACT_GCP_KEY.load(Ordering::Relaxed)),
        ("JWT", REDACT_JWT.load(Ordering::Relaxed)),
        ("GitHub Token", REDACT_GITHUB_TOKEN.load(Ordering::Relaxed)),
        ("DB URL", REDACT_DB_URL.load(Ordering::Relaxed)),
        ("Secret", REDACT_GENERIC.load(Ordering::Relaxed)),
        ("Card", REDACT_CARD.load(Ordering::Relaxed)),
        ("SSN", REDACT_SSN.load(Ordering::Relaxed)),
        ("User Defined", REDACT_USER.load(Ordering::Relaxed)),
        (
            "SSH Secrets",
            REDACT_SSH_PUBKEY.load(Ordering::Relaxed) + REDACT_SSH_HOST.load(Ordering::Relaxed),
        ),
    ];
    raw.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// Built-in (always-on) pattern definitions: `(regex, replacement)`.
fn builtin_defs() -> &'static [(&'static str, &'static str)] {
    &[
        // AWS access key IDs  (AKIA…)
        (r"AKIA[0-9A-Z]{16}", "<AWS_KEY>"),
        // PEM private key blocks (RSA, EC, OPENSSH, PKCS#8's bare
        // `PRIVATE KEY`, PGP's `PRIVATE KEY BLOCK`)
        (
            r"-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----",
            "<PRIVATE_KEY>",
        ),
        // GCP service-account JSON: "private_key" field (value is always a PEM key)
        (r#""private_key"\s*:\s*"[^"]+""#, "<GCP_KEY>"),
        // JWT bearer tokens: three base64url segments; header always starts with eyJ
        (
            r"eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+",
            "<JWT>",
        ),
        // GitHub PATs — classic (ghp_/gho_/ghu_/ghs_/ghr_) and fine-grained (github_pat_)
        (r"gh[psohr]_[A-Za-z0-9]{36}", "<GITHUB_TOKEN>"),
        (r"github_pat_[A-Za-z0-9_]{22,}", "<GITHUB_TOKEN>"),
        // Database / broker connection strings with embedded credentials
        (
            r"(?i)(postgresql|postgres|mysql|mongodb(\+srv)?|redis|amqps?|rabbitmq)://[^:@\s]+:[^@\s]+@\S+",
            "<DB_URL>",
        ),
        // Credentials in an http(s) URL's userinfo (`https://user:secret@host`);
        // an `@` after the authority (a path or query) is not userinfo
        (r"(?i)https?://[^\s/@:]+:[^\s/@]+@", "<URL_CREDENTIALS>"),
        // Generic key=value / key: value secret assignments
        (
            r"(?i)(password|passwd|secret|token|api[_\-]?key|apikey)\s*[=:]\s*\S+",
            "<REDACTED>",
        ),
        // URL query-param secrets: ?password=… or &api_key=…
        (
            r"(?i)[?&](password|passwd|secret|token|api[_\-]?key)=[^\s&]+",
            "<REDACTED>",
        ),
        // Basic credit card (4-group 16-digit number)
        (r"\b(?:\d{4}[- ]){3}\d{4}\b", "<CARD>"),
        // US Social Security Number
        (r"\b\d{3}-\d{2}-\d{4}\b", "<SSN>"),
        // SSH public keys: id_rsa.pub, authorized_keys, known_hosts key data.
        // All OpenSSH public key types start with "AAAA" in base64.
        (
            r"(?:ssh-(?:rsa|dss|ed25519)|ecdsa-sha2-nistp(?:256|384|521)|sk-(?:ssh-ed25519|ecdsa-sha2-nistp256)@openssh\.com)\s+AAAA[A-Za-z0-9+/=]+",
            "<SSH_PUBKEY>",
        ),
        // M36 phase-10 (S5): the secret forms the direct-assignment pattern
        // above misses. Order matters — the specific forms run first so their
        // type-aware replacements win; the bare-key sweep is last.
        // AWS secret access keys, env form and .aws/credentials ini form.
        (
            r"(?i)aws_secret_access_key\s*[=:]\s*[A-Za-z0-9/+=]{40}",
            "<REDACTED>",
        ),
        // JSON-quoted secret values: "password": "…" / "api_key":"…".
        (
            r#"(?i)"(password|passwd|secret|api[_\-]?key|apikey|secret[_\-]?key|access[_\-]?key|client[_\-]?secret|auth[_\-]?token|refresh[_\-]?token|session[_\-]?token|private[_\-]?key)"\s*:\s*"[^"]*""#,
            r#""$1": "<REDACTED>""#,
        ),
        // Authorization / Proxy-Authorization headers with a credential scheme.
        (
            r"(?i)(authorization|proxy-authorization)\s*:\s*(bearer|basic|digest|token|negotiate|ntlm)\s+[^\s,;]+",
            "<REDACTED>",
        ),
        // Model-provider API keys standing alone: OpenAI (sk-…, sk-proj-…),
        // Anthropic (sk-ant-…), Google (AIza…). Namespaces that are not
        // secrets — the hyphenated tool names below — do not start with these.
        (r"\bsk-(?:ant-|proj-)?[A-Za-z0-9_\-]{20,}\b", "<REDACTED>"),
        (r"\bAIza[A-Za-z0-9_\-]{35}\b", "<REDACTED>"),
        // URL query-parameter secrets: ?key=…, &api_key=…, ?token=… — the
        // Gemini stream URL's form, which survives in a pasted URL.
        (
            r"[?&](?:key|api_key|apikey|token|access_token|password|secret)\s*=\s*[A-Za-z0-9_\-\.]+",
            "<REDACTED>",
        ),
        // SSH config file directives that reveal server topology.
        // Matches: HostName <value> and IdentityFile <value> (case-insensitive),
        // only as a directive at the start of a line, with a value whose first
        // character is neither `-` nor whitespace (so "hostname -f" and prose
        // such as "the hostname is pinky" stay untouched). The `regex` crate has
        // no lookahead, hence the negated class instead of `(?!-)\S+`.
        (
            r"(?mi)^[ \t]*(?:HostName|IdentityFile)[ \t]+[^-\s]\S*",
            "<SSH_HOST>",
        ),
    ]
}

/// Compile built-in patterns plus any caller-supplied extras into a pattern list.
/// Each entry is `(regex, replacement, is_user)` where `is_user` marks user-config patterns.
fn compile_patterns(extra: &[String]) -> Masker {
    let mut pats: Vec<(Regex, String, bool)> = Vec::new();
    for (pat, rep) in builtin_defs() {
        match Regex::new(pat) {
            Ok(re) => pats.push((re, rep.to_string(), false)),
            Err(e) => log::warn!("Built-in masking pattern failed to compile: {e}"),
        }
    }
    for pat in extra {
        match Regex::new(pat) {
            Ok(re) => pats.push((re, "<REDACTED>".to_string(), true)),
            Err(e) => log::warn!("Invalid masking pattern ignored ({pat}): {e}"),
        }
    }
    let set = match regex::RegexSet::new(pats.iter().map(|(re, _, _)| re.as_str())) {
        Ok(set) => Some(set),
        Err(e) => {
            log::warn!("Masking pre-filter failed to build; masking without it: {e}");
            None
        }
    };
    Masker { set, pats }
}

/// Initialise the global pattern set with built-in patterns plus `extra_patterns`
/// from the user's config. Callable on every reload: a later call replaces the
/// whole set. If never called, only built-in patterns are used.
pub fn init_masking(extra_patterns: &[String]) {
    let masker = compile_patterns(extra_patterns);
    *PATTERNS.write().unwrap_or_log() = Some(masker);
}

/// The live pattern set: whatever `init_masking` installed last, or the
/// built-ins alone when it has never run.
///
/// The install uses double-checked locking: the second `None` check happens
/// under the write lock, so an `init_masking(extras)` that lands between the
/// read-side check and the write lock cannot be overwritten by the built-ins.
fn patterns() -> std::sync::RwLockReadGuard<'static, Option<Masker>> {
    if PATTERNS.read().unwrap_or_log().is_some() {
        return PATTERNS.read().unwrap_or_log();
    }
    {
        let mut guard = PATTERNS.write().unwrap_or_log();
        if guard.is_none() {
            *guard = Some(compile_patterns(&[]));
        }
    }
    PATTERNS.read().unwrap_or_log()
}

/// Mask all known-sensitive patterns in `text` before it is sent to an AI API.
pub fn mask_sensitive(text: &str) -> String {
    let guard = patterns();
    let Some(masker) = guard.as_ref() else {
        return text.to_string();
    };
    if let Some(set) = &masker.set
        && !set.is_match(text)
    {
        return text.to_string();
    }
    let mut result: Cow<str> = Cow::Borrowed(text);
    for (re, rep, is_user) in &masker.pats {
        #[cfg(test)]
        MASK_PATTERN_SCANS.with(|c| c.set(c.get() + 1));
        if re.is_match(&result) {
            let rep_str = rep.as_str();
            let counter = if *is_user {
                &REDACT_USER
            } else {
                counter_for(rep_str)
            };
            let n = replace_all_expanding(&mut result, re, rep_str);
            counter.fetch_add(n, Ordering::Relaxed);
        }
    }
    result.into_owned()
}

/// Replace every match of `re` in `result` with `rep`, expanding `$1`-style
/// captures, and return the number of matches replaced.
fn replace_all_expanding(result: &mut Cow<'_, str>, re: &regex::Regex, rep: &str) -> usize {
    struct Expand<'a> {
        rep: &'a str,
        count: usize,
    }

    impl regex::Replacer for Expand<'_> {
        fn replace_append(&mut self, caps: &regex::Captures<'_>, dst: &mut String) {
            self.count += 1;
            caps.expand(self.rep, dst);
        }
    }

    let mut replacer = Expand { rep, count: 0 };
    *result = Cow::Owned(re.replace_all(result, replacer.by_ref()).into_owned());
    replacer.count
}

/// Recursively mask every string **value** in a JSON tree in place.
/// Object keys, numbers, booleans and nulls are left untouched.
pub fn mask_json_value(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::String(s) => {
            let masked = mask_sensitive(s);
            if masked != *s {
                *s = masked;
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                mask_json_value(item);
            }
        }
        serde_json::Value::Object(map) => {
            for (_k, item) in map.iter_mut() {
                mask_json_value(item);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MASK_PATTERN_SCANS, MASKING_TEST_LOCK, REDACT_USER, compile_patterns, counter_for,
        mask_json_value, mask_sensitive, replace_all_expanding,
    };
    use std::cell::Cell;
    use std::sync::atomic::Ordering;

    /// Run the production replacement path over patterns compiled fresh
    /// (bypasses the global lock) so tests are isolated and can be run in any
    /// order without interfering with each other.
    fn mask(text: &str) -> String {
        let masker = compile_patterns(&[]);
        let mut result: std::borrow::Cow<str> = std::borrow::Cow::Borrowed(text);
        for (re, rep, is_user) in &masker.pats {
            if re.is_match(&result) {
                let rep_str = rep.as_str();
                let counter = if *is_user {
                    &REDACT_USER
                } else {
                    counter_for(rep_str)
                };
                let n = replace_all_expanding(&mut result, re, rep_str);
                counter.fetch_add(n, Ordering::Relaxed);
            }
        }
        result.into_owned()
    }

    /// M42 phase-11b red test 1: clean text must not run the per-pattern
    /// scans at all once the `RegexSet` pre-filter is in place.
    #[test]
    fn clean_text_runs_no_pattern_scan() {
        MASK_PATTERN_SCANS.with(|c| c.set(0));
        let text = "an ordinary sentence with nothing secret in it";
        let out = mask_sensitive(text);
        assert_eq!(out, text);
        assert_eq!(
            MASK_PATTERN_SCANS.with(Cell::get),
            0,
            "clean text must run no per-pattern is_match"
        );
    }

    #[test]
    fn aws_key() {
        assert!(mask("AKIAIOSFODNN7EXAMPLE").contains("<AWS_KEY>"));
    }

    #[test]
    fn private_key_pem() {
        let text =
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA\n-----END RSA PRIVATE KEY-----";
        assert!(mask(text).contains("<PRIVATE_KEY>"));
        for kind in [
            "PRIVATE KEY",
            "ENCRYPTED PRIVATE KEY",
            "PGP PRIVATE KEY BLOCK",
        ] {
            let text = format!("-----BEGIN {kind}-----\nMIIEpAIBAAKC\n-----END {kind}-----");
            assert_eq!(mask(&text), "<PRIVATE_KEY>", "{kind}");
        }
    }

    #[test]
    fn gcp_json_key() {
        let text = r#"{"private_key": "-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----\n"}"#;
        assert!(mask(text).contains("<GCP_KEY>"));
    }

    #[test]
    fn jwt() {
        let token = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9\
                     .eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4gRG9lIn0\
                     .SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
        assert!(mask(token).contains("<JWT>"));
    }

    #[test]
    fn github_pat_classic() {
        assert!(mask("ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefgh01").contains("<GITHUB_TOKEN>"));
        assert!(mask("ghs_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefgh01").contains("<GITHUB_TOKEN>"));
    }

    #[test]
    fn github_pat_fine_grained() {
        assert!(mask("github_pat_11ABCDEFG0abcdefghijklmnopqrst").contains("<GITHUB_TOKEN>"));
    }

    #[test]
    fn the_userinfo_of_a_url_is_masked() {
        let masked = mask("fetch https://bob:hunter2@example.com/x failed");
        assert!(!masked.contains("hunter2"), "{masked}");
        assert!(
            masked.contains("<URL_CREDENTIALS>example.com/x"),
            "{masked}"
        );
        for untouched in [
            "https://example.com/a@b",
            "https://host:8443/a@b",
            "mailto:a@b.c",
            "user@host",
        ] {
            assert_eq!(mask(untouched), untouched, "{untouched} has no userinfo");
        }
    }

    #[test]
    fn db_url_postgres() {
        assert!(mask("postgresql://admin:hunter2@db.example.com:5432/mydb").contains("<DB_URL>"));
    }

    #[test]
    fn db_url_mysql() {
        assert!(mask("mysql://root:password@localhost/app").contains("<DB_URL>"));
    }

    #[test]
    fn db_url_mongodb_srv() {
        assert!(
            mask("mongodb+srv://user:pass@cluster0.example.mongodb.net/db").contains("<DB_URL>")
        );
    }

    #[test]
    fn generic_assignment() {
        assert!(mask("password=supersecret").contains("<REDACTED>"));
        assert!(mask("api_key: abc123xyz").contains("<REDACTED>"));
        assert!(mask("SECRET=hunter2").contains("<REDACTED>"));
    }

    #[test]
    fn query_param_secret() {
        assert!(mask("https://api.example.com/v1?token=abc123&other=fine").contains("<REDACTED>"));
    }

    #[test]
    fn credit_card() {
        assert!(mask("card: 4111 1111 1111 1111").contains("<CARD>"));
        assert!(mask("4111-1111-1111-1111").contains("<CARD>"));
    }

    #[test]
    fn ssn() {
        assert!(mask("SSN: 123-45-6789").contains("<SSN>"));
    }

    #[test]
    fn extra_user_pattern() {
        let masker = compile_patterns(&["MYCO-[A-Z0-9]{8}".to_string()]);
        let mut result: std::borrow::Cow<str> =
            std::borrow::Cow::Borrowed("deploy key: MYCO-ABCD1234");
        for (re, rep, _) in &masker.pats {
            if re.is_match(&result) {
                result =
                    std::borrow::Cow::Owned(re.replace_all(&result, rep.as_str()).into_owned());
            }
        }
        assert!(result.contains("<REDACTED>"));
    }

    #[test]
    fn invalid_extra_pattern_is_ignored() {
        // Should not panic; just skips the bad pattern.
        let masker = compile_patterns(&["[invalid".to_string()]);
        // Built-in patterns should still be present.
        assert!(!masker.pats.is_empty());
    }

    #[test]
    fn clean_text_unchanged() {
        let text = "ls -la /home/user";
        assert_eq!(mask(text), text);
    }

    // ── Additional edge cases ─────────────────────────────────────────────────

    #[test]
    fn multiple_secrets_in_one_string() {
        let text = "AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE and password=hunter2";
        let out = mask(text);
        assert!(
            !out.contains("AKIAIOSFODNN7EXAMPLE"),
            "AWS key should be masked"
        );
        assert!(!out.contains("hunter2"), "password should be masked");
    }

    #[test]
    fn jwt_inside_json_value() {
        let text = r#"{"token": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c"}"#;
        let out = mask(text);
        assert!(out.contains("<JWT>"), "JWT inside JSON should be masked");
    }

    #[test]
    fn github_pat_fine_grained_masked() {
        let text = "token: github_pat_11ABCDEFG_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let out = mask(text);
        assert!(out.contains("<GITHUB_PAT>") || out.contains("<REDACTED>"));
        assert!(!out.contains("github_pat_11ABCDEFG"));
    }

    #[test]
    fn ssh_key_pem_masked() {
        let text =
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA\n-----END RSA PRIVATE KEY-----";
        let out = mask(text);
        assert!(
            !out.contains("MIIEpAIBAAKCAQEA"),
            "PEM body should be masked"
        );
    }

    #[test]
    fn credit_card_with_spaces_masked() {
        let text = "Payment card: 5555 5555 5555 4444";
        let out = mask(text);
        assert!(out.contains("<CARD>") || !out.contains("5555 5555 5555 4444"));
    }

    #[test]
    fn api_key_assignment_case_insensitive() {
        // Both "API_KEY" and "api_key" patterns should be caught.
        assert!(mask("API_KEY=abc123xyz").contains("<REDACTED>"));
        assert!(mask("api_key=abc123xyz").contains("<REDACTED>"));
    }

    #[test]
    fn url_without_credentials_not_masked() {
        let text = "https://example.com/api/v1/resource";
        let out = mask(text);
        assert_eq!(out, text, "plain URL should not be modified");
    }

    #[test]
    fn empty_string_unchanged() {
        assert_eq!(mask(""), "");
    }

    #[test]
    fn multiline_text_preserves_clean_lines() {
        let text = "ls -la\necho hello\ncat /etc/hostname";
        assert_eq!(mask(text), text);
    }

    // ── SSH-specific patterns ─────────────────────────────────────────────────

    #[test]
    fn ssh_rsa_pubkey_masked() {
        let text = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABgQC7user@host";
        let out = mask(text);
        assert!(
            out.contains("<SSH_PUBKEY>"),
            "ssh-rsa public key should be masked"
        );
        assert!(
            !out.contains("AAAAB3NzaC1yc2E"),
            "key data should not be present"
        );
    }

    #[test]
    fn ssh_ed25519_pubkey_masked() {
        let text = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAbcdef user@laptop";
        let out = mask(text);
        assert!(
            out.contains("<SSH_PUBKEY>"),
            "ssh-ed25519 public key should be masked"
        );
    }

    #[test]
    fn authorized_keys_line_masked() {
        // Typical authorized_keys line: key-type key-data optional-comment
        let text = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABgQDexample== deploy@ci";
        let out = mask(text);
        assert!(out.contains("<SSH_PUBKEY>"));
        assert!(!out.contains("AAAAB3Nz"));
    }

    #[test]
    fn known_hosts_key_data_masked() {
        // known_hosts lines end with a public key
        let text = "github.com ssh-rsa AAAAB3NzaC1yc2EAAAABIwAAAQEAq2A7hRGm";
        let out = mask(text);
        assert!(out.contains("<SSH_PUBKEY>"));
        assert!(!out.contains("AAAAB3Nz"));
        // hostname itself is preserved (not a secret)
        assert!(out.contains("github.com"));
    }

    #[test]
    fn ssh_config_hostname_masked() {
        let text = "  HostName 10.0.0.42";
        let out = mask(text);
        assert!(
            out.contains("<SSH_HOST>"),
            "HostName directive should be masked"
        );
        assert!(!out.contains("10.0.0.42"));
    }

    #[test]
    fn ssh_config_identityfile_masked() {
        let text = "  IdentityFile ~/.ssh/id_rsa_prod";
        let out = mask(text);
        assert!(
            out.contains("<SSH_HOST>"),
            "IdentityFile directive should be masked"
        );
        assert!(!out.contains("id_rsa_prod"));
    }

    #[test]
    fn ssh_config_hostname_case_insensitive() {
        assert!(mask("hostname 192.168.1.1").contains("<SSH_HOST>"));
        assert!(mask("HOSTNAME server.internal").contains("<SSH_HOST>"));
    }

    #[test]
    fn the_hostname_command_and_prose_are_not_masked() {
        for text in [
            "hostname\npinky",
            "$ hostname\npinky",
            "hostname -f",
            "the hostname is pinky",
        ] {
            let out = mask(text);
            assert_eq!(out, text, "output must be unchanged for {text:?}");
        }
    }

    #[test]
    fn ssh_config_lines_are_still_masked() {
        for (text, secret) in [
            ("HostName 10.0.0.5", "10.0.0.5"),
            ("Host web\n  HostName 10.0.0.5", "10.0.0.5"),
            ("\tIdentityFile ~/.ssh/id_ed25519", "id_ed25519"),
            ("hostname 192.168.1.1", "192.168.1.1"),
            ("HOSTNAME server.internal", "server.internal"),
        ] {
            let out = mask(text);
            assert!(out.contains("<SSH_HOST>"), "masked line expected: {out:?}");
            assert!(
                !out.contains(secret),
                "{secret:?} must be masked out of {out:?}"
            );
        }
    }

    #[test]
    fn ecdsa_pubkey_masked() {
        let text = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTY= user@host";
        let out = mask(text);
        assert!(out.contains("<SSH_PUBKEY>"));
    }

    #[test]
    fn test_mask_json_value_masks_nested_string_values() {
        let mut v = serde_json::json!({
            "level1": {
                "items": [
                    { "key": "AKIAIOSFODNN7EXAMPLE" }
                ],
                "direct": "AKIAIOSFODNN7EXAMPLE"
            },
            "top": "AKIAIOSFODNN7EXAMPLE"
        });
        mask_json_value(&mut v);
        // All string values should be masked
        assert!(v.to_string().contains("<AWS_KEY>"));
        assert!(!v.to_string().contains("AKIAIOSFODNN7EXAMPLE"));
    }

    #[test]
    fn test_mask_json_value_leaves_keys_and_non_strings() {
        let mut v = serde_json::json!({
            "token_usage": 123,
            "active": true,
            "notes": null,
            "label": "AKIAIOSFODNN7EXAMPLE"
        });
        mask_json_value(&mut v);
        // Key name preserved
        assert!(v.get("token_usage").is_some());
        // Non-string values unchanged
        assert_eq!(v.get("token_usage").and_then(|v| v.as_i64()), Some(123));
        assert_eq!(v.get("active").and_then(|v| v.as_bool()), Some(true));
        assert!(v.get("notes").is_some_and(|v| v.is_null()));
        // String value masked
        assert_eq!(v.get("label").and_then(|v| v.as_str()), Some("<AWS_KEY>"));
    }

    // ── M36 phase-10 (S5) — the secret forms the direct-assignment pattern
    // missed ──────────────────────────────────────────────────────────────────

    #[test]
    fn secrets_mask_aws_secret_env() {
        for text in [
            "export AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "aws_secret_access_key = wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        ] {
            let out = mask(text);
            assert!(
                !out.contains("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"),
                "the AWS secret key must be masked out of {out:?}"
            );
            assert!(
                out.contains("<REDACTED>"),
                "the AWS secret forms use the generic replacement: {out:?}"
            );
        }
    }

    #[test]
    fn secrets_mask_json_quoted() {
        let out = mask(r#"{"password": "hunter2"}"#);
        assert!(
            !out.contains("hunter2"),
            "a JSON-quoted password value must be masked: {out:?}"
        );
        assert!(out.contains("<REDACTED>"), "got {out:?}");

        let out = mask(r#"{"api_key":"sk-abcdefghijklmnopqrstuv"}"#);
        assert!(
            !out.contains("sk-abcdefghijklmnopqrstuv"),
            "a JSON-quoted api_key value must be masked: {out:?}"
        );
        assert!(out.contains("<REDACTED>"), "got {out:?}");
    }

    #[test]
    fn secrets_mask_bearer() {
        let out = mask("Authorization: Bearer sk-ant-api03-abcdefghijklmnop");
        assert!(
            !out.contains("sk-ant-api03-abcdefghijklmnop"),
            "a Bearer token must be masked: {out:?}"
        );
        assert!(out.contains("<REDACTED>"), "got {out:?}");
    }

    #[test]
    fn secrets_mask_bare_sk_key() {
        let out = mask("the key is sk-proj-ABCDEF1234567890abcdef");
        assert!(
            !out.contains("sk-proj-ABCDEF1234567890abcdef"),
            "a bare sk- key must be masked: {out:?}"
        );
        assert!(out.contains("<REDACTED>"), "got {out:?}");
    }

    #[test]
    fn secrets_mask_query_key() {
        let out = mask(
            "https://generativelanguage.googleapis.com/v1beta/models/m:streamGenerateContent?alt=sse&key=AIzaSyEXAMPLE123",
        );
        assert!(
            !out.contains("AIzaSyEXAMPLE123"),
            "a ?key= query parameter must be masked: {out:?}"
        );
        assert!(out.contains("<REDACTED>"), "got {out:?}");
    }

    #[test]
    fn secrets_mask_negatives() {
        for text in [
            "disk-usage-report-generator-tool",
            "task-scheduler-component-name",
            "the token expired",
            "AWS_REGION=us-east-1",
            "https://example.com/?keyword=rust",
        ] {
            assert_eq!(
                mask(text),
                text,
                "a non-secret string must be byte-identical: {text:?}"
            );
        }
    }

    #[test]
    fn json_secret_rule_keeps_its_key() {
        let _masking = crate::util::UnpoisonExt::unwrap_or_log(MASKING_TEST_LOCK.lock());
        super::init_masking(&[]);
        let out = super::mask_sensitive(r#"{"password": "hunter2"}"#);
        assert_eq!(
            out, r#"{"password": "<REDACTED>"}"#,
            "the JSON secret rule must keep the key name: {out:?}"
        );
        assert!(
            !out.contains("$1"),
            "the raw capture token must not leak: {out:?}"
        );

        let out = super::mask_sensitive(r#"{"API_KEY":"abc"}"#);
        assert_eq!(
            out, r#"{"API_KEY": "<REDACTED>"}"#,
            "the JSON secret rule must keep the key's case: {out:?}"
        );
        assert!(
            !out.contains("$1"),
            "the raw capture token must not leak: {out:?}"
        );
    }
}

#[cfg(test)]
mod reinit_tests {
    use super::super::filter::{MASKING_TEST_LOCK, init_masking, mask_json_value, mask_sensitive};

    /// `init_masking` replaces the whole pattern set on every call, so a
    /// reload can add a user pattern that `mask_sensitive` then applies —
    /// the never-again-set-once behaviour the OnceLock had.
    #[test]
    fn masking_reinit_applies_a_new_extra_pattern() {
        let _masking = crate::util::UnpoisonExt::unwrap_or_log(MASKING_TEST_LOCK.lock());
        const TOKEN: &str = "DEPROBE-00000000000000000000000000000099";
        let never = mask_sensitive(TOKEN);
        assert_eq!(
            never, TOKEN,
            "with no user pattern the token passes through unmasked: {never}"
        );

        init_masking(&[r"DEPROBE-[A-Z0-9]{32}".to_string()]);
        let masked = mask_sensitive(TOKEN);
        assert_eq!(
            masked, "<REDACTED>",
            "after re-init the user pattern masks the token: {masked}"
        );

        // The JSON walk goes through the same set.
        let mut v = serde_json::json!({"body": TOKEN});
        mask_json_value(&mut v);
        assert_eq!(
            v.to_string(),
            r#"{"body":"<REDACTED>"}"#,
            "the re-initialised set masks inside a JSON tree: {v}"
        );

        // Re-init back to the built-ins: the user pattern is gone.
        init_masking(&[]);
        assert_eq!(
            mask_sensitive(TOKEN),
            TOKEN,
            "re-init to built-ins drops the user pattern"
        );
    }
}
