//! Tests for the download and the URL sources: the parse rules, and the
//! streamed, capped, redirect-checked GET against a loopback server the
//! test itself serves. No test touches the network or the real
//! `~/.daemoneye`.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use super::super::Refusal;
use super::super::source::Source;
use super::{UrlPolicy, download};
use crate::skills::lock::{LockSourceKind, read_lock};

/// The test URL policy: the only loopback-allowing value, and it lives
/// under `#[cfg(test)]` in the download module.
const POLICY: UrlPolicy = UrlPolicy::LoopbackHttpAllowed;

/// 1 MiB.
const CAP: u64 = 1024 * 1024;

// parse ---------------------------------------------------------------------

#[test]
fn download_specs_parse() {
    // An https archive URL, ignoring case, with a query.
    let src = Source::parse("https://example.invalid/x.ZIP?download=1").expect("archive url");
    match &src {
        Source::Download { spec, url, file } => {
            assert_eq!(url, "https://example.invalid/x.ZIP?download=1");
            assert_eq!(spec, url);
            assert!(
                matches!(file, super::super::source::DownloadFile::Archive(_)),
                "an archive URL names an archive: {file:?}"
            );
        }
        other => panic!("an archive URL is a download: {other:?}"),
    }
    assert_eq!(src.kind(), LockSourceKind::Archive);

    // An https SKILL.md URL, ignoring case, with a fragment.
    let src =
        Source::parse("https://example.invalid/skills/pdf/Skill.MD#top").expect("skill.md url");
    match &src {
        Source::Download { url, file, .. } => {
            assert_eq!(url, "https://example.invalid/skills/pdf/Skill.MD#top");
            assert!(
                matches!(file, super::super::source::DownloadFile::SkillMd),
                "a SKILL.md URL names the file: {file:?}"
            );
        }
        other => panic!("a SKILL.md URL is a download: {other:?}"),
    }
    assert_eq!(src.kind(), LockSourceKind::Url);

    // The same URLs over http are refused: https only.
    for spec in [
        "http://example.invalid/x.zip",
        "http://example.invalid/skills/pdf/SKILL.md",
    ] {
        let Refusal(message) = Source::parse(spec).expect_err("http refused");
        assert!(message.contains("https"), "{spec}: {message}");
    }

    // A URL holding credentials is refused.
    let Refusal(message) =
        Source::parse("https://user@example.invalid/x.zip").expect_err("credentials refused");
    assert!(message.contains("credential"), "{message}");

    // A plain https URL is still git.
    let src = Source::parse("https://github.com/o/r").expect("git url");
    assert!(matches!(src, Source::Git { .. }), "{src:?}");
    assert_eq!(src.kind(), LockSourceKind::Git);
    let src = Source::parse("https://github.com/o/r.git@v1").expect("git url with ref");
    assert!(matches!(src, Source::Git { r#ref: Some(_), .. }), "{src:?}");

    // Re-parsing a lock entry by its recorded kind.
    let src = Source::from_lock(LockSourceKind::Archive, "https://example.invalid/x.zip")
        .expect("archive url from lock");
    assert!(
        matches!(src, Source::Download { .. }),
        "an https spec under an archive lock is a download: {src:?}"
    );
    let src = Source::from_lock(LockSourceKind::Url, "https://example.invalid/s/SKILL.md")
        .expect("skill.md url from lock");
    assert!(
        matches!(src, Source::Download { .. }),
        "a url lock is a SKILL.md download: {src:?}"
    );
    let src = Source::from_lock(LockSourceKind::Url, "https://example.invalid/x.zip")
        .expect("url lock re-parses by the URL's own suffix");
    assert!(matches!(src, Source::Download { .. }), "{src:?}");
}

// the loopback server -------------------------------------------------------

/// A canned `HTTP/1.1` response server on `127.0.0.1:0`, one connection
/// per request, `Connection: close`. The thread answers every connection
/// with `respond`, and `requests` carries each request's first line plus
/// its headers, in order.
struct Server {
    url: String,
    handle: Option<std::thread::JoinHandle<()>>,
    done: Option<mpsc::Sender<()>>,
}

impl Server {
    fn new(respond: impl Fn(&[u8], &mut dyn Write) + Send + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            listener.set_nonblocking(true).expect("nonblocking");
            while !matches!(done_rx.try_recv(), Err(mpsc::TryRecvError::Disconnected)) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                };
                let mut request = Vec::new();
                let mut byte = [0u8; 1];
                // Read up to the blank line ending the headers.
                loop {
                    match stream.read(&mut byte) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            request.push(byte[0]);
                            if request.ends_with(b"\r\n\r\n") || request.ends_with(b"\n\n") {
                                break;
                            }
                        }
                    }
                }
                respond(&request, &mut stream);
            }
        });
        Server {
            url: format!("http://127.0.0.1:{port}"),
            handle: Some(handle),
            done: Some(done_tx),
        }
    }

    fn get(&self, path: &str) -> String {
        format!("{}/{}", self.url, path.trim_start_matches('/'))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.done.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn ok_response(content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

/// A minimal zip holding one `SKILL.md`, built with the same zip crate
/// the extractor reads.
fn zip_body() -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default();
        w.start_file("SKILL.md", options).expect("start file");
        w.write_all(&skill_md_bytes("pdf", "body")).expect("write");
        w.finish().expect("finish");
    }
    buf.into_inner()
}

/// A unique temp pair, dropped with the test.
struct Roots {
    skills: PathBuf,
    quarantine: PathBuf,
    _base: tempfile::TempDir,
}

impl Roots {
    fn new() -> Self {
        let base = tempfile::Builder::new()
            .prefix("de_download_test_")
            .tempdir()
            .expect("temp dir");
        let skills = base.path().join("skills");
        let quarantine = base.path().join("var").join("skills-quarantine");
        fs::create_dir_all(&skills).expect("skills");
        fs::create_dir_all(&quarantine).expect("quarantine");
        Roots {
            skills,
            quarantine,
            _base: base,
        }
    }

    /// The download quarantine root is empty: nothing left behind.
    fn quarantine_empty(&self) -> bool {
        fs::read_dir(&self.quarantine).expect("quarantine").count() == 0
    }
}

// download ------------------------------------------------------------------

#[test]
fn a_download_streams_to_a_file_with_its_sha256() {
    let body = b"---\nname: pdf\ndescription: A download test skill.\n---\nbody\n";
    let server = Server::new(move |_, out| {
        let _ = out.write_all(&ok_response("text/markdown", body));
    });
    let roots = Roots::new();
    let (held, downloaded) =
        download(&server.get("SKILL.md"), &roots.quarantine, POLICY, CAP).expect("download");
    assert!(
        downloaded.path.is_file(),
        "the bytes landed in the quarantine"
    );
    assert!(
        downloaded.path.starts_with(&roots.quarantine),
        "the download never lands outside its quarantine"
    );
    assert_eq!(
        downloaded.sha256,
        sha256_hex(body),
        "the sha256 is over the downloaded bytes"
    );
    // The quarantine holds the bytes until the caller drops it.
    assert!(!roots.quarantine_empty());
    drop(held);
    assert!(roots.quarantine_empty(), "the quarantine sweeps on drop");
}

#[test]
fn a_non_2xx_download_is_refused() {
    let server = Server::new(|_, out| {
        let _ = out
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    let roots = Roots::new();
    let refusal = match download(&server.get("x.zip"), &roots.quarantine, POLICY, CAP) {
        Ok(_) => panic!("404 should have been refused"),
        Err(Refusal(m)) => m,
    };
    assert!(
        refusal.contains("404"),
        "the refusal names the status: {refusal}"
    );
    assert!(roots.quarantine_empty(), "nothing was left behind");
}

#[test]
fn a_redirect_off_https_is_refused() {
    // A redirect from loopback to any other `http` host is refused even
    // under the loopback-allowing test policy, and the refusal is the
    // policy's, not a network error's.
    let response = "HTTP/1.1 302 Found\r\nLocation: http://example.invalid/x.zip\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    let redirector = Server::new(move |_, out| {
        let _ = out.write_all(response.as_bytes());
    });
    let roots = Roots::new();
    let refusal = match download(&redirector.get("x.zip"), &roots.quarantine, POLICY, CAP) {
        Ok(_) => panic!("the off-https hop should have been refused"),
        Err(Refusal(m)) => m,
    };
    assert!(
        refusal.contains("example.invalid") && refusal.contains("http"),
        "the refusal names the hop's scheme and host: {refusal}"
    );
    assert!(roots.quarantine_empty());
}

#[test]
fn a_download_over_the_cap_is_refused() {
    let roots = Roots::new();
    let big = vec![b'x'; (CAP as usize) + 16];

    // A truthful Content-Length over the cap: refused before the body.
    let first = big.clone();
    let length = first.len();
    let server = Server::new(move |_, out| {
        let head =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
        let _ = out.write_all(head.as_bytes());
        let _ = out.write_all(&first);
    });
    let refusal = match download(&server.get("big.zip"), &roots.quarantine, POLICY, CAP) {
        Ok(_) => panic!("a download over the declared cap should be refused"),
        Err(Refusal(m)) => m,
    };
    assert!(
        refusal.contains("byte cap") || refusal.contains("bytes"),
        "the refusal names the cap: {refusal}"
    );
    assert!(
        roots.quarantine_empty(),
        "the download quarantine is gone afterwards"
    );
    drop(server);

    // No Content-Length: the streamed body is stopped mid-flight.
    let server = Server::new(move |_, out| {
        let _ = out.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        let _ = out.write_all(&big);
    });
    let refusal = match download(&server.get("big.zip"), &roots.quarantine, POLICY, CAP) {
        Ok(_) => panic!("a download over the undeclared cap should be refused"),
        Err(Refusal(m)) => m,
    };
    assert!(
        refusal.contains("cap"),
        "the refusal names the cap: {refusal}"
    );
    assert!(roots.quarantine_empty());
}

#[test]
fn an_http_url_is_refused_in_production_policy() {
    let server = Server::new(|_, out| {
        let _ = out.write_all(&ok_response("text/plain", b"never reached\n"));
    });
    let roots = Roots::new();
    let refusal = match download(
        &server.get("x.zip"),
        &roots.quarantine,
        super::UrlPolicy::HttpsOnly,
        CAP,
    ) {
        Ok(_) => panic!("http should be refused under the production policy"),
        Err(Refusal(m)) => m,
    };
    assert!(
        refusal.contains("https"),
        "the refusal names the scheme: {refusal}"
    );
    assert!(roots.quarantine_empty());
}

// pipeline ------------------------------------------------------------------

fn prepare_ok(
    roots: &Roots,
    source: &Source,
    name: Option<&str>,
) -> crate::skills::install::Prepared {
    use crate::skills::install::SourceOptions;
    match crate::skills::install::prepare_source(
        source,
        name,
        false,
        &roots.skills,
        &roots.quarantine,
        &SourceOptions::test(),
    ) {
        Ok(p) => p,
        Err(r) => panic!("install should succeed, refused: {r}"),
    }
}

fn skill_md_bytes(name: &str, body: &str) -> Vec<u8> {
    format!("---\nname: {name}\ndescription: A download test skill.\n---\n{body}\n").into_bytes()
}

#[test]
fn install_from_an_archive_url() {
    let body = zip_body();
    let server = Server::new(move |_, out| {
        let _ = out.write_all(&ok_response("application/zip", &body));
    });
    let roots = Roots::new();
    let source = Source::parse(&server.get("skill.zip")).expect("parse");
    assert!(
        matches!(source, Source::Download { .. }),
        "an archive URL is a download: {source:?}"
    );

    let prepared = prepare_ok(&roots, &source, None);
    assert_eq!(prepared.plan.name, "pdf");
    assert_eq!(prepared.plan.source_kind, "archive");
    assert_eq!(prepared.plan.source_spec, server.get("skill.zip"));
    assert_eq!(
        prepared.plan.sha256.as_deref().map(|s| s.len()),
        Some(64),
        "the plan carries the downloaded file's sha256"
    );
    assert_eq!(prepared.commit, None);
    drop(prepared);
    assert!(roots.quarantine_empty(), "the quarantine sweeps on drop");
}

#[test]
fn install_from_a_skill_md_url() {
    let body = skill_md_bytes("pdf", "one");
    let server = Server::new(move |_, out| {
        let _ = out.write_all(&ok_response("text/markdown", &body));
    });
    let roots = Roots::new();
    let source = Source::parse(&server.get("SKILL.md")).expect("parse");

    let prepared = prepare_ok(&roots, &source, None);
    assert_eq!(prepared.plan.name, "pdf");
    assert_eq!(prepared.plan.source_kind, "url");
    assert_eq!(prepared.plan.source_spec, server.get("SKILL.md"));
    assert_eq!(prepared.plan.files, vec!["SKILL.md"]);
    drop(prepared);
    assert!(roots.quarantine_empty());
}

#[test]
fn update_from_a_url_brings_the_new_content() {
    let roots = Roots::new();
    let first = skill_md_bytes("pdf", "one");
    let second = skill_md_bytes("pdf", "two");
    let counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let bodies = (
        std::sync::Arc::new(first.clone()),
        std::sync::Arc::new(second.clone()),
    );
    let counter2 = counter.clone();
    let server = Server::new(move |_, out| {
        let n = counter2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let body = if n == 0 {
            bodies.0.as_slice()
        } else {
            bodies.1.as_slice()
        };
        let _ = out.write_all(&ok_response("text/markdown", body));
    });
    let source = Source::parse(&server.get("SKILL.md")).expect("parse");

    let prepared = prepare_ok(&roots, &source, None);
    let first_sha256 = prepared.plan.sha256.clone().expect("sha256");
    let first_hash = prepared.plan.content_hash.clone();
    crate::skills::install::commit_install(prepared, &roots.skills).expect("commit");
    assert!(
        fs::read_to_string(roots.skills.join("pdf").join("SKILL.md"))
            .expect("SKILL.md")
            .contains("one"),
        "the first content is installed"
    );

    // Update: the same URL now serves different text.
    use crate::skills::install::update::prepare_update_with_transport;
    use crate::skills::install::{UpdateOutcome, commit_update};
    let outcome = prepare_update_with_transport(
        "pdf",
        None,
        false,
        &roots.skills,
        &roots.quarantine,
        &crate::skills::install::SourceOptions::test(),
    )
    .expect("update prepares");
    let prepared_update = match outcome {
        UpdateOutcome::Prepared(p) => p,
        UpdateOutcome::UpToDate(u) => panic!("expected a plan, got up to date: {u:?}"),
    };
    assert_ne!(
        prepared_update.update.plan.content_hash, first_hash,
        "the content hash changed"
    );
    commit_update(*prepared_update, &roots.skills).expect("commit");
    let text = fs::read_to_string(roots.skills.join("pdf").join("SKILL.md")).expect("SKILL.md");
    assert!(text.contains("two"), "the new text is installed: {text:?}");

    let (lock, diagnostics) = read_lock(&roots.skills);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let entry = lock.skills.get("pdf").expect("lock entry");
    let source = entry.source.as_ref().expect("lock source");
    assert_eq!(source.kind, LockSourceKind::Url);
    assert_eq!(source.spec, server.get("SKILL.md"));
    assert_ne!(sha256_hex(&first), sha256_hex(&second));
    assert_eq!(
        first_sha256,
        sha256_hex(&first),
        "the install recorded the first digest"
    );
    assert_eq!(
        entry.sha256.as_deref(),
        Some(sha256_hex(&second).as_str()),
        "the lock's sha256 is the second body's digest"
    );
}

#[test]
fn a_download_url_is_fetched_as_written() {
    // An `@` in a query is part of the URL, never a git ref.
    let spec = "https://example.invalid/x.zip?sig=a@b";
    match Source::parse(spec).expect("a signed archive url parses") {
        Source::Download { spec: s, url, .. } => {
            assert_eq!(s, spec);
            assert_eq!(url, spec, "the URL fetched is the spec as written");
        }
        other => panic!("expected a download, got {other:?}"),
    }
    // An `@ref` after a download's file name is refused, not cut off.
    for spec in [
        "https://example.invalid/x.zip@v1",
        "https://example.invalid/skills/pdf/SKILL.md@v1",
    ] {
        let reason = Source::parse(spec).expect_err(spec).0;
        assert!(reason.contains("@ref"), "{spec}: {reason}");
    }
    // Another scheme ending `.zip` is git, not an http download.
    assert!(matches!(
        Source::parse("ssh://example.invalid/o/r.zip").expect("ssh url"),
        Source::Git { .. }
    ));
}

/// 64 lowercase hex characters over `bytes` — what the pipeline itself
/// records, recomputed here to assert the download's digest.
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
