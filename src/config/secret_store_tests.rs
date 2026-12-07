//! Tests for `secret_store.rs` (M46 10c).

use super::*;

fn config_with_literal_and_reference() -> String {
    "[models.default]\n\
     provider = \"anthropic\"\n\
     api_key = \"sk-test-0123456789abcdef\"\n\n\
     [webhook]\n\
     secret = { env = \"HOOK\" }\n"
        .to_string()
}

#[test]
fn a_literal_is_read_and_a_reference_is_not() {
    let text = config_with_literal_and_reference();
    assert_eq!(
        read_literal(&text, "models.default.api_key")
            .as_deref()
            .map(String::as_str),
        Some("sk-test-0123456789abcdef")
    );
    assert_eq!(read_literal(&text, "webhook.secret"), None);
    assert_eq!(read_literal(&text, "models.other.api_key"), None);
}

#[test]
fn a_literal_under_a_quoted_name_is_read() {
    let text = "[mcp.servers.web.http.headers]\n\
                \"X-Api-Key\" = \"sk-test-0123456789abcdef\"\n";
    assert_eq!(
        read_literal(text, "mcp.servers.web.http.headers.\"X-Api-Key\"")
            .as_deref()
            .map(String::as_str),
        Some("sk-test-0123456789abcdef")
    );
}

#[test]
fn an_unparsable_text_and_an_indexed_key_read_as_none() {
    assert_eq!(read_literal("not toml {{{", "webhook.secret"), None);
    assert_eq!(read_literal("[a]\nb = 1\n", "a.b[0]"), None);
}

#[test]
fn a_secret_file_is_written_0600_in_a_0700_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("secrets");
    let value = b"sk-test-0123456789abcdef";
    let written =
        write_secret_file(&store, "models.default.api_key", value).expect("write_secret_file");
    assert_eq!(std::fs::read(&written).expect("read"), value);
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(
        std::fs::metadata(&written)
            .expect("file")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(&store).expect("dir").permissions().mode() & 0o777,
        0o700
    );
}

#[test]
fn an_overwrite_keeps_the_file_0600() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("secrets");
    write_secret_file(&store, "k", b"one").expect("first write");
    write_secret_file(&store, "k", b"two").expect("second write");
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(
        std::fs::metadata(store.join("k"))
            .expect("file")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(std::fs::read(store.join("k")).expect("read"), b"two");
}

#[test]
fn a_file_name_never_leaves_the_directory() {
    assert_eq!(
        secret_file_name("mcp.servers.gh.http.headers.Authorization").as_deref(),
        Some("mcp.servers.gh.http.headers.Authorization")
    );
    for key in [
        "mcp.servers.gh.http.headers.\"../../x\"",
        "mcp.servers.gh.http.headers.\"a/b\"",
        "/etc/passwd",
    ] {
        let name = secret_file_name(key).expect("a name");
        assert!(!name.contains('/'), "{name}");
    }
    assert_eq!(secret_file_name(".."), None);
    assert_eq!(secret_file_name(""), None);
}

#[test]
fn secret_keys_and_non_secret_keys() {
    assert!(is_secret_key("models.default.api_key"));
    assert!(is_secret_key("webhook.secret"));
    assert!(!is_secret_key("webhook.port"));
    assert!(!is_secret_key("models.default.api_key[0]"));
    assert!(!is_secret_key("no.such.key"));
}

#[test]
fn trailing_line_endings_are_trimmed_and_empty_is_none() {
    assert_eq!(
        typed_value(Zeroizing::new(b"sk-test-0123456789abcdef\n".to_vec()))
            .expect("value")
            .as_slice(),
        b"sk-test-0123456789abcdef"
    );
    assert_eq!(
        typed_value(Zeroizing::new(b"sk-test-0123456789abcdef\r\n".to_vec()))
            .expect("value")
            .as_slice(),
        b"sk-test-0123456789abcdef"
    );
    assert_eq!(typed_value(Zeroizing::new(b"\n".to_vec())), None);
    assert_eq!(typed_value(Zeroizing::new(Vec::new())), None);
}
