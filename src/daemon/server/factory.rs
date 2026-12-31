//! The factory control requests' daemon side (M54 06b): `FactoryStart`,
//! `FactoryCheck`, `FactoryProjects`, `FactoryView`, `FactoryStatus`, `FactoryAnswer` and `FactoryStop`, each
//! answered with one response through the registry and the control functions.

use std::sync::Arc;

use tokio::io::AsyncBufReadExt;

use crate::ai::mask_sensitive;
use crate::config::{WORKS_ON_HOST, code_is_written_on_host};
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
        } => match Aim::of(Some(milestone), goal.as_deref()) {
            Ok(aim) => start_response(state, repo, aim).await,
            Err(e) => Response::Error(e),
        },
        // An open `top` asks every two seconds, and both read every ledger.
        Request::FactoryProjects => match off_runtime(state, control::overview).await {
            Ok(projects) => Response::FactoryProjects { projects },
            Err(e) => Response::Error(e),
        },
        Request::FactoryView { project } => {
            let word = project.clone();
            match off_runtime(state, move |s| control::view(s, &word)).await {
                Ok(view) => Response::FactoryView {
                    view: Box::new(view),
                },
                Err(e) => Response::Error(e),
            }
        }
        Request::FactoryStatus { run } => {
            let run = run.clone();
            match off_runtime(state, move |s| control::status(s, run.as_deref())).await {
                Ok(runs) => Response::FactoryRuns { runs },
                Err(e) => Response::Error(e),
            }
        }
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

/// Runs a look at the ledgers and the repositories on a thread for blocking.
async fn off_runtime<T: Send + 'static>(
    state: &Arc<DaemonState>,
    look: impl FnOnce(&Arc<DaemonState>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let state = Arc::clone(state);
    let looked = tokio::task::spawn_blocking(move || look(&state)).await;
    looked.unwrap_or_else(|e| Err(format!("the factory's runs cannot be read: {e}")))
}

async fn start_response(state: &Arc<DaemonState>, repo: &str, aim: Aim<'_>) -> Response {
    let path = match control::repo_called(state, repo) {
        Ok(path) => path,
        Err(e) => return Response::Error(e),
    };
    let (run, queued) = match crate::daemon::factory::start_proven(state, &path, aim).await {
        Ok(StartOutcome::Running(run)) => (run, false),
        Ok(StartOutcome::Queued(run)) => (run, true),
        Err(e) => return Response::Error(e),
    };
    let on_host = code_is_written_on_host(&state.config.current()) == Ok(true);
    Response::FactoryStarted {
        run: run.as_str().to_string(),
        queued,
        note: on_host.then(|| WORKS_ON_HOST.to_string()),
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
