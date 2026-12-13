//! The `Request::ScheduleSetSandbox` handler (M48 06c): change one script
//! job's sandbox under the same rule as the `update_schedule` tool.

use crate::config::Config;
use crate::daemon::executor::schedule::plan_sandbox_change;
use crate::daemon::utils::send_response_split;
use crate::events::log_event;
use crate::ipc::Response;
use crate::scheduler::ScheduleStore;
use anyhow::Result;

pub(crate) fn set_sandbox_reply(
    store: &ScheduleStore,
    job_id: &str,
    sandbox: &str,
    config: &Config,
) -> Response {
    let Some(job) = store.list().into_iter().find(|j| j.id == job_id) else {
        return Response::Error(format!("Job {} not found", job_id));
    };
    let new_sandbox = match plan_sandbox_change(&job, sandbox, config) {
        Ok(s) => s,
        Err(msg) => return Response::Error(msg),
    };
    match store.set_sandbox(job_id, new_sandbox.clone()) {
        Ok(true) => {
            log_event(
                "schedule_updated",
                serde_json::json!({
                    "job_id": job_id,
                    "old": job.sandbox.as_str(),
                    "new": new_sandbox.as_str(),
                    "via": "cli",
                }),
            );
            Response::Ok
        }
        Ok(false) => Response::Error(format!("Job {} not found", job_id)),
        Err(e) => Response::Error(format!("Failed to update job: {}", e)),
    }
}

pub(super) async fn handle_schedule_set_sandbox<W>(
    tx: &mut W,
    state: &crate::daemon::state::DaemonState,
    job_id: &str,
    sandbox: &str,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let config = crate::config::current();
    let reply = set_sandbox_reply(&state.schedules, job_id, sandbox, &config);
    send_response_split(tx, reply).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::scheduler::{ActionOn, JobSandbox, ScheduleKind, ScheduledJob};

    fn script_job(name: &str) -> ScheduledJob {
        ScheduledJob::new(
            name.to_string(),
            ScheduleKind::Once {
                at: chrono::Utc::now(),
            },
            ActionOn::Script("backup.sh".to_string()),
            None,
        )
    }

    fn sandbox_enabled_config() -> Config {
        toml::from_str("[sandbox]\nenabled = true\n[sandbox.profile.ci]\n").expect("config")
    }

    fn stored_sandbox(store: &ScheduleStore, id: &str) -> JobSandbox {
        store
            .list()
            .into_iter()
            .find(|j| j.id == id)
            .expect("job still present")
            .sandbox
    }

    #[test]
    fn set_sandbox_reply_changes_the_job() {
        let (_guard, _dir) = crate::test_home();
        let store = ScheduleStore::new_empty();
        let id = store.add(script_job("nightly")).expect("add");
        let config = sandbox_enabled_config();
        let reply = set_sandbox_reply(&store, &id, "host", &config);
        assert!(matches!(reply, Response::Ok), "expected Ok, got {reply:?}");
        assert_eq!(
            stored_sandbox(&store, &id),
            JobSandbox::Host,
            "the stored sandbox changed to host"
        );
    }

    #[test]
    fn set_sandbox_reply_refuses_an_unknown_job() {
        let (_guard, _dir) = crate::test_home();
        let store = ScheduleStore::new_empty();
        let id = store.add(script_job("nightly")).expect("add");
        let before = stored_sandbox(&store, &id);
        let config = sandbox_enabled_config();
        let reply = set_sandbox_reply(&store, "no-such-id", "host", &config);
        let Response::Error(text) = reply else {
            panic!("expected Error, got {reply:?}")
        };
        assert_eq!(text, "Job no-such-id not found");
        assert_eq!(
            stored_sandbox(&store, &id),
            before,
            "an unknown id leaves the other jobs alone"
        );
    }

    #[test]
    fn set_sandbox_reply_refuses_a_non_script_job() {
        let (_guard, _dir) = crate::test_home();
        let store = ScheduleStore::new_empty();
        let mut job = script_job("ping");
        job.action = ActionOn::Alert;
        let id = store.add(job).expect("add");
        let before = stored_sandbox(&store, &id);
        let config = sandbox_enabled_config();
        let reply = set_sandbox_reply(&store, &id, "host", &config);
        let Response::Error(_) = reply else {
            panic!("expected Error, got {reply:?}")
        };
        assert_eq!(
            stored_sandbox(&store, &id),
            before,
            "a refused job keeps its sandbox"
        );
    }

    #[test]
    fn set_sandbox_reply_refuses_an_unknown_profile() {
        let (_guard, _dir) = crate::test_home();
        let store = ScheduleStore::new_empty();
        let id = store.add(script_job("nightly")).expect("add");
        let before = stored_sandbox(&store, &id);
        let config = sandbox_enabled_config();
        let reply = set_sandbox_reply(&store, &id, "nosuchprofile", &config);
        let Response::Error(text) = reply else {
            panic!("expected Error, got {reply:?}")
        };
        assert!(
            text.contains("nosuchprofile"),
            "the refusal names the unknown profile: {text}"
        );
        assert_eq!(
            stored_sandbox(&store, &id),
            before,
            "a refused job keeps its sandbox"
        );
    }

    #[test]
    fn set_sandbox_reply_refuses_a_ghost_job() {
        let (_guard, _dir) = crate::test_home();
        let store = ScheduleStore::new_empty();
        let mut job = script_job("watchdog");
        job.action = ActionOn::Ghost {
            runbook: "nightwatch".to_string(),
        };
        let id = store.add(job).expect("add");
        let before = stored_sandbox(&store, &id);
        let config = sandbox_enabled_config();
        let reply = set_sandbox_reply(&store, &id, "host", &config);
        let Response::Error(text) = reply else {
            panic!("expected Error, got {reply:?}")
        };
        assert!(
            text.contains("not a script job"),
            "the refusal says the job is not a script: {text}"
        );
        assert_eq!(
            stored_sandbox(&store, &id),
            before,
            "a refused job keeps its sandbox"
        );
    }

    #[test]
    fn set_sandbox_reply_refuses_an_unchanged_value() {
        let (_guard, _dir) = crate::test_home();
        let store = ScheduleStore::new_empty();
        let id = store.add(script_job("nightly")).expect("add");
        store.set_sandbox(&id, JobSandbox::Host).expect("seed host");
        let config = sandbox_enabled_config();
        let reply = set_sandbox_reply(&store, &id, "host", &config);
        let Response::Error(text) = reply else {
            panic!("expected Error, got {reply:?}")
        };
        assert!(
            text.contains("already runs with sandbox 'host'"),
            "the refusal says the value is already set: {text}"
        );
        assert_eq!(
            stored_sandbox(&store, &id),
            JobSandbox::Host,
            "a refused job keeps its sandbox"
        );
    }
}
