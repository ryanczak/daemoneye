//! When the read loop asks for a password and when it types the answer: only
//! for a prompt sudo printed, and only while the command is still running.

use super::tests::scripted::{
    ScriptedHost, await_input, await_writes, markers_for_sent_command, spawn_scripted,
};
use super::*;
use crate::daemon::utils::classify_prompt;
use crate::shell::PromptKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const SENTINEL: &str = "[de-sudo-prompt-5]";
const ANSWER: &[u8] = b"let-me-through\n";

/// The executor's own question: is sudo asking for a password here?
fn asking(output: &str) -> bool {
    classify_prompt(output, SENTINEL) == Some(PromptKind::SudoPassword)
}

/// The sentinel as bash traces it slides out of the offered window while the
/// command prints; at no point does what is left of it look like a prompt.
#[tokio::test]
async fn a_long_traced_command_never_becomes_a_prompt() {
    let host = spawn_scripted().await;
    let (tx, path) = (host.backend.tx.clone(), host.path.clone());
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let client = tokio::spawn(async move {
        run_command_with_prompts(&path, "x", "bash", Duration::from_secs(20), move |out| {
            if asking(out) {
                count.fetch_add(1, Ordering::SeqCst);
            }
            std::future::ready(PromptReply::Wait)
        })
        .await
    });
    let (begin, end) = markers_for_sent_command(&await_input(&host).await);
    tx.send(begin).unwrap();
    tx.send(format!("\r\n+ export 'SUDO_PROMPT={SENTINEL}'\r\n").into_bytes())
        .unwrap();
    // One byte per chunk around the window's length, so the cut lands on
    // every byte of the traced line.
    tx.send(vec![b'a'; OFFER_WINDOW - 100]).unwrap();
    for _ in 0..200 {
        tx.send(vec![b'b']).unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    tx.send(vec![b'c'; OFFER_WINDOW]).unwrap();
    tx.send(end).unwrap();
    let outcome = client.await.unwrap().expect("the command completes");
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(asked.load(Ordering::SeqCst), 0, "no question is asked");
}

/// A running command, and the user: each `go` answers one prompt.
struct Client {
    task: tokio::task::JoinHandle<anyhow::Result<CommandOutcome>>,
    go: Arc<tokio::sync::Notify>,
}

/// Run a command whose prompt is answered only after `while_asking` arrived.
async fn answer_after(
    host: &ScriptedHost,
    while_asking: impl FnOnce(Vec<u8>) -> Option<Vec<u8>>,
) -> (Client, Vec<u8>) {
    let (tx, path) = (host.backend.tx.clone(), host.path.clone());
    let (ask_tx, mut asked) = tokio::sync::mpsc::unbounded_channel();
    let go = Arc::new(tokio::sync::Notify::new());
    let answer = Arc::clone(&go);
    let client = tokio::spawn(async move {
        run_command_with_prompts(&path, "x", "bash", Duration::from_secs(20), move |out| {
            let is_prompt = asking(out);
            let (ask_tx, answer) = (ask_tx.clone(), Arc::clone(&answer));
            async move {
                if !is_prompt {
                    return PromptReply::Wait;
                }
                let _ = ask_tx.send(());
                answer.notified().await;
                PromptReply::Send(ANSWER.to_vec().into())
            }
        })
        .await
    });
    let (begin, end) = markers_for_sent_command(&await_input(host).await);
    tx.send(begin).unwrap();
    tx.send(format!("\r\n{SENTINEL} ").into_bytes()).unwrap();
    asked.recv().await.expect("the prompt is asked");
    if let Some(bytes) = while_asking(end.clone()) {
        tx.send(bytes).unwrap();
        // Long enough for the frame to be on the client's socket.
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    go.notify_one();
    (Client { task: client, go }, end)
}

/// The command ended while the user was typing: the outcome comes back and
/// the password is never typed at the shell's own prompt.
#[tokio::test]
async fn a_password_is_dropped_when_the_command_has_ended() {
    // Alone, and behind output that takes longer to read than one hold.
    for backlog in [0, 24 * 16 * 1024] {
        let host = spawn_scripted().await;
        let tx = host.backend.tx.clone();
        let (client, _) = answer_after(&host, move |end| {
            for _ in 0..backlog / (16 * 1024) {
                tx.send(vec![b'x'; 16 * 1024]).unwrap();
            }
            Some(end)
        })
        .await;
        let outcome = client.task.await.unwrap().expect("the outcome is returned");
        assert_eq!(outcome.exit_code, 0);
        tokio::time::sleep(Duration::from_millis(100)).await;
        // The count, never the bytes: a failure must not print the answer.
        assert_eq!(
            host.backend.writes().len(),
            1,
            "nothing follows the command itself (backlog {backlog})"
        );
    }
}

#[tokio::test]
async fn a_password_is_sent_when_sudo_is_still_waiting() {
    // Silent, and with another job printing while sudo waits.
    for noise in [None, Some(b"a background job\r\n".to_vec())] {
        let host = spawn_scripted().await;
        let (client, end) = answer_after(&host, |_| noise).await;
        await_writes(&host.backend, 2).await;
        host.backend.tx.send(end).unwrap();
        let outcome = client.task.await.unwrap().expect("the command completes");
        assert_eq!(outcome.exit_code, 0);
        let writes = host.backend.writes();
        assert_eq!(writes.len(), 2, "the command, then one answer");
        assert!(writes[1] == ANSWER, "the answer arrives byte-exact");
    }
}

/// Cutting the middle out of a long output moves what was not offered yet, and
/// none of it is lost.
#[test]
fn a_cut_keeps_the_output_that_was_not_offered_yet() {
    let nonce = Nonce::new();
    let mut cutter = client_read::OutputCutter::new(3000, &nonce);
    let mut buf = Vec::new();
    let mut offered_at = 0;
    let mut first = crate::shell::test_begin_marker(&nonce);
    first.extend(vec![b'x'; 2500]);
    assert!(cutter.absorb(&mut buf, &first, &mut offered_at).is_none());
    offered_at = buf.len();
    let unseen = format!("{SENTINEL} {}", "y".repeat(500));
    let cut = cutter.absorb(&mut buf, unseen.as_bytes(), &mut offered_at);
    assert!(cut.is_some(), "the output passed the cap");
    assert_eq!(&buf[offered_at..], unseen.as_bytes());
}

/// `sudo a | sudo b`: the second program's prompt arrives while the user is
/// still typing the first answer. It is asked too, not lost.
#[tokio::test]
async fn a_second_prompt_is_asked_after_the_first_answer() {
    let host = spawn_scripted().await;
    let second = format!("{SENTINEL} ").into_bytes();
    let (client, end) = answer_after(&host, |_| Some(second)).await;
    await_writes(&host.backend, 2).await;
    client.go.notify_one();
    await_writes(&host.backend, 3).await;
    host.backend.tx.send(end).unwrap();
    let outcome = client.task.await.unwrap().expect("the command completes");
    assert_eq!(outcome.exit_code, 0);
}
