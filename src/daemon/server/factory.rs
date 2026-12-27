//! The factory control requests' daemon side (M54 06b): `FactoryStart`,
//! `FactoryStatus`, `FactoryAnswer` and `FactoryStop`, each answered with
//! one response through the registry's `start` and the control functions.

use std::sync::Arc;

use anyhow::Result;

use crate::daemon::factory::StartOutcome;
use crate::daemon::factory::control;
use crate::daemon::state::DaemonState;
use crate::daemon::utils::send_response_split;
use crate::factory::ledger::AnswerKind;
use crate::ipc::{Request, Response};
use std::path::Path;

/// Answers the four factory control requests. Every refusal is
/// `Response::Error(String)`.
pub(super) async fn handle_factory<W>(
    tx: &mut W,
    state: &Arc<DaemonState>,
    request: &Request,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let response = match request {
        Request::FactoryStart { repo, milestone } => start_response(state, repo, milestone),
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
        _ => Response::Error("not a factory request".to_string()),
    };
    send_response_split(tx, response).await?;
    Ok(())
}

fn start_response(state: &Arc<DaemonState>, repo: &str, milestone: &str) -> Response {
    let path = Path::new(repo);
    if !path.is_absolute() {
        return Response::Error(format!(
            "repo {repo:?} must be an absolute path; resolve it against the working directory"
        ));
    }
    match crate::daemon::factory::start(state, path, milestone) {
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
