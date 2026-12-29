//! The doctor `status bar glyphs` row, split out of `doctor.rs` to keep the
//! file under the M31 hygiene cap.

use super::{Check, DoctorInputs};

/// The dialect the status bar speaks and a one-line sample of its glyphs, so
/// the user sees what their terminal does with the set before they rely on
/// it. Always an `Ok` row: a dialect choice is a preference, not a problem.
pub(super) fn glyphs_check(inputs: &DoctorInputs) -> Check {
    Check::ok("status bar glyphs", inputs.glyphs.clone())
}

/// The dialect name and its glyph sample, `name · sample`, with the locale
/// rule applied — the same set the chat bar would speak in this environment.
pub(super) fn glyph_report_line() -> String {
    let utf8 = crate::cli::status_bar::locale_is_utf8(
        std::env::var("LANG").ok().as_deref(),
        std::env::var("LC_ALL").ok().as_deref(),
        std::env::var("LC_CTYPE").ok().as_deref(),
    );
    let configured = crate::config::Config::load()
        .ok()
        .map_or(&crate::cli::status_glyphs::EMOJI, |cfg| {
            cfg.chat.glyph_set()
        });
    let set = crate::cli::status_bar::glyph_set_for_locale(configured, utf8);
    let forced = if utf8 {
        String::new()
    } else {
        " (locale is not UTF-8 — ASCII forced)".to_string()
    };
    format!(
        "{}{forced} · {}",
        crate::cli::status_bar::glyph_set_name(set),
        crate::cli::status_glyphs::glyph_sample(set)
    )
}
