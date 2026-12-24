//! `sbx_budget`'s tests: the meminfo parse, the budget arithmetic, the
//! refusal's wording, and the create/no-create verdicts. All pure.

use super::*;
use crate::config::ByteSize;

const MEMINFO: &str = "MemTotal:       27262976 kB\nMemFree:        1000000 kB\n";

#[test]
fn auto_is_half_the_host_memory() {
    let auto = crate::config::MaxMemory::Auto;
    let limits = ByteSize::from_bytes(1024 * 1024 * 1024);
    assert_eq!(
        budget_bytes(&auto, Some(MEMINFO), &limits),
        27262976 * 1024 / 2,
        "auto is half of MemTotal, in bytes"
    );
    assert_eq!(
        budget_bytes(&auto, None, &limits),
        4 * 1024 * 1024 * 1024,
        "no meminfo: auto is four times the limits memory"
    );
    assert_eq!(
        budget_bytes(&auto, Some("not a meminfo"), &limits),
        4 * 1024 * 1024 * 1024,
        "an unparseable meminfo reads the same fallback"
    );
    assert_eq!(
        budget_bytes(&auto, Some("MemTotal: 100 kB\n"), &limits),
        50 * 1024,
        "MemTotal's column is kibibytes"
    );
    let sized = crate::config::MaxMemory::Sized(8 * 1024 * 1024 * 1024);
    assert_eq!(
        budget_bytes(&sized, Some(MEMINFO), &limits),
        8 * 1024 * 1024 * 1024,
        "a sized key is its size whatever the meminfo says"
    );
    assert_eq!(
        budget_bytes(&sized, None, &limits),
        8 * 1024 * 1024 * 1024,
        "a sized key needs no meminfo"
    );
}

#[test]
fn max_memory_reads_auto_or_a_size() {
    let loads = |toml: &str| -> Result<crate::config::SandboxConfig, _> {
        toml::from_str::<crate::config::SandboxConfig>(toml)
    };
    let absent = loads("").expect("a config without the key");
    assert_eq!(absent.max_memory, crate::config::MaxMemory::Auto);
    let auto = loads("max_memory = \"auto\"\n").expect("auto loads");
    assert_eq!(auto.max_memory, crate::config::MaxMemory::Auto);
    let sized = loads("max_memory = \"8GiB\"\n").expect("8GiB loads");
    assert_eq!(
        sized.max_memory,
        crate::config::MaxMemory::Sized(8 * 1024 * 1024 * 1024)
    );
    let err = loads("max_memory = \"lots\"\n").expect_err("`lots` is a load error");
    let message = err.to_string();
    assert!(
        message.contains("auto") && message.contains("8GiB"),
        "the error names both accepted forms: {message}"
    );
}

#[test]
fn a_create_over_the_budget_is_refused() {
    let budget = 2 * 1024 * 1024 * 1024u64;
    let gib = 1024 * 1024 * 1024u64;
    // One 1 GiB sandbox running, a new 1 GiB create: an exact fit passes.
    check_budget(budget, &[("de-ghost-a".to_string(), gib)], gib)
        .expect("an exact fit is not over the budget");
    // Two 1 GiB sandboxes running: the new create would pass it.
    let running = vec![
        ("de-ghost-a".to_string(), gib),
        ("de-chat-b".to_string(), gib),
    ];
    let refusal = check_budget(budget, &running, gib).expect_err("over the budget");
    assert!(
        refusal.starts_with("sandbox unavailable:"),
        "the refusal is operator-facing: {refusal}"
    );
    assert!(
        refusal.contains("2GiB"),
        "the refusal names the budget: {refusal}"
    );
    assert!(
        refusal.contains("2GiB is full") && refusal.contains("2147483648 of the 2147483648"),
        "the refusal names the budget and the memory in use: {refusal}"
    );
    assert!(
        refusal.contains("de-ghost-a (1GiB)") && refusal.contains("de-chat-b (1GiB)"),
        "the refusal names both running sandboxes with their sizes: {refusal}"
    );
    assert!(
        refusal.contains("stop_sandbox"),
        "the refusal names the tool that frees memory: {refusal}"
    );
}

#[test]
fn a_cloud_create_is_not_counted() {
    let cfg: crate::config::SandboxConfig =
        toml::from_str("max_memory = \"0B\"\n").expect("a zero budget");
    let cloud_profile: crate::config::SandboxProfile =
        toml::from_str("cloud = { size = \"included\" }\n").expect("a cloud profile");
    assert!(
        create_refusal(&cfg, "de-cloud-x", &cloud_profile, Some(MEMINFO), &[]).is_none(),
        "a cloud profile is never refused by the budget"
    );
    let local: crate::config::SandboxProfile = toml::from_str("").expect("a local profile");
    assert!(
        create_refusal(&cfg, "de-cloud-x", &local, Some(MEMINFO), &[]).is_none(),
        "a `de-cloud-` name is never refused by the budget"
    );
    assert!(
        create_refusal(&cfg, "de-ghost-x", &local, Some(MEMINFO), &[]).is_some(),
        "a local create against a zero budget is refused"
    );
}

#[test]
fn create_memory_takes_the_profile_over_the_limits() {
    let limits = ByteSize::from_bytes(1024 * 1024 * 1024);
    let plain: crate::config::SandboxProfile = toml::from_str("").expect("a plain profile");
    assert_eq!(create_memory(&limits, &plain), limits.get());
    let profiled: crate::config::SandboxProfile =
        toml::from_str("memory = \"2GiB\"\n").expect("a profiled profile");
    assert_eq!(create_memory(&limits, &profiled), 2 * 1024 * 1024 * 1024);
}

#[test]
fn the_refusal_names_the_budget_once() {
    let budget = 2 * 1024 * 1024 * 1024u64;
    let gib = 1024 * 1024 * 1024u64;
    let running = vec![("de-ghost-a".to_string(), gib)];
    let refusal = check_budget(budget, &running, 2 * gib).expect_err("over the budget");
    assert_eq!(
        refusal.matches("sandbox unavailable:").count(),
        1,
        "the prefix appears once, so a caller's wrap cannot double it: {refusal}"
    );
    assert!(
        refusal.matches("[sandbox] max_memory").count() == 1,
        "the budget is named once: {refusal}"
    );
    assert!(
        refusal.contains("list_sandboxes"),
        "the refusal names the tool that shows what is running: {refusal}"
    );
}
