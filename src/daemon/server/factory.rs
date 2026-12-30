//! The factory control requests' daemon side (M54 06b): `FactoryStart`,
//! `FactoryCheck`, `FactoryProjects`, `FactoryStatus`, `FactoryAnswer` and `FactoryStop`, each
//! answered with one response through the registry and the control functions.

use std::sync::Arc;

use tokio::io::AsyncBufReadExt;

use crate::ai::mask_sensitive;
use crate::daemon::factory::control;
use crate::daemon::factory::{Aim, StartOutcome};
use crate::daemon::state::DaemonState;
use crate::daemon::utils::send_response_split;
use crate::factory::ledger::AnswerKind;
use crate::ipc::{Request, Response};
use crate::util::escape_controls;

/// Answers the factory control requests. Every refusal is
/// `Response::Error(String)`. A client that goes away while a role's model is
/// tried gets nothing, and starts nothing.
pub(super) async fn handle_factory<R, W>(
    rx: &mut R,
    tx: &mut W,
    state: &Arc<DaemonState>,
    request: &Request,
) -> anyhow::Result<()>
where
    R: tokio::io::AsyncBufRead + Unpin,
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let response = tokio::select! {
        biased;
        response = respond(state, request) => match response {
            // It can quote the repository, and it goes to a terminal.
            Response::Error(e) => Response::Error(escape_controls(&mask_sensitive(&e))),
            response => response,
        },
        () = gone(rx) => return Ok(()),
    };
    send_response_split(tx, response).await?;
    Ok(())
}

/// Waits until the client has closed its side.
async fn gone<R: tokio::io::AsyncBufRead + Unpin>(rx: &mut R) {
    while let Ok(more) = rx.fill_buf().await.map(<[u8]>::len) {
        if more == 0 {
            return;
        }
        rx.consume(more);
    }
}

async fn respond(state: &Arc<DaemonState>, request: &Request) -> Response {
    match request {
        Request::FactoryStart {
            repo,
            milestone,
            goal,
        } => match (milestone.as_str(), goal.as_deref()) {
            ("", None) => Response::Error(
                "a run starts from a milestone or a goal: name one, or say what you want with \
                 --goal \"<text>\""
                    .to_string(),
            ),
            (milestone, None) => start_response(state, repo, Aim::Milestone(milestone)).await,
            ("", Some(goal)) => start_response(state, repo, Aim::Goal(goal)).await,
            _ => Response::Error("a run starts from a milestone or a goal, not both".to_string()),
        },
        Request::FactoryProjects => match control::overview(state) {
            Ok(projects) => Response::FactoryProjects { projects },
            Err(e) => Response::Error(e),
        },
        Request::FactoryStatus { run } => match control::status(state, run.as_deref()) {
            Ok(runs) => Response::FactoryRuns { runs },
            Err(e) => Response::Error(e),
        },
        Request::FactoryAnswer {
            run,
            park,
            answer,
            note,
        } => match answer_kind(answer) {
            Some(kind) => match control::answer(state, run, park.as_deref(), kind, note.clone()) {
                Ok(message) => Response::FactoryDone { message },
                Err(e) => Response::Error(e),
            },
            None => Response::Error("answer must be one of approve, reject, stop".to_string()),
        },
        Request::FactoryStop { run } => match control::stop(state, run) {
            Ok(message) => Response::FactoryDone { message },
            Err(e) => Response::Error(e),
        },
        Request::FactoryCheck { repo } => {
            let repo = repo.as_deref().map(|r| control::repo_called(state, r));
            match repo.transpose() {
                Ok(repo) => Response::FactoryKeys {
                    probes: state.factory.probe(repo.as_deref()).await,
                },
                Err(e) => Response::Error(e),
            }
        }
        _ => Response::Error("not a factory request".to_string()),
    }
}

async fn start_response(state: &Arc<DaemonState>, repo: &str, aim: Aim<'_>) -> Response {
    let path = match control::repo_called(state, repo) {
        Ok(path) => path,
        Err(e) => return Response::Error(e),
    };
    match crate::daemon::factory::start_proven(state, &path, aim).await {
        Ok(StartOutcome::Running(run)) => Response::FactoryStarted {
            run: run.as_str().to_string(),
            queued: false,
        },
        Ok(StartOutcome::Queued(run)) => Response::FactoryStarted {
            run: run.as_str().to_string(),
            queued: true,
        },
        Err(e) => Response::Error(e),
    }
}

fn answer_kind(word: &str) -> Option<AnswerKind> {
    match word {
        "approve" => Some(AnswerKind::Approve),
        "reject" => Some(AnswerKind::Reject),
        "stop" => Some(AnswerKind::Stop),
        _ => None,
    }
}

#[cfg(test)]
#[path = "factory_tests.rs"]
mod tests;
