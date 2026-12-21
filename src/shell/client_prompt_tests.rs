//! When the read loop asks for a password and when it types the answer: only
//! for a prompt sudo printed, and only while the command is still running.

use super::tests::scripted::{ScriptedHost, await_input, markers_for_sent_command, spawn_scripted};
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

/// Wait until the host has received `n` inputs.
async fn await_writes(host: &ScriptedHost, n: usize) {
    for _ in 0..500 {
        if host.backend.writes().len() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the host never received {n} inputs");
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

/// Run a command whose prompt is answered only after `while_asking` arrived.
async fn answer_after(
    host: &ScriptedHost,
    while_asking: impl FnOnce(Vec<u8>) -> Option<Vec<u8>>,
) -> (
    tokio::task::JoinHandle<anyhow::Result<CommandOutcome>>,
    Vec<u8>,
) {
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
    (client, end)
}

/// The command ended while the user was typing: the outcome comes back and
/// the password is never typed at the shell's own prompt.
#[tokio::test]
async fn a_password_is_dropped_when_the_command_has_ended() {
    let host = spawn_scripted().await;
    let (client, _) = answer_after(&host, Some).await;
    let outcome = client.await.unwrap().expect("the outcome is returned");
    assert_eq!(outcome.exit_code, 0);
    tokio::time::sleep(Duration::from_millis(100)).await;
    // The count, never the bytes: a failure must not print the answer.
    assert_eq!(
        host.backend.writes().len(),
        1,
        "nothing follows the command itself"
    );
}

#[tokio::test]
async fn a_password_is_sent_when_sudo_is_still_waiting() {
    // Silent, and with another job printing while sudo waits.
    for noise in [None, Some(b"a background job\r\n".to_vec())] {
        let host = spawn_scripted().await;
        let (client, end) = answer_after(&host, |_| noise).await;
        await_writes(&host, 2).await;
        host.backend.tx.send(end).unwrap();
        let outcome = client.await.unwrap().expect("the command completes");
        assert_eq!(outcome.exit_code, 0);
        let writes = host.backend.writes();
        assert_eq!(writes.len(), 2, "the command, then one answer");
        assert!(writes[1] == ANSWER, "the answer arrives byte-exact");
    }
}
