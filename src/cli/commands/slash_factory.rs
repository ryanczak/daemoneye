//! The `/factory` slash command (M54 06c): the parse, then one `Factory*`
//! request through the same pieces `daemoneye factory` uses.

use super::*;
use crate::cli::commands::factory_overview::render_overview;
use crate::cli::commands::factory_run::{Front, answer_word, project_or_repo};

/// What a `/factory …` line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FactoryAction {
    /// A bare `/factory`, or `/factory <project>`: every project, or the runs
    /// of one. A run's id does as well.
    Status(Option<String>),
    /// `/factory answer <project> <word> [note words…]`.
    Answer {
        run: String,
        word: String,
        note: Option<String>,
    },
    /// `/factory stop <project>`.
    Stop(String),
    /// `/factory check [project]`.
    Check(Option<String>),
    /// `/factory start <project> <milestone>`, or `--goal <text>` for the
    /// milestone.
    Start {
        repo: String,
        milestone: String,
        goal: Option<String>,
    },
}

/// Parse a `/factory` line's arguments. `None` is a usage error.
pub(crate) fn factory_action(rest: &str) -> Option<FactoryAction> {
    let rest = rest.trim();
    let (head, tail) = match rest.split_once(char::is_whitespace) {
        Some((h, t)) => (h, t.trim()),
        None => (rest, ""),
    };
    match head {
        "" => Some(FactoryAction::Status(None)),
        "check" => Some(FactoryAction::Check(
            (!tail.is_empty()).then(|| tail.to_string()),
        )),
        "answer" => {
            let (run, tail) = tail.split_once(char::is_whitespace)?;
            let (run, tail) = (run.trim(), tail.trim());
            let (word, note) = match tail.split_once(char::is_whitespace) {
                Some((w, n)) => {
                    let n = n.trim();
                    (w, (!n.is_empty()).then(|| n.to_string()))
                }
                None => (tail, None),
            };
            if run.is_empty() || word.is_empty() {
                return None;
            }
            Some(FactoryAction::Answer {
                run: run.to_string(),
                word: word.to_string(),
                note,
            })
        }
        "stop" => (!tail.is_empty()).then(|| FactoryAction::Stop(tail.to_string())),
        "start" => {
            let (repo, milestone) = tail.split_once(char::is_whitespace)?;
            let (repo, milestone) = (repo.trim(), milestone.trim());
            if repo.is_empty() || milestone.is_empty() {
                return None;
            }
            let (milestone, goal) = match milestone.strip_prefix("--goal") {
                None => (milestone, None),
                Some(goal) => {
                    // Quotes are no part of it: a person types them by habit.
                    let text = goal.trim();
                    let inner = text.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
                    let text = inner.unwrap_or(text).trim();
                    if text.is_empty() || !goal.starts_with(char::is_whitespace) {
                        return None;
                    }
                    ("", Some(text.to_string()))
                }
            };
            Some(FactoryAction::Start {
                repo: repo.to_string(),
                milestone: milestone.to_string(),
                goal,
            })
        }
        run => match tail.is_empty() {
            // One word is a project or a run; anything longer that is not a known
            // subcommand is a usage error.
            true => Some(FactoryAction::Status(Some(run.to_string()))),
            false => None,
        },
    }
}

/// `/factory [args]`.
pub(crate) async fn cmd_factory(ctx: SlashCtx<'_>, rest: &str) {
    let action = match factory_action(rest) {
        Some(action) => action,
        None => {
            note(
                ctx.renderer,
                &crate::slash_commands::usage(row(Command::Factory)),
            );
            return;
        }
    };
    let request = match request_for(action) {
        Ok(request) => request,
        Err(e) => {
            note(ctx.renderer, &format!("✗ {e}"));
            return;
        }
    };
    if matches!(
        request,
        Request::FactoryStart { .. } | Request::FactoryCheck { .. }
    ) {
        note(ctx.renderer, "trying each role's model…");
    }
    match request_once(request).await {
        Ok(Response::FactoryRuns { runs }) => {
            let body = crate::cli::commands::factory_run::render_runs(&runs, Front::Chat);
            let body: Vec<String> = body.lines().map(str::to_string).collect();
            let _ = ctx.renderer.commit_panel("factory", &body, false);
        }
        Ok(Response::FactoryProjects { projects }) => {
            let now = chrono::Utc::now().timestamp();
            let body = render_overview(&projects, now, Front::Chat);
            let body: Vec<String> = body.lines().map(str::to_string).collect();
            let _ = ctx.renderer.commit_panel("factory", &body, false);
        }
        Ok(Response::FactoryKeys { probes }) => {
            let body = crate::cli::commands::factory_run::render_keys(&probes);
            let body: Vec<String> = body.lines().map(str::to_string).collect();
            let _ = ctx.renderer.commit_panel("factory check", &body, false);
        }
        Ok(reply) => note(ctx.renderer, &factory_reply_line(reply)),
        Err(e) => note(ctx.renderer, &format!("✗ {e}")),
    }
}

/// What the daemon is asked for an action.
fn request_for(action: FactoryAction) -> Result<Request, String> {
    Ok(match action {
        FactoryAction::Status(None) => Request::FactoryProjects,
        FactoryAction::Status(run) => Request::FactoryStatus { run },
        FactoryAction::Answer { run, word, note } => Request::FactoryAnswer {
            run,
            park: None,
            answer: answer_word(&word)?.to_string(),
            note,
        },
        FactoryAction::Stop(run) => Request::FactoryStop { run },
        FactoryAction::Check(repo) => Request::FactoryCheck {
            repo: repo.as_deref().map(project_or_repo).transpose()?,
        },
        FactoryAction::Start {
            repo,
            milestone,
            goal,
        } => Request::FactoryStart {
            repo: project_or_repo(&repo)?,
            milestone,
            goal,
        },
    })
}

/// The note line for a `/factory` reply other than the runs panel: what
/// started or happened, or the daemon's refusal in its own words.
fn factory_reply_line(reply: Response) -> String {
    match reply {
        Response::FactoryStarted { run, queued } => {
            if queued {
                format!("queued {run} (waits for a free slot)")
            } else {
                format!("started {run}")
            }
        }
        Response::FactoryDone { message } => message,
        Response::Error(message) => format!("✗ {message}"),
        other => format!("✗ unexpected reply from daemon ({})", other.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_reply_shows_a_daemon_refusal() {
        let line = factory_reply_line(Response::Error("no factory run \"nope\" exists".into()));
        assert!(line.contains("no factory run \"nope\" exists"), "{line}");
        assert!(!line.contains("unexpected reply"), "{line}");
        assert_eq!(
            factory_reply_line(Response::FactoryDone {
                message: "run r is finished".into()
            }),
            "run r is finished"
        );
        assert!(factory_reply_line(Response::Ok).contains("unexpected reply from daemon"));
    }

    #[test]
    fn each_action_asks_for_its_project() {
        let (_guard, home) = crate::test_home();
        let ask = |line: &str| request_for(factory_action(line).expect("an action"));
        assert!(matches!(ask(""), Ok(Request::FactoryProjects)));
        assert!(
            matches!(ask("app"), Ok(Request::FactoryStatus { run: Some(run) }) if run == "app")
        );
        assert!(ask("answer app maybe").is_err());
        let root = crate::factory::factory_root();
        let repo = home.path().canonicalize().expect("real").join("shop");
        std::fs::create_dir(&repo).expect("mkdir");
        let path = repo.to_string_lossy().into_owned();
        assert!(ask("start shop M1").is_err(), "no project yet");
        crate::factory::projects::register(&root, &repo, None).expect("registered");
        assert!(matches!(
            ask("start shop M1"),
            Ok(Request::FactoryStart { repo, milestone, goal: None }) if repo == "shop" && milestone == "M1"
        ));
        assert!(matches!(
            ask(&format!("check {path}")),
            Ok(Request::FactoryCheck { repo: Some(repo) }) if repo == path
        ));
    }

    #[test]
    fn factory_action_parses_every_form() {
        assert_eq!(factory_action(""), Some(FactoryAction::Status(None)));
        assert_eq!(
            factory_action("r20261227-000000-abcd"),
            Some(FactoryAction::Status(Some(
                "r20261227-000000-abcd".to_string()
            )))
        );
        assert_eq!(
            factory_action("answer r20261227-000000-abcd approve"),
            Some(FactoryAction::Answer {
                run: "r20261227-000000-abcd".to_string(),
                word: "approve".to_string(),
                note: None,
            })
        );
        assert_eq!(
            factory_action("answer r1 reject the gate is stale now"),
            Some(FactoryAction::Answer {
                run: "r1".to_string(),
                word: "reject".to_string(),
                note: Some("the gate is stale now".to_string()),
            })
        );
        assert_eq!(
            factory_action("stop r1"),
            Some(FactoryAction::Stop("r1".to_string()))
        );
        assert_eq!(
            factory_action("check"),
            Some(FactoryAction::Check(None)),
            "not a run of that name"
        );
        assert_eq!(
            factory_action("check /repo"),
            Some(FactoryAction::Check(Some("/repo".to_string())))
        );
        assert_eq!(
            factory_action("start /repo milestones/M2-chat"),
            Some(FactoryAction::Start {
                repo: "/repo".to_string(),
                milestone: "milestones/M2-chat".to_string(),
                goal: None,
            })
        );
        for line in [
            "start app --goal a login page",
            "start app --goal \"a login page\"",
        ] {
            assert_eq!(
                factory_action(line),
                Some(FactoryAction::Start {
                    repo: "app".to_string(),
                    milestone: String::new(),
                    goal: Some("a login page".to_string()),
                })
            );
        }
        for line in [
            "start app --goal",
            "start app --goal \"\"",
            "start app --goals x",
        ] {
            assert_eq!(factory_action(line), None, "{line}");
        }
        assert_eq!(factory_action("answer r1"), None, "a missing word refuses");
        assert_eq!(factory_action("stop"), None, "stop needs a run");
        assert_eq!(factory_action("start /repo"), None, "start needs two words");
        assert_eq!(
            factory_action("frobnicate r1"),
            None,
            "an unknown two-word form is a usage error"
        );
    }
}
