//! The `https` download (design § 4 step 1): one streamed GET through
//! `reqwest` on a current-thread tokio runtime, capped by
//! `[skills] max_download_bytes`, into a quarantine directory of its own.
//! Every redirect must be `https` too, a non-2xx status is a refusal, and
//! the whole download has a 60 s timeout. The bytes' sha256 is computed
//! over what actually landed.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use sha2::{Digest, Sha256};

use super::{Outcome, Refusal};

/// The whole download's bound: connect, redirects and body.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// How many redirects one download may follow.
const MAX_REDIRECTS: usize = 5;

/// Which schemes a download and its redirects may use. Production allows
/// `https` only; the only loopback-`http`-allowing value lives under
/// `#[cfg(test)]` so the tests can serve fixtures from a loopback server.
/// This is the URL-policy seam, modelled on [`super::FileTransport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UrlPolicy {
    #[cfg(test)]
    LoopbackHttpAllowed,
    HttpsOnly,
}

impl UrlPolicy {
    /// May this hop be fetched? The refusal names the hop's scheme and
    /// host. A loopback-allowing policy still refuses a redirect from
    /// loopback to any other `http` host.
    fn allows(self, url: &reqwest::Url) -> Result<(), String> {
        let scheme = url.scheme().to_string();
        let host = url.host_str().unwrap_or("(no host)").to_string();
        match self {
            UrlPolicy::HttpsOnly => {
                if scheme == "https" {
                    Ok(())
                } else {
                    Err(format!(
                        "the download may only use https, not {scheme}://{host}"
                    ))
                }
            }
            #[cfg(test)]
            UrlPolicy::LoopbackHttpAllowed => {
                let loopback = scheme == "http"
                    && matches!(url.host_str(), Some("127.0.0.1") | Some("localhost"));
                if scheme == "https" || loopback {
                    Ok(())
                } else {
                    Err(format!(
                        "the download may only use https (or loopback http in tests), not {scheme}://{host}"
                    ))
                }
            }
        }
    }

    /// The `reqwest` redirect policy this seam implies: at most five hops,
    /// each judged by [`UrlPolicy::allows`].
    fn redirect_policy(self) -> reqwest::redirect::Policy {
        reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS {
                return attempt.error(format!("more than {MAX_REDIRECTS} redirects"));
            }
            match self.allows(attempt.url()) {
                Ok(()) => attempt.follow(),
                Err(reason) => attempt.error(reason),
            }
        })
    }

    /// Build the `reqwest` client this policy implies: the redirect
    /// policy, the 60 s whole-download timeout, and the user agent. A
    /// production download honours the system proxy (`HTTPS_PROXY`,
    /// `NO_PROXY`) as `ai::http()` does; only the test policy, whose
    /// fixtures are on loopback, bypasses it.
    fn client(self) -> Outcome<reqwest::Client> {
        let builder = reqwest::Client::builder();
        #[cfg(test)]
        let builder = match self {
            UrlPolicy::LoopbackHttpAllowed => builder.no_proxy(),
            UrlPolicy::HttpsOnly => builder,
        };
        builder
            .redirect(self.redirect_policy())
            .timeout(DOWNLOAD_TIMEOUT)
            .user_agent(format!("daemoneye/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| Refusal(format!("the download client could not be built: {e}")))
    }
}

/// What one download produced: the file's path inside its quarantine
/// directory and the sha256 (lowercase hex) over the downloaded bytes.
#[derive(Debug)]
pub(crate) struct Downloaded {
    pub path: PathBuf,
    pub sha256: String,
}

/// Download `url` into a fresh directory under `quarantine_root`, under
/// the policy and the byte cap. The bytes are streamed to disk, so a
/// server that lies about (or omits) its `Content-Length` is still
/// stopped at the cap; a declared length over the cap is refused before
/// the body is read. The quarantine directory is the caller's to drop.
pub(crate) fn download(
    url: &str,
    quarantine_root: &Path,
    policy: UrlPolicy,
    max_bytes: u64,
) -> Outcome<(super::QuarantineDir, Downloaded)> {
    let parsed = reqwest::Url::parse(url).map_err(|e| {
        Refusal(format!(
            "{url:?} is not a URL the downloader understands: {e}"
        ))
    })?;
    if let Err(reason) = policy.allows(&parsed) {
        return Err(Refusal(reason));
    }
    let quarantine = super::QuarantineDir::take(quarantine_root).map_err(|e| {
        Refusal(format!(
            "the download directory could not be created under {}: {e}",
            quarantine_root.display()
        ))
    })?;
    let path = quarantine.path.join("download");
    let result = download_to(&path, url, policy, max_bytes);
    match result {
        Ok(sha256) => Ok((quarantine, Downloaded { path, sha256 })),
        Err(refusal) => Err(refusal),
    }
}

/// One GET, streamed to `path`, returning the sha256 over the bytes.
fn download_to(path: &Path, url: &str, policy: UrlPolicy, max_bytes: u64) -> Outcome<String> {
    let client = policy.client()?;
    // The CLI drives everything on a tokio runtime's worker threads, so
    // the download's own runtime must be built off that context: a worker
    // thread cannot `block_on`. A dedicated thread keeps the download's
    // blocking runtime off both the caller's thread and any async task.
    let path = path.to_path_buf();
    let url = url.to_string();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| Refusal(format!("the download runtime could not be built: {e}")))?;
        runtime.block_on(async {
            let response = client.get(&url).send().await.map_err(|e| {
                Refusal(format!(
                    "the download from {url:?} failed: {}",
                    crate::ai::filter::mask_sensitive(&scrub(&e))
                ))
            })?;
            let status = response.status();
            if !status.is_success() {
                return Err(Refusal(format!(
                    "the download from {url:?} got HTTP {status}"
                )));
            }
            if let Some(length) = response.content_length()
                && length > max_bytes
            {
                return Err(Refusal(format!(
                    "the download is {length} bytes, over the {max_bytes}-byte cap"
                )));
            }
            let mut file = std::fs::File::create(&path).map_err(|e| {
                Refusal(format!(
                    "the downloaded file {} could not be created: {e}",
                    path.display()
                ))
            })?;
            let mut hasher = Sha256::new();
            let mut total: u64 = 0;
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| {
                    Refusal(format!(
                        "the download from {url:?} failed mid-body: {}",
                        crate::ai::filter::mask_sensitive(&scrub(&e))
                    ))
                })?;
                total = total.saturating_add(chunk.len() as u64);
                if total > max_bytes {
                    return Err(Refusal(format!(
                        "the download passed the {max_bytes}-byte cap mid-body; it is refused"
                    )));
                }
                file.write_all(&chunk).map_err(|e| {
                    Refusal(format!(
                        "the downloaded file {} could not be written: {e}",
                        path.display()
                    ))
                })?;
                hasher.update(&chunk);
            }
            file.flush().map_err(|e| {
                Refusal(format!(
                    "the downloaded file {} could not be written: {e}",
                    path.display()
                ))
            })?;
            Ok(hasher
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect())
        })
    })
    .join()
    .map_err(|_| Refusal("the download thread panicked".to_string()))?
}

/// The reqwest error's message with its source chain — a redirect
/// refusal's reason lives there. reqwest's own text names the URL; the
/// refusal names the requested URL anyway, and the caller masks the
/// result, so a credential or token in a redirect hop is not shown.
fn scrub(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
#[path = "download_tests.rs"]
mod tests;
