//! The `top --once` escaping test (M36 phase-09, finding S9): an Activity
//! row's model-authored `cmd` with a raw OSC 52 sequence must not survive
//! the page's `--once` text + `escape_controls` as raw ESC/BEL bytes.
//!
//! The text is built the way `run_top`'s `--once` builds it: the page at
//! width 100, `height: None`, each row's spans joined, no ANSI.

use crate::cli::commands::top::page::page;
use crate::cli::commands::top_tui::tests::{activity_row, snapshot_with};
use crate::cli::render::escape_controls;
use std::time::Instant;

/// The OSC 52 string a model-authored `cmd` carries (finding S9).
const OSC52: &str = "ls \x1b]52;c;aGk=\x07";

#[test]
fn terminal_restore_once_activity_row() {
    let snapshot = snapshot_with(
        vec![],
        vec![activity_row("09:00:01", "command_approval", OSC52)],
    );
    let palette = crate::cli::palette::Palette::for_depth(crate::cli::palette::ColorDepth::Ansi16);
    let rows = page(
        &snapshot,
        "",
        &crate::cli::status_glyphs::EMOJI,
        &palette,
        Instant::now(),
        snapshot.taken_at.timestamp().max(0) as u64,
        100,
        None,
    );
    let frame = rows
        .iter()
        .map(|row| {
            row.line
                .spans
                .iter()
                .map(|s| s.content.clone())
                .collect::<String>()
        })
        .collect::<Vec<String>>()
        .join("\n");
    let escaped = escape_controls(&frame);
    assert!(
        !escaped.bytes().any(|b| b == 0x1b || b == 0x07),
        "no raw ESC or BEL byte in the --once frame: {escaped:?}"
    );
    assert!(
        escaped.contains("ls "),
        "the command head is still shown: {escaped:?}"
    );
    assert!(
        escaped.starts_with("daemoneye"),
        "the page opens with the header: {escaped:?}"
    );
}
