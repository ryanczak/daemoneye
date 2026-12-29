//! The doctor `factory` row (M54 09): whether each role has a model with a key.
//! It makes no call; `daemoneye factory check` does.

use super::{Check, binary_present};
use crate::config::{Config, FactoryConfig};
use crate::daemon::factory::role_runner::probe::roles_present;

/// What the row is about.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FactoryForCheck {
    /// Whether `[factory]` says anything.
    pub configured: bool,
    /// Each role, and its model or what is missing.
    pub roles: Vec<(String, Result<String, String>)>,
}

impl FactoryForCheck {
    pub(super) fn of(config: &Config) -> Self {
        FactoryForCheck {
            configured: config.factory != FactoryConfig::default(),
            roles: roles_present(config, binary_present("rexymcp")),
        }
    }
}

/// Never a FAIL: most who run DaemonEye have no factory.
pub(super) fn factory_check(facts: &FactoryForCheck) -> Check {
    let missing: Vec<String> = facts
        .roles
        .iter()
        .filter_map(|(role, found)| Some(format!("{role}: {}", found.as_ref().err()?)))
        .collect();
    if facts.roles.is_empty() || (!facts.configured && !missing.is_empty()) {
        return Check::ok("factory", "not set up");
    }
    if !missing.is_empty() {
        return Check::warn(
            "factory",
            missing.join("; "),
            "set what is missing, then run `daemoneye factory check` (a key that only the \
             daemon's environment has is not seen here)",
        );
    }
    let models = facts.roles.iter().filter_map(|(role, found)| {
        let model = found.as_ref().ok()?;
        Some(format!("{role} {model}"))
    });
    Check::ok("factory", models.collect::<Vec<_>>().join(", "))
}

#[cfg(test)]
mod tests {
    use super::super::Level;
    use super::*;

    fn facts(configured: bool, reviewer: Result<&str, &str>) -> FactoryForCheck {
        let own = |found: Result<&str, &str>| found.map(String::from).map_err(String::from);
        FactoryForCheck {
            configured,
            roles: vec![
                ("architect".to_string(), own(Ok("opus"))),
                ("reviewer".to_string(), own(reviewer)),
            ],
        }
    }

    #[test]
    fn doctor_factory_names_the_models_or_what_is_missing() {
        let row = factory_check(&facts(false, Ok("openai")));
        assert_eq!(
            (row.level, row.detail.as_str()),
            (Level::Ok, "architect opus, reviewer openai")
        );
        let row = factory_check(&facts(true, Err("it has no API key")));
        assert_eq!(
            (row.level, row.detail.as_str()),
            (Level::Warn, "reviewer: it has no API key")
        );
        assert!(row.fix.is_some_and(|fix| fix.contains("factory check")));
    }

    #[test]
    fn doctor_factory_knows_whether_there_is_a_factory() {
        let (_guard, _home) = crate::test_home();
        assert!(!FactoryForCheck::of(&Config::default()).configured);
        let mut config = Config::default();
        config.factory.roles.executor_model = Some("glm".into());
        assert!(FactoryForCheck::of(&config).configured);
    }

    #[test]
    fn doctor_factory_leaves_those_without_a_factory_alone() {
        for facts in [facts(false, Err("no key")), FactoryForCheck::default()] {
            let row = factory_check(&facts);
            assert_eq!((row.level, row.detail.as_str()), (Level::Ok, "not set up"));
        }
    }
}
