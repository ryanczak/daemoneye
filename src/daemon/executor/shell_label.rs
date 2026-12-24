//! The `user@host:sN` label the terminal approval panel is titled with: the
//! user the shell runs as, the host it runs on, and the shell the approved
//! run is pinned to. The pieces are pure except [`local_username`], whose
//! passwd lookup is the daemon's own user.

/// Split an ssh destination into `(user, host)`: the last `@` separates
/// them, a leading `ssh://` scheme and a trailing `:port` are stripped. A
/// target with no `@` has no user — `db01` is host `db01`, user `None`.
pub fn ssh_user_host(target: &str) -> (Option<String>, String) {
    let stripped = target.strip_prefix("ssh://").unwrap_or(target);
    let (user, rest) = match stripped.rsplit_once('@') {
        Some((u, h)) => (Some(u.to_string()), h),
        None => (None, stripped),
    };
    // A port colon lives after the last `@`, so the host half is what can
    // carry one; a bare user@ with nothing after it keeps `None` as the host.
    let (host, _port) = rest.split_once(':').unwrap_or((rest, ""));
    let host = if host.is_empty() {
        rest.to_string()
    } else {
        host.to_string()
    };
    (user, host)
}

/// The passwd name for the daemon's effective uid, through `libc`'s
/// `getpwuid_r`. Falls back to `$USER`, then to the numeric uid as a string.
pub fn local_username() -> String {
    let uid = crate::util::effective_uid();
    if let Some(name) = passwd_name(uid) {
        return name;
    }
    if let Ok(user) = std::env::var("USER")
        && !user.trim().is_empty()
    {
        return user;
    }
    uid.to_string()
}

/// The passwd name for `uid` through the reentrant `getpwuid_r`: the daemon
/// is multi-threaded, and `getpwuid`'s static buffer is not thread-safe.
/// `None` when there is no entry, or the name is empty or not UTF-8.
fn passwd_name(uid: libc::uid_t) -> Option<String> {
    let initial = passwd_buffer_start();
    passwd_name_from(uid, initial)
}

fn passwd_buffer_start() -> usize {
    // SAFETY: `sysconf` only reads a constant from libc; it takes no
    // pointers and cannot fail on this constant.
    let initial = unsafe { libc::sysconf(libc::_SC_GETPW_R_SIZE_MAX) };
    // sysconf gives the glibc-recommended start; it is -1 when it does not
    // know, so fall back to the same 16 KiB the fixed buffer used.
    if initial > 0 {
        initial as usize
    } else {
        16 * 1024
    }
}

fn passwd_name_from(uid: libc::uid_t, initial_len: usize) -> Option<String> {
    let mut attempts = 0u32;
    passwd_name_attempts(uid, initial_len, &mut attempts)
}

/// The ladder behind [`passwd_name_from`], with the `getpwuid_r` attempt
/// count observable so tests can pin that only a too-small buffer retries.
fn passwd_name_attempts(
    uid: libc::uid_t,
    initial_len: usize,
    attempts: &mut u32,
) -> Option<String> {
    const CAP: usize = 1024 * 1024;
    let mut len = initial_len.max(1);
    loop {
        *attempts += 1;
        match passwd_name_attempt(uid, len) {
            Attempt::Name(name) => return Some(name),
            Attempt::NoName => return None,
            // Only a too-small buffer is worth another attempt; at the cap
            // even that is hopeless.
            Attempt::TooSmall if len < CAP => len = (len * 2).min(CAP),
            Attempt::TooSmall => return None,
        }
    }
}

enum Attempt {
    TooSmall,
    NoName,
    Name(String),
}

fn passwd_name_attempt(uid: libc::uid_t, len: usize) -> Attempt {
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0u8; len];
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: every pointer is to a live local; `getpwuid_r` writes the
    // entry's strings into `buf`, which outlives the `CStr` read below, and
    // `result` is checked before `pw.pw_name` is read.
    let rc = unsafe {
        libc::getpwuid_r(
            uid,
            &mut pw,
            buf.as_mut_ptr().cast::<libc::c_char>(),
            buf.len(),
            &mut result,
        )
    };
    if rc == libc::ERANGE {
        return Attempt::TooSmall;
    }
    if rc != 0 || result.is_null() || pw.pw_name.is_null() {
        return Attempt::NoName;
    }
    let name = unsafe { std::ffi::CStr::from_ptr(pw.pw_name) };
    let Some(name) = name.to_str().ok().filter(|n| !n.is_empty()) else {
        return Attempt::NoName;
    };
    Attempt::Name(name.to_string())
}

/// The panel title from the label pieces: `user@host:sN`, `host:sN` without
/// a user, and `…:new` when no shell was picked.
pub fn shell_where_label(user: Option<&str>, host: &str, shell: Option<&str>) -> String {
    let who = match user {
        Some(u) if !u.is_empty() => format!("{u}@{host}"),
        _ => host.to_string(),
    };
    format!("{who}:{}", shell.unwrap_or("new"))
}

/// The `Named`-host label rule: the host part is the `[hosts.<name>]`
/// **key** — the name the user chose — while the user still comes from the
/// ssh destination, which is information the key does not convey. An
/// unconfigured name falls back to labelling by the bare name.
pub fn named_host_where_label(name: &str, ssh: &str, shell: Option<&str>) -> String {
    let (user, _) = ssh_user_host(ssh);
    shell_where_label(user.as_deref(), name, shell)
}

/// The sandbox shell's label: it reads like a remote host so a sandboxed
/// shell cannot be mistaken for a local one — `<user>@sbx-<place>:<shell>`,
/// e.g. `agent@sbx-dev:s20`, or `…:new` when no shell is picked. The user is
/// the profile's `user` key when it sets one, else `agent` (sbx's default
/// user); the place is the profile name the shell was opened from.
pub fn sandbox_where_label(user: Option<&str>, place: &str, shell: Option<&str>) -> String {
    let who = match user {
        Some(u) if !u.is_empty() => u.to_string(),
        _ => "agent".to_string(),
    };
    shell_where_label(Some(&who), &format!("sbx-{place}"), shell)
}

/// One shell's label, from its registry record and the running config: a
/// sandbox shell through [`sandbox_where_label`] (the place is the profile
/// name, or the sandbox's own name when no profile is known — a chat
/// sandbox `de-chat-*` reads as its `[sandbox] chat_profile`), a shell on
/// the daemon host through [`shell_where_label`], and a shell on a
/// configured host through [`named_host_where_label`]. Every caller labels
/// a shell through this.
pub fn shell_label_for(
    record_host: &crate::host::HostId,
    record_sandbox: Option<&str>,
    record_profile: Option<&str>,
    shell: Option<&str>,
) -> String {
    if let Some(sandbox) = record_sandbox {
        let cfg = crate::config::current().sandbox.clone();
        let place = record_profile.map(str::to_string).unwrap_or_else(|| {
            if sandbox.starts_with("de-chat-") {
                cfg.chat_profile.clone()
            } else {
                sandbox.to_string()
            }
        });
        return profile_sandbox_label(&cfg, &place, shell);
    }
    match record_host {
        crate::host::HostId::Local => shell_where_label(
            Some(&local_username()),
            &crate::daemon::utils::daemon_hostname(),
            shell,
        ),
        crate::host::HostId::Named(name) => {
            let ssh = crate::shell::host_entry_or_bare(name)
                .map(|entry| entry.ssh)
                .unwrap_or_else(|_| name.clone());
            named_host_where_label(name, &ssh, shell)
        }
    }
}

/// A sandbox shell's label for a profile: [`sandbox_where_label`] with the
/// user the profile `place` sets in `cfg` (none, or no such profile, reads
/// `agent`). The chat sandbox's `:new` labels and [`shell_label_for`] all
/// name their user through this, so a chat shell reads the same before and
/// after it exists.
pub fn profile_sandbox_label(
    cfg: &crate::config::SandboxConfig,
    place: &str,
    shell: Option<&str>,
) -> String {
    let user = cfg.profile.get(place).and_then(|p| p.user.as_deref());
    sandbox_where_label(user, place, shell)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_where_label_reads_like_a_host() {
        assert_eq!(
            sandbox_where_label(None, "dev", Some("s20")),
            "agent@sbx-dev:s20",
            "no user: sbx's default agent"
        );
        assert_eq!(
            sandbox_where_label(Some("dev"), "dev", Some("s20")),
            "dev@sbx-dev:s20",
            "the profile's user is named"
        );
        assert_eq!(
            sandbox_where_label(None, "dev", None),
            "agent@sbx-dev:new",
            "no shell picked yet: new"
        );
        assert_eq!(
            sandbox_where_label(Some(""), "dev", Some("s1")),
            "agent@sbx-dev:s1",
            "an empty user is no user"
        );
    }

    #[test]
    fn ssh_user_host_splits_the_target() {
        let (user, host) = ssh_user_host("matt@web01.lan");
        assert_eq!(user.as_deref(), Some("matt"), "a plain user@host splits");
        assert_eq!(host, "web01.lan");

        let (user, host) = ssh_user_host("db01");
        assert_eq!(user, None, "a bare name has no user: no `@`");
        assert_eq!(host, "db01");

        let (user, host) = ssh_user_host("ssh://matt@web01.lan:2222");
        assert_eq!(user.as_deref(), Some("matt"), "the scheme is stripped");
        assert_eq!(host, "web01.lan", "neither the port nor the scheme appears");
    }

    #[test]
    fn ssh_user_host_takes_the_last_at_sign() {
        // An user part that itself carries an `@` shape is still split at
        // the last one: the host is the tail.
        let (user, host) = ssh_user_host("matt+tag@web01.lan");
        assert_eq!(user.as_deref(), Some("matt+tag"));
        assert_eq!(host, "web01.lan");
    }

    #[test]
    fn ssh_user_host_keeps_a_bare_host_with_a_port() {
        let (user, host) = ssh_user_host("ssh://web01.lan:2222");
        assert_eq!(user, None);
        assert_eq!(host, "web01.lan", "a scheme-less user is still None");
    }

    #[test]
    fn shell_where_label_formats_each_case() {
        assert_eq!(
            shell_where_label(Some("matt"), "pinky", Some("s3")),
            "matt@pinky:s3"
        );
        assert_eq!(
            shell_where_label(None, "db01", Some("s4")),
            "db01:s4",
            "no user, no `@`"
        );
        assert_eq!(
            shell_where_label(Some("matt"), "pinky", None),
            "matt@pinky:new",
            "no shell picked reads `new`"
        );
    }

    #[test]
    fn a_tiny_passwd_buffer_still_finds_the_name() {
        let uid = crate::util::effective_uid();
        let tiny = passwd_name_from(uid, 8);
        let expected = passwd_name(uid);
        assert_eq!(
            tiny, expected,
            "an 8-byte initial buffer retried to the same name as the default"
        );
        assert!(
            tiny.is_some(),
            "the test process's own euid has a passwd name"
        );
    }

    #[test]
    fn a_missing_passwd_entry_is_looked_up_once() {
        // An 8-byte start cannot observe not-found on this host: glibc's
        // nss_files reports ERANGE for every lookup below a 102-byte floor,
        // missing uid or not (probed byte-by-byte, 2026-11-26). From 128 a
        // missing uid returns rc=2 on the first attempt, so exactly one
        // attempt is the honest assertion here.
        let mut attempts = 0u32;
        let result = passwd_name_attempts(4_000_000_000, 128, &mut attempts);
        assert_eq!(result, None, "uid 4000000000 has no passwd entry here");
        assert_eq!(
            attempts, 1,
            "a missing entry must end the lookup on its first attempt"
        );
    }

    #[test]
    fn local_username_is_a_plain_name() {
        let name = local_username();
        assert!(!name.is_empty(), "a username is never empty: {name:?}");
        assert!(
            !name.contains('@') && !name.contains(':') && !name.chars().any(char::is_whitespace),
            "the username is a plain name, got: {name:?}"
        );
    }

    #[test]
    fn named_host_label_uses_the_hosts_key() {
        assert_eq!(
            named_host_where_label("build01", "you@10.0.0.5", Some("s4")),
            "you@build01:s4",
            "the host part is the key, the user comes from the ssh destination"
        );
        assert_eq!(
            named_host_where_label("build01", "you@10.0.0.5", None),
            "you@build01:new",
            "no shell picked reads `new`"
        );
    }

    #[test]
    fn named_host_label_without_a_user() {
        assert_eq!(
            named_host_where_label("build01", "10.0.0.5", Some("s4")),
            "build01:s4",
            "no `@` in the destination means no user in the label"
        );
        assert_eq!(
            named_host_where_label("build01", "ssh://ops@10.0.0.5:2222", Some("s1")),
            "ops@build01:s1",
            "the scheme and port are stripped, the user kept"
        );
    }
}
