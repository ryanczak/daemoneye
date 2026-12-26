use anyhow::Result;
use std::process::Command;

/// Query the current width of a pane in columns.
pub(crate) fn query_pane_width(pane_id: &str) -> Result<usize> {
    let output = crate::process::bounded_output(Command::new("tmux").args([
        "display-message",
        "-t",
        pane_id,
        "-p",
        "#{pane_width}",
    ]))?;
    if !output.status.success() {
        anyhow::bail!("Failed to query pane width for '{}'", pane_id);
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<usize>()
        .map_err(|e| anyhow::anyhow!("Could not parse pane width: {}", e))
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
pub(crate) fn session_name_from_tmux_env(tmux_env: Option<&str>) -> Option<String> {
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
pub(crate) fn current_session_name() -> Option<String> {
    session_name_from_tmux_env(std::env::var("TMUX").ok().as_deref())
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
pub(crate) fn client_supports_rgb() -> bool {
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

/// Whether the chat runs inside tmux with Ctrl-B as a prefix key, found once
/// at chat start by [`probe_ctrl_b_prefix`] (M53 05a). Unprobed reads false.
static CTRL_B_IS_PREFIX: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Probe once whether tmux takes Ctrl-B as its `prefix` or `prefix2`; the
/// running line's hand-off hint then names the double press that tmux's
/// default `send-prefix` binding passes through. Outside tmux, or on any
/// failure, false.
pub(crate) fn probe_ctrl_b_prefix(inside_tmux: bool) {
    let taken = inside_tmux
        && ["prefix", "prefix2"].iter().any(|opt| {
            crate::process::bounded_output(Command::new("tmux").args(["show-options", "-gv", opt]))
                .ok()
                .filter(|o| o.status.success())
                .is_some_and(|o| is_ctrl_b(&String::from_utf8_lossy(&o.stdout)))
        });
    let _ = CTRL_B_IS_PREFIX.set(taken);
}

/// What [`probe_ctrl_b_prefix`] found; false before it ran.
pub(crate) fn ctrl_b_is_prefix() -> bool {
    CTRL_B_IS_PREFIX.get().copied().unwrap_or(false)
}

/// Is a tmux key option's value Ctrl-B? tmux prints it as `C-b`. Pure.
fn is_ctrl_b(value: &str) -> bool {
    matches!(value.trim(), "C-b" | "^B")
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

/// Set the pane-local `allow-passthrough` option, or unset it when `on` is
/// `false`. `socket` targets a private server (tests); `None` uses the
/// ambient one. A pane value shadows the window's and the global's, so this
/// touches exactly one pane and leaves both other scopes untouched — the
/// chat client's emit side turns passthrough on for its own pane for its
/// lifetime and unsets it at exit (M36 phase 21c). Returns whether the call
/// succeeded; a failure is advisory, not fatal, for the caller.
pub(crate) fn set_pane_passthrough(pane: &str, socket: Option<&std::path::Path>, on: bool) -> bool {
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
pub(crate) fn unset_pane_passthrough(pane: &str, socket: Option<&std::path::Path>) -> bool {
    set_pane_passthrough(pane, socket, false)
}

/// The argv the client's emit side passes for its two pane-option calls,
/// without the `tmux` binary: the start call `set -p -t <pane>
/// allow-passthrough on` and the exit call `set -pu -t <pane>
/// allow-passthrough`. `None` when `$TMUX_PANE` is absent — no call at all.
/// Pure, so the argv shape is pinned without a tmux server (M36 phase 21c).
pub(crate) fn pane_option_argv(pane: Option<&str>) -> (Vec<String>, Vec<String>) {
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

/// Wait until the chat client's tmux session has an attached client, polling
/// every 500 ms. Outside tmux (`tmux_session` is `None`) this returns at once.
pub(crate) async fn wait_for_tmux_attachment(tmux_session: Option<&str>) {
    if tmux_session.is_none() {
        return;
    }
    loop {
        let attached = crate::process::bounded_output(std::process::Command::new("tmux").args([
            "display-message",
            "-p",
            "#{session_attached}",
        ]))
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(1);
        if attached > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

/// Load `text` into a tmux buffer, and into the system clipboard where the
/// terminal supports it (`-w` uses OSC 52; tmux >= 3.2).
pub(crate) fn tmux_load_buffer(text: &str) -> anyhow::Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new("tmux")
        .args(["load-buffer", "-w", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or_else(|| anyhow::anyhow!("tmux load-buffer: no stdin"))?
        .write_all(text.as_bytes())?;
    let status = child.wait()?;
    if !status.success() {
        anyhow::bail!("tmux load-buffer exited with {status}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live-close finding 7: tmux prints a Ctrl-B key option as `C-b`; any
    /// other key is not Ctrl-B.
    #[test]
    fn a_ctrl_b_prefix_is_recognised() {
        assert!(is_ctrl_b("C-b\n"));
        assert!(is_ctrl_b("^B"));
        assert!(!is_ctrl_b("C-a\n"));
        assert!(!is_ctrl_b("None\n"));
        assert!(!is_ctrl_b(""));
    }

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
