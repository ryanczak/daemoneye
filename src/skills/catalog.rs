//! The `## Available Skills` catalog (M47 phase 03b, design § 5): the
//! one-line-per-skill block the chat's first-turn prompt carries, kept
//! within `[skills] catalog_bytes` bytes.
//!
//! [`render_block`] is the pure renderer: it takes the per-skill facts and
//! the byte budget and produces the block. [`catalog_block`] scans
//! `skills_dir()` with the real host probe and renders;
//! [`compaction_block`] adds the active-skills line for the compacted
//! session head.

use crate::config::{SkillsConfig, skills_dir};

/// The header and the instruction line, ending in a newline.
const HEADER: &str = "## Available Skills\nActivate one with activate_skill when a task fits it.\n";
/// The never-below floor for the description cap, in characters.
const MIN_DESCRIPTION_CAP: usize = 60;
/// The `…` that marks a shortened description — 3 bytes in UTF-8.
const ELLIPSIS: &str = "…";

/// One skill's catalog facts, already extracted from a scan entry: the
/// name is the directory name, the readiness list is what the host probe
/// reported missing.
pub struct CatalogEntry {
    pub name: String,
    pub description: String,
    pub when_to_use: Option<String>,
    pub missing: Vec<String>,
}

/// Collapse every run of whitespace to one space, so a multi-line
/// description or `when_to_use` never puts a newline in a block line.
fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cut `s` to at most `cap` characters on a char boundary, appending `…`
/// when it was cut. `s` is already whitespace-collapsed by the caller.
fn shorten(s: &str, cap: usize) -> String {
    if s.chars().count() <= cap {
        return s.to_string();
    }
    let kept: String = s.chars().take(cap.saturating_sub(1)).collect();
    format!("{kept}{ELLIPSIS}")
}

impl CatalogEntry {
    /// The `- name — description[ When to use: …][ (needs: a, b)]` line at
    /// the given description cap (`None` = no shortening).
    fn line(&self, description_cap: Option<usize>) -> String {
        let mut text = collapse(&self.description);
        if let Some(w) = &self.when_to_use {
            text.push_str(" When to use: ");
            text.push_str(&collapse(w));
        }
        if let Some(cap) = description_cap {
            text = shorten(&text, cap);
        }
        let mut line = format!("- {} — {}", self.name, text);
        if !self.missing.is_empty() {
            line.push_str(&format!(" (needs: {})", self.missing.join(", ")));
        }
        line
    }
}

/// Render the block from `entries` in the given order, fitting it within
/// `budget` bytes (header and overflow line included):
///
/// 1. The full block when it fits.
/// 2. Otherwise every description (with its `When to use:` part) longer
///    than a common cap C is cut to C characters plus `…`; C is the
///    largest value that fits, never below 60.
/// 3. If it still does not fit at C = 60, skills are dropped from the end
///    until it fits, with a final `(+N more — list_skills)` line.
/// 4. If not even the header plus that line fits, the empty string.
pub fn render_block(entries: &[CatalogEntry], budget: usize) -> String {
    if entries.is_empty() || budget < HEADER.len() {
        return String::new();
    }
    let render = |kept: &[&CatalogEntry], cap: Option<usize>, extra: usize| -> String {
        let mut out = String::from(HEADER);
        for e in kept {
            out.push_str(&e.line(cap));
            out.push('\n');
        }
        if extra > 0 {
            out.push_str(&format!("(+{extra} more — list_skills)\n"));
        }
        out
    };

    // Step 1: the full block.
    let all: Vec<&CatalogEntry> = entries.iter().collect();
    let full = render(&all, None, 0);
    if full.len() <= budget {
        return full;
    }

    // The char length of each entry's description (with its When to use
    // part), used to bound the cap search.
    let text_chars = |e: &CatalogEntry| {
        let mut n = collapse(&e.description).chars().count();
        if let Some(w) = &e.when_to_use {
            n += " When to use: ".chars().count() + collapse(w).chars().count();
        }
        n
    };
    let max_chars = entries.iter().map(text_chars).max().unwrap_or(0);

    // Step 2: find the largest cap ≥ 60 whose block fits. The block's byte
    // length is **not** monotone in the cap — a text exactly C chars long
    // is not cut at all while one a char longer loses chars but gains the
    // 3-byte `…` — so the search is a descending scan from the longest
    // text's own length (where nothing is cut) down to the floor. The 03b
    // reviewer's probe (descriptions a char over the cap next to one much
    // longer, at a tight budget) fits at a larger cap and drops a skill at
    // the floor; a binary search can land on the smaller cap and never see
    // the larger one.
    let mut best: Option<String> = None;
    for cap in (MIN_DESCRIPTION_CAP..=max_chars.max(MIN_DESCRIPTION_CAP)).rev() {
        let block = render(&all, Some(cap), 0);
        if block.len() <= budget {
            best = Some(block);
            break;
        }
    }
    if let Some(block) = best {
        return block;
    }

    // Step 3: keep C = 60 and drop skills from the end, one at a time,
    // until the block fits — or the empty string when even the header plus
    // the all-dropped overflow line does not fit.
    let cap60: Vec<String> = all
        .iter()
        .map(|e| e.line(Some(MIN_DESCRIPTION_CAP)))
        .collect();
    for extra in 1..=all.len() {
        let kept_count = all.len() - extra;
        let mut out = String::from(HEADER);
        for line in cap60.iter().take(kept_count) {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str(&format!("(+{extra} more — list_skills)\n"));
        if out.len() <= budget {
            return out;
        }
    }
    String::new()
}

/// The catalog block for the installed skills: scan `skills_dir()`, keep
/// the entries that are valid and `model_invocable`, in the scan's order,
/// with `requirements.missing(RealHost)` as the `needs:` list. `only`
/// narrows the block to those skill names, in that order — a ghost passes
/// the skills its runbook or agent named, the chat path passes `None` for
/// everything. A name in `only` that is not installed, valid and
/// model-invocable is left out. The empty string when skills are disabled
/// or nothing is listable.
pub fn catalog_block(config: &SkillsConfig, only: Option<&[String]>) -> String {
    if !config.enabled {
        return String::new();
    }
    let scan = crate::skills::store::scan(&skills_dir());
    let entries: Vec<CatalogEntry> = scan
        .entries
        .iter()
        .filter(|e| e.is_valid())
        .filter(|e| e.skill.as_ref().is_some_and(|s| s.model_invocable))
        .filter(|e| only.is_none_or(|names| names.contains(&e.name)))
        .filter_map(|e| {
            let skill = e.skill.as_ref()?;
            Some(CatalogEntry {
                name: e.name.clone(),
                description: skill.description.clone(),
                when_to_use: skill.when_to_use.clone(),
                missing: skill
                    .requirements
                    .missing(&crate::skills::readiness::RealHost)
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
            })
        })
        .collect();
    render_block(&entries, config.catalog_bytes.get() as usize)
}

/// The compaction head's skills block: the catalog followed, when the
/// session had activated skills, by the line that names them so the model
/// can activate them again. The empty string when skills are disabled.
pub fn compaction_block(config: &SkillsConfig, active: &[String]) -> String {
    if !config.enabled {
        return String::new();
    }
    let mut block = catalog_block(config, None);
    if !active.is_empty() {
        if !block.is_empty() {
            block.push('\n');
        }
        block.push_str(&format!(
            "Skills activated earlier in this session (their instructions may have \
             been compacted away — call activate_skill again to reload one): {}",
            active.join(", ")
        ));
    }
    block
}
