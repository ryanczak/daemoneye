//! Readiness tests: the missing-items check against an injected probe.

use crate::skills::readiness::{HostProbe, Missing, Requirements};

/// A fake host: the OS and the set of binaries and variables it has.
struct FakeHost {
    os: &'static str,
    bins: Vec<&'static str>,
    env: Vec<&'static str>,
}

impl HostProbe for FakeHost {
    fn on_path(&self, bin: &str) -> bool {
        self.bins.contains(&bin)
    }
    fn env_set(&self, name: &str) -> bool {
        self.env.contains(&name)
    }
    fn os(&self) -> &'static str {
        self.os
    }
}

fn linux_with(bins: &[&'static str], env: &[&'static str]) -> FakeHost {
    FakeHost {
        os: "linux",
        bins: bins.to_vec(),
        env: env.to_vec(),
    }
}

#[test]
fn readiness_reports_missing_os_bins_and_env() {
    let req = Requirements {
        os: vec!["macos".to_string()],
        bins: vec!["jq".to_string()],
        any_bins: vec![vec!["rg".to_string(), "ag".to_string()]],
        env: vec!["GEMINI_API_KEY".to_string()],
    };
    let host = linux_with(&["jq"], &[]);
    let missing = req.missing(&host);
    assert_eq!(
        missing,
        vec![
            Missing::Os("macos".to_string()),
            Missing::AnyBins(vec!["rg".to_string(), "ag".to_string()]),
            Missing::Env("GEMINI_API_KEY".to_string()),
        ]
    );
    assert_eq!(
        missing.iter().map(|m| m.to_string()).collect::<Vec<_>>(),
        vec![
            "os: macos".to_string(),
            "any of: rg, ag".to_string(),
            "env: GEMINI_API_KEY".to_string(),
        ]
    );
}

#[test]
fn any_bins_is_satisfied_by_one() {
    let req = Requirements {
        any_bins: vec![vec!["rg".to_string(), "ag".to_string()]],
        ..Requirements::default()
    };
    let host = linux_with(&["ag"], &[]);
    assert!(req.missing(&host).is_empty());
    assert!(req.satisfied_by(&host));
}

#[test]
fn nothing_required_is_ready() {
    let host = linux_with(&[], &[]);
    assert!(Requirements::default().satisfied_by(&host));
    assert!(Requirements::default().missing(&host).is_empty());
}

#[test]
fn a_matching_os_and_every_bin_and_env_is_ready() {
    let req = Requirements {
        os: vec!["linux".to_string()],
        bins: vec!["jq".to_string()],
        env: vec!["KEY".to_string()],
        ..Requirements::default()
    };
    let host = linux_with(&["jq"], &["KEY"]);
    assert!(req.satisfied_by(&host));
    assert!(req.missing(&host).is_empty());
}

#[test]
fn a_missing_bin_is_named() {
    let req = Requirements {
        bins: vec!["jq".to_string()],
        ..Requirements::default()
    };
    let host = linux_with(&[], &[]);
    assert_eq!(req.missing(&host), vec![Missing::Bin("jq".to_string())]);
}
