use anyhow::Result;
use std::collections::HashMap;
use std::process::Command;

/// Fetch the tmux session environment and return high-signal variables.
///
/// Only variables on the allowlist are returned.  Values are passed back
/// as-is; callers should run them through `mask_sensitive` before sending to
/// the AI.  Lines prefixed with `-` (unset variables) are skipped.
pub fn session_environment(session: &str) -> Result<HashMap<String, String>> {
    const ALLOWLIST: &[&str] = &[
        // Cloud / infra
        "AWS_PROFILE",
        "AWS_DEFAULT_REGION",
        "AWS_REGION",
        "KUBECONFIG",
        "KUBE_CONTEXT",
        "KUBECTL_CONTEXT",
        "VAULT_ADDR",
        "DOCKER_HOST",
        "DOCKER_CONTEXT",
        // App environment tier
        "ENVIRONMENT",
        "APP_ENV",
        "NODE_ENV",
        "RAILS_ENV",
        "RACK_ENV",
        // Language runtimes
        "VIRTUAL_ENV",
        "CONDA_DEFAULT_ENV",
        "GOPATH",
        "GOENV",
        "JAVA_HOME",
        // Locale
        "LANG",
        "LC_ALL",
    ];

    let output = crate::process::bounded_output(Command::new("tmux").args([
        "show-environment",
        "-t",
        session,
    ]))?;

    // Not a hard error if unavailable (e.g. session not found).
    if !output.status.success() {
        return Ok(HashMap::new());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut env = HashMap::new();
    for line in stdout.lines() {
        if line.starts_with('-') {
            continue; // variable unset in this session
        }
        if let Some(eq) = line.find('=') {
            let key = &line[..eq];
            let val = &line[eq + 1..];
            if ALLOWLIST.contains(&key) {
                env.insert(key.to_string(), val.to_string());
            }
        }
    }
    Ok(env)
}

/// Get the active pane ID in `#{pane_id}` format (e.g. `%5`).
pub fn get_active_pane(session_name: &str) -> Result<String> {
    let output = crate::process::bounded_output(Command::new("tmux").args([
        "display-message",
        "-t",
        session_name,
        "-p",
        "#{pane_id}",
    ]))?;

    if !output.status.success() {
        anyhow::bail!("Failed to get active pane for session '{}'", session_name);
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// The client-side "am I in tmux / which session" decision, gated on the
/// `$TMUX` environment value rather than on a tmux binary or server.
///
/// `None` / empty means the caller is not inside tmux: no session name is
/// resolved and the caller must make no tmux call at all. Inside tmux the
/// value is always `path,session,window` (or a bare session name on exotic
/// setups), and the session is read with one `display-message -p '#S'`.
///
/// Pure over its parameter, so a test can drive it without touching the real
/// environment. [`current_session_name`] is the caller-side entry point that
/// reads `$TMUX` and delegates here.
pub fn session_name_from_tmux_env(tmux_env: Option<&str>) -> Option<String> {
    let value = tmux_env?;
    if value.is_empty() {
        return None;
    }
    let out =
        crate::process::bounded_output(Command::new("tmux").args(["display-message", "-p", "#S"]))
            .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

/// Return the name of the current tmux session, or `None` if not inside tmux.
///
/// Gated on `$TMUX`: outside tmux this returns `None` without touching the
/// tmux server, even when one is running — `display-message` outside tmux
/// would name *some other* session, which is not this client's session.
pub fn current_session_name() -> Option<String> {
    session_name_from_tmux_env(std::env::var("TMUX").ok().as_deref())
}

/// Query the dimensions of the terminal client currently attached to `session`.
///
/// Returns `(width, height)` in columns × rows.  Returns `(0, 0)` when no
/// client is attached or when tmux is unavailable — callers should treat
/// `(0, 0)` as "unknown" and skip viewport-sensitive formatting.
pub fn client_dimensions(session_name: &str) -> (u16, u16) {
    let out = crate::process::bounded_output(Command::new("tmux").args([
        "display-message",
        "-t",
        session_name,
        "-p",
        "#{client_width}\t#{client_height}",
    ]));
    let out = match out {
        Ok(o) if o.status.success() => o,
        _ => return (0, 0),
    };
    let s = String::from_utf8_lossy(&out.stdout);
    let s = s.trim();
    let mut parts = s.splitn(2, '\t');
    let w = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let h = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    (w, h)
}

/// Whether the attached tmux client can receive 24-bit color escapes.
///
/// tmux only passes `38;2;R;G;B` SGR sequences through to the outer terminal
/// when it believes that terminal supports them; otherwise it drops or
/// approximates them, which renders as monotone text. That belief comes from
/// three places, checked in order:
///
/// 1. the client's declared feature list (tmux ≥ 3.2 `client_termfeatures`,
///    containing `RGB` — set by the `terminal-features` option matching);
/// 2. the client terminal's terminfo entry (`Tc` / `RGB` flags or the
///    `setrgbf`/`setrgbb` strings) — this is how e.g. `xterm-ghostty` or
///    `xterm-direct` get truecolor, and it is **not** reflected in
///    `client_termfeatures`, so it must be probed separately via `infocmp -x`;
/// 3. an explicit user grant in the `terminal-features` /
///    `terminal-overrides` server options (e.g. the classic
///    `set -ga terminal-overrides ',*:Tc'`).
///
/// On any failure or on an older tmux report `false` so callers fall back to
/// 256-color output, which tmux always handles (reducing further for the
/// client if needed).
pub fn client_supports_rgb() -> bool {
    let features = crate::process::bounded_output(Command::new("tmux").args([
        "display-message",
        "-p",
        "#{client_termfeatures}\t#{client_termname}",
    ]));
    let mut termname = String::new();
    if let Ok(out) = features
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        let s = s.trim();
        let (feats, name) = s.split_once('\t').unwrap_or((s, ""));
        if termfeatures_have_rgb(feats) {
            return true;
        }
        termname = name.trim().to_string();
    }

    if !termname.is_empty()
        && let Ok(out) =
            crate::process::bounded_output(Command::new("infocmp").args(infocmp_args(&termname)))
        && out.status.success()
        && terminfo_advertises_rgb(&String::from_utf8_lossy(&out.stdout))
    {
        return true;
    }

    for opt in ["terminal-features", "terminal-overrides"] {
        let out =
            crate::process::bounded_output(Command::new("tmux").args(["show-options", "-gv", opt]));
        if let Ok(o) = out
            && o.status.success()
        {
            let v = String::from_utf8_lossy(&o.stdout);
            if v.contains("Tc") || v.contains("RGB") {
                return true;
            }
        }
    }
    false
}

/// Does a tmux `client_termfeatures` list (comma-separated) include `RGB`?
fn termfeatures_have_rgb(features: &str) -> bool {
    features
        .split(',')
        .any(|f| f.trim().eq_ignore_ascii_case("RGB"))
}

/// The `infocmp` argv for a terminfo probe: `-x`, then the termname. The
/// `--` ends the option list, so a termname that starts with `-` (it comes
/// from the tmux client) is read as a terminal type, not as an option.
fn infocmp_args(termname: &str) -> [&str; 3] {
    ["-x", "--", termname]
}

/// Does an `infocmp -x` dump advertise truecolor? Matches the `Tc` / `RGB`
/// boolean flags and the `setrgbf` / `setrgbb` capability strings as whole
/// comma-separated capability tokens, not substrings.
fn terminfo_advertises_rgb(infocmp_output: &str) -> bool {
    infocmp_output.split([',', '\n']).map(str::trim).any(|cap| {
        cap == "Tc" || cap == "RGB" || cap.starts_with("setrgbf") || cap.starts_with("setrgbb")
    })
}

/// Return `true` if a tmux session with this name currently exists.
pub fn session_exists(name: &str) -> bool {
    crate::process::bounded_output(Command::new("tmux").args(["has-session", "-t", name]))
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Set the pane-local `allow-passthrough` option, or unset it when `on` is
/// `false`. `socket` targets a private server (tests); `None` uses the
/// ambient one. A pane value shadows the window's and the global's, so this
/// touches exactly one pane and leaves both other scopes untouched — the
/// chat client's emit side turns passthrough on for its own pane for its
/// lifetime and unsets it at exit (M36 phase 21c). Returns whether the call
/// succeeded; a failure is advisory, not fatal, for the caller.
pub fn set_pane_passthrough(pane: &str, socket: Option<&std::path::Path>, on: bool) -> bool {
    let (start, exit) = pane_option_argv(Some(pane));
    let mut cmd = Command::new("tmux");
    if let Some(sock) = socket {
        cmd.arg("-S").arg(sock);
    }
    cmd.args(if on { &start } else { &exit });
    crate::process::bounded_output(&mut cmd)
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Unset the pane-local `allow-passthrough` option: the exit call. A pane
/// value that is not set stays not set; the window's and the global value
/// are never touched. See [`set_pane_passthrough`].
pub fn unset_pane_passthrough(pane: &str, socket: Option<&std::path::Path>) -> bool {
    set_pane_passthrough(pane, socket, false)
}

/// The argv the client's emit side passes for its two pane-option calls,
/// without the `tmux` binary: the start call `set -p -t <pane>
/// allow-passthrough on` and the exit call `set -pu -t <pane>
/// allow-passthrough`. `None` when `$TMUX_PANE` is absent — no call at all.
/// Pure, so the argv shape is pinned without a tmux server (M36 phase 21c).
pub fn pane_option_argv(pane: Option<&str>) -> (Vec<String>, Vec<String>) {
    let Some(pane) = pane else {
        return (Vec::new(), Vec::new());
    };
    (
        vec![
            "set".into(),
            "-p".into(),
            "-t".into(),
            pane.into(),
            "allow-passthrough".into(),
            "on".into(),
        ],
        vec![
            "set".into(),
            "-pu".into(),
            "-t".into(),
            pane.into(),
            "allow-passthrough".into(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The client's session resolver is the `$TMUX` gate: absent or empty is
    /// "not in tmux" and must return `None` without a tmux call. The tmux
    /// server this test host may be running is invisible to the gate, which is
    /// the point — `display-message` outside tmux would name *some other*
    /// session and the client would describe panes the user is not in.
    #[test]
    fn tmux_session_requires_the_tmux_env() {
        assert_eq!(
            session_name_from_tmux_env(None),
            None,
            "no $TMUX at all — never in tmux, no tmux call"
        );
        assert_eq!(
            session_name_from_tmux_env(Some("")),
            None,
            "an empty $TMUX is as good as absent — no tmux call"
        );
        // A present value resolves to a session name. When this test host has
        // no tmux binary the subprocess fails and the result is `None`, which
        // the assertion still accepts: the gate itself is what's pinned here.
        if let Ok(out) = crate::process::bounded_output(Command::new("tmux").args([
            "display-message",
            "-p",
            "#S",
        ])) {
            let expected = String::from_utf8_lossy(&out.stdout).trim().to_string();
            assert_eq!(
                session_name_from_tmux_env(Some("/tmp/tmux-0/default,0,0")),
                if expected.is_empty() {
                    None
                } else {
                    Some(expected)
                },
                "a present $TMUX resolves the session the server reports"
            );
        }
    }

    /// The `--` before the termname ends infocmp's option list, so a
    /// client-reported termname starting with `-` cannot read as an option.
    #[test]
    fn infocmp_args_end_options_before_the_termname() {
        assert_eq!(infocmp_args("-V"), ["-x", "--", "-V"]);
        assert_eq!(
            infocmp_args("xterm-256color"),
            ["-x", "--", "xterm-256color"]
        );
    }

    #[test]
    fn termfeatures_rgb_token_matches() {
        assert!(termfeatures_have_rgb("256,RGB,clipboard"));
        assert!(termfeatures_have_rgb("bpaste, rgb ,title"));
        // ghostty's real feature list has no RGB token
        assert!(!termfeatures_have_rgb(
            "bpaste,ccolour,clipboard,cstyle,focus,title"
        ));
        assert!(!termfeatures_have_rgb(""));
    }

    #[test]
    fn terminfo_rgb_caps_match_as_tokens() {
        // xterm-ghostty style: extended Tc flag + setrgbf/setrgbb strings
        assert!(terminfo_advertises_rgb(
            "\tcolors#256, cols#80,\n\tTc, fullkbd,\n\tsetrgbf=\\E[38:2:%p1%d:%p2%d:%p3%dm,"
        ));
        assert!(terminfo_advertises_rgb("\tRGB, colors#0x1000000,"));
        // plain xterm advertises nothing truecolor; "smcup" must not
        // substring-match anything
        assert!(!terminfo_advertises_rgb(
            "\tcolors#8, cols#80,\n\tsmcup=\\E[?1049h, rmcup=\\E[?1049l,"
        ));
    }
}
