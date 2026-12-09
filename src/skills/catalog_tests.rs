//! Tests for `src/skills/catalog.rs`: the pure renderer and its byte
//! budget (no HOME needed), plus `catalog_block`'s disabled short-circuit
//! (which reads `skills_dir()`, so it takes `crate::test_home()`).

use super::catalog::{CatalogEntry, compaction_block, render_block};

fn entry(name: &str, description: &str) -> CatalogEntry {
    CatalogEntry {
        name: name.to_string(),
        description: description.to_string(),
        when_to_use: None,
        missing: Vec::new(),
    }
}

const BUDGET: usize = 4096;

// The pure renderer --------------------------------------------------------

#[test]
fn catalog_lists_model_invocable_skills_by_name() {
    let entries = vec![entry("pdf", "Read PDFs."), entry("jq", "Query JSON.")];
    let block = render_block(&entries, BUDGET);
    assert!(
        block.starts_with("## Available Skills\n"),
        "the header leads: {block}"
    );
    assert!(
        block.contains("Activate one with activate_skill when a task fits it.\n"),
        "the instruction line follows the header: {block}"
    );
    assert!(block.contains("- pdf — Read PDFs."), "{block}");
    assert!(block.contains("- jq — Query JSON."), "{block}");
    assert!(
        block.find("- pdf") < block.find("- jq"),
        "the caller's order is kept (the scan is sorted by directory name): {block}"
    );
    assert!(
        block.ends_with('\n'),
        "the block ends with a blank line (one empty last line): {block:?}"
    );
}

#[test]
fn catalog_leaves_out_model_disabled_and_invalid_skills() {
    // `catalog_block` filters the scan to valid, `model_invocable`
    // entries; the renderer only ever sees what the caller passes. This
    // pins the scan-backed filter end to end, under a temp HOME.
    let (_guard, _dir) = crate::test_home();
    let skills = crate::config::skills_dir();
    let write = |name: &str, frontmatter: &str| {
        let dir = skills.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SKILL.md"),
            format!("---\n{frontmatter}\n---\nbody\n"),
        )
        .unwrap();
    };
    write("good", "name: good\ndescription: Fine.");
    write(
        "hidden",
        "name: hidden\ndescription: Hidden.\ndisable-model-invocation: true",
    );
    // An invalid entry: no closing fence.
    let bad = skills.join("bad");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(bad.join("SKILL.md"), "no frontmatter at all").unwrap();

    let config = crate::config::SkillsConfig::default();
    let block = super::catalog::catalog_block(&config, None);
    assert!(block.contains("- good — Fine."), "{block}");
    assert!(
        !block.contains("hidden"),
        "model-disabled is left out: {block}"
    );
    assert!(!block.contains("- bad"), "invalid is left out: {block}");
}

#[test]
fn catalog_appends_when_to_use_and_needs() {
    let mut e = entry("pdf", "Read PDFs.");
    e.when_to_use = Some("When a PDF must be read.".to_string());
    e.missing = vec!["bin: pdftotext".to_string(), "env: PDF_KEY".to_string()];
    let block = render_block(&[e], BUDGET);
    assert!(
        block.contains(
            "- pdf — Read PDFs. When to use: When a PDF must be read. \
             (needs: bin: pdftotext, env: PDF_KEY)"
        ),
        "{block}"
    );
}

#[test]
fn catalog_collapses_multi_line_descriptions() {
    let mut e = entry("pdf", "Read PDFs.\n\n  Including   scanned ones.");
    e.when_to_use = Some("When\n a\tPDF\narrives.".to_string());
    let block = render_block(&[e], BUDGET);
    assert!(
        block.contains("Read PDFs. Including scanned ones. When to use: When a PDF arrives."),
        "{block}"
    );
    for line in block.lines() {
        assert!(!line.contains('\r'), "no stray carriage returns: {line:?}");
    }
}

#[test]
fn catalog_shortens_descriptions_before_dropping_skills() {
    // Five skills whose description (with When to use) is over 200 chars.
    let long = format!("{}{}", "d".repeat(210), " When to use: use it.");
    let entries: Vec<CatalogEntry> = (0..5)
        .map(|i| {
            let mut e = entry(&format!("skill{i}"), &long);
            e.when_to_use = None;
            e
        })
        .collect();
    let full = render_block(&entries, BUDGET);
    let full_len = full.len();
    let cap60 = render_block(&entries, 1); // forces the C = 60 path
    // A budget between the full length and the C = 60 length.
    let budget = (full_len + cap60.len()) / 2;
    assert!(
        budget > cap60.len() && budget < full_len,
        "the test needs a mid-point budget: full {full_len}, c60 {}, budget {budget}",
        cap60.len()
    );
    let block = render_block(&entries, budget);
    for i in 0..5 {
        assert!(
            block.contains(&format!("- skill{i} — ")),
            "every skill is still listed: {block}"
        );
    }
    assert!(
        block.lines().any(|l| l.ends_with('…')),
        "at least one line ends in …: {block}"
    );
}

#[test]
fn catalog_drops_skills_past_the_budget_with_a_count() {
    let entries: Vec<CatalogEntry> = (0..5)
        .map(|i| entry(&format!("skill{i}"), &"x".repeat(120)))
        .collect();
    // A budget that fits only two C=60 lines plus the overflow line: the
    // header (74 bytes) + 2 × 76-byte lines + the 26-byte overflow line.
    let budget = 74 + 2 * 76 + 26;
    let block = render_block(&entries, budget);
    assert!(
        block.contains("(+3 more — list_skills)"),
        "the overflow line names the dropped count and the tool: {block}"
    );
    assert!(block.contains("- skill0 — "), "{block}");
    assert!(block.contains("- skill1 — "), "{block}");
    assert!(!block.contains("- skill2 — "), "{block}");
    assert!(block.len() <= budget, "{block}");
}

#[test]
fn catalog_lists_every_skill_when_a_larger_cap_fits() {
    // The 03b reviewer's probe. The block's byte length f(C) is not
    // monotone in the description cap C: a text exactly C chars long is not
    // cut, while one a char longer loses a char but gains the 3-byte `…`.
    // Here f(60) = 436, f(61) = 433, f(62) = 434, f(63) = 435, then one more
    // byte per step. At budget 433 the only fitting cap is 61; a binary
    // search over C steps from 62 (over) straight to 60 (over) and drops a
    // skill. The search must find C = 61.
    let entries: Vec<CatalogEntry> = (0..4)
        .map(|i| entry(&format!("s{i}"), &"d".repeat(61)))
        .chain(std::iter::once(entry("long", &"L".repeat(300))))
        .collect();
    let block = render_block(&entries, 433);
    for name in ["s0", "s1", "s2", "s3", "long"] {
        assert!(
            block.contains(&format!("- {name} — ")),
            "{name} must be listed: {block:?}"
        );
    }
    assert!(
        !block.contains("more"),
        "no skill is dropped, so no overflow line: {block:?}"
    );
    assert!(
        block.len() <= 433,
        "the block is {} bytes, over the 433-byte budget: {block:?}",
        block.len()
    );
}

#[test]
fn catalog_uses_the_largest_cap_that_fits() {
    // Many caps fit one 300-char description under this budget; the search
    // must pick the largest, not the floor (an ascending scan picks 60).
    let entries = vec![entry("long", &"L".repeat(300))];
    let full = render_block(&entries, usize::MAX);
    let budget = full.len() - 20;
    let block = render_block(&entries, budget);
    assert!(block.len() <= budget, "{} > {budget}", block.len());
    assert!(
        block.len() + 3 >= budget,
        "the largest fitting cap leaves at most a `…`'s bytes unused: {} of {budget}",
        block.len()
    );
    assert!(block.contains(&"L".repeat(270)), "{block:?}");
}

#[test]
fn catalog_overflow_line_names_list_skills() {
    let entries: Vec<CatalogEntry> = (0..3)
        .map(|i| entry(&format!("skill{i}"), &"x".repeat(120)))
        .collect();
    let block = render_block(&entries, 74 + 76 + 26);
    assert!(
        block.contains("(+2 more — list_skills)"),
        "the overflow line names the tool to run for the full list: {block}"
    );
}

#[test]
fn catalog_never_exceeds_the_budget() {
    let entries: Vec<CatalogEntry> = (0..6)
        .map(|i| {
            let mut e = entry(
                &format!("skill{i}"),
                &format!("{}{}", "y".repeat(230), " tail {i}"),
            );
            e.when_to_use = Some("When it is needed for the task at hand.".to_string());
            e
        })
        .collect();
    let full = render_block(&entries, BUDGET);
    for budget in 0..=full.len() {
        let block = render_block(&entries, budget);
        assert!(
            block.len() <= budget,
            "budget {budget}: block is {} bytes: {block:?}",
            block.len()
        );
        if !block.is_empty() {
            assert!(
                block.starts_with("## Available Skills"),
                "budget {budget}: {block:?}"
            );
        }
    }
}

#[test]
fn catalog_is_empty_with_no_skills() {
    assert_eq!(render_block(&[], BUDGET), "");
}

#[test]
fn catalog_block_is_empty_when_skills_are_disabled() {
    let (_guard, _dir) = crate::test_home();
    let config = crate::config::SkillsConfig {
        enabled: false,
        ..Default::default()
    };
    assert_eq!(super::catalog::catalog_block(&config, None), "");
    assert_eq!(compaction_block(&config, &["pdf".to_string()]), "");
}

#[test]
fn catalog_filter_lists_only_the_named_skills() {
    let (_guard, _dir) = crate::test_home();
    let skills = crate::config::skills_dir();
    for name in ["pdf", "jq", "pdf-hidden"] {
        let dir = skills.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let extra = if name == "pdf-hidden" {
            "disable-model-invocation: true\n"
        } else {
            ""
        };
        std::fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: The {name} skill.\n{extra}---\nbody\n"),
        )
        .unwrap();
    }
    let config = crate::config::SkillsConfig::default();

    // The named skills only, in the caller's scan order.
    let block =
        super::catalog::catalog_block(&config, Some(&["jq".to_string(), "pdf".to_string()]));
    assert!(block.contains("- pdf — The pdf skill."), "{block}");
    assert!(block.contains("- jq — The jq skill."), "{block}");
    assert!(!block.contains("pdf-hidden"), "{block}");

    // A name that is not installed, valid and model-invocable is left out.
    let block = super::catalog::catalog_block(
        &config,
        Some(&[
            "nosuch".to_string(),
            "pdf-hidden".to_string(),
            "pdf".to_string(),
        ]),
    );
    assert!(block.contains("- pdf — The pdf skill."), "{block}");
    assert!(!block.contains("nosuch"), "{block}");
    assert!(
        !block.contains("pdf-hidden"),
        "model-invocability still applies: {block}"
    );

    // An empty list is none, not everything.
    let block = super::catalog::catalog_block(&config, Some(&[]));
    assert_eq!(block, "", "an empty ghost skill list shows no catalog");

    // `None` stays the full chat catalog.
    let everything = super::catalog::catalog_block(&config, None);
    assert!(everything.contains("- pdf — "), "{everything}");
    assert!(everything.contains("- jq — "), "{everything}");
    assert!(
        !everything.contains("pdf-hidden"),
        "the chat catalog is unchanged: {everything}"
    );
}

#[test]
fn compaction_block_names_the_active_skills() {
    let (_guard, _dir) = crate::test_home();
    let skills = crate::config::skills_dir();
    for name in ["pdf", "jq"] {
        let dir = skills.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: The {name} skill.\n---\nbody\n"),
        )
        .unwrap();
    }
    let config = crate::config::SkillsConfig::default();
    let catalog = super::catalog::catalog_block(&config, None);

    let block = super::catalog::compaction_block(&config, &["pdf".to_string(), "run".to_string()]);
    assert!(
        block.starts_with(catalog.trim_end_matches('\n')),
        "the compaction block starts with the catalog: {block}"
    );
    assert!(
        block.contains(
            "Skills activated earlier in this session (their instructions may have \
             been compacted away — call activate_skill again to reload one): pdf, run"
        ),
        "{block}"
    );
    // Without active skills it is just the catalog.
    assert_eq!(super::catalog::compaction_block(&config, &[]), catalog);
}
