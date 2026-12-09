//! The skills' rows in the artifact index (M47 phase 11): the incremental
//! updates the install, update, write and remove commits make. The full
//! rebuild is `memory::index::reconcile`'s `rebuild_artifacts`.

use std::path::Path;

/// The index covers the configured skills directory only: a commit into any
/// other directory (a test's temp tree) leaves the index alone, so it never
/// reaches the `HOME`-derived `memory.db` of a directory it does not mirror.
fn is_indexed_dir(skills_dir: &Path) -> bool {
    skills_dir == crate::config::skills_dir()
}

/// Best-effort incremental re-index of one skill: the artifact-corpus row
/// is replaced with the `SKILL.md` as it now stands, or dropped when the
/// skill is no longer valid. A
/// failure logs a warning and never fails the caller, as for runbooks.
pub(crate) fn reindex_skill(skills_dir: &Path, name: &str) {
    if !is_indexed_dir(skills_dir) {
        return;
    }
    let scan = crate::skills::store::scan(skills_dir);
    let Some(entry) = scan.entry(name) else {
        return;
    };
    // An invalid skill is left out of the index, as the rebuild leaves it
    // out: a write that breaks its `SKILL.md` drops the stale row.
    let skill = match &entry.skill {
        Some(skill) if entry.is_valid() => skill,
        _ => {
            unindex_skill(skills_dir, name);
            return;
        }
    };
    let Ok(body) = std::fs::read_to_string(entry.path.join("SKILL.md"))
        .or_else(|_| std::fs::read_to_string(entry.path.join("skill.md")))
    else {
        return;
    };
    if let Err(e) = crate::memory::index::index_artifact("skill", name, &skill.description, &body) {
        log::warn!("skill index update failed for '{name}': {e:#}");
    }
}

/// Best-effort removal of one skill's artifact-corpus row, after `remove`.
pub(crate) fn unindex_skill(skills_dir: &Path, name: &str) {
    if !is_indexed_dir(skills_dir) {
        return;
    }
    if let Err(e) = crate::memory::index::remove_artifact("skill", name) {
        log::warn!("skill index removal failed for '{name}': {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::reindex_skill;

    fn skill_rows(name: &str) -> i64 {
        let conn = crate::memory::index::open_index().expect("index");
        conn.query_row(
            "SELECT count(*) FROM artifacts WHERE kind = 'skill' AND name = ?1",
            (name,),
            |r| r.get(0),
        )
        .expect("count")
    }

    #[test]
    fn reindex_drops_a_skill_that_is_no_longer_valid() {
        let (_guard, _home) = crate::test_home();
        let skills = crate::config::skills_dir();
        let dir = skills.join("fragile");
        std::fs::create_dir_all(&dir).expect("skill dir");
        std::fs::write(
            dir.join("SKILL.md"),
            "---\nname: fragile\ndescription: Breaks later.\n---\nbody\n",
        )
        .expect("SKILL.md");
        reindex_skill(&skills, "fragile");
        assert_eq!(skill_rows("fragile"), 1, "the valid skill is indexed");

        std::fs::write(dir.join("SKILL.md"), "no frontmatter here\n").expect("break it");
        reindex_skill(&skills, "fragile");
        assert_eq!(
            skill_rows("fragile"),
            0,
            "an invalid skill leaves the index"
        );
    }

    #[test]
    fn reindex_leaves_the_index_alone_outside_the_configured_directory() {
        let (_guard, _home) = crate::test_home();
        let elsewhere = tempfile::tempdir().expect("tempdir");
        let dir = elsewhere.path().join("stray");
        std::fs::create_dir_all(&dir).expect("skill dir");
        std::fs::write(
            dir.join("SKILL.md"),
            "---\nname: stray\ndescription: Not installed here.\n---\nbody\n",
        )
        .expect("SKILL.md");
        reindex_skill(elsewhere.path(), "stray");
        assert_eq!(
            skill_rows("stray"),
            0,
            "only the configured directory is indexed"
        );
    }
}
