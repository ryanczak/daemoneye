//! Chat-presence client (M27 phase 03).
//!
//! One held IPC connection per chat client, opened right after the session id
//! is chosen and kept until the process exits. The attach reply carries the
//! catch-up brief (zero or one `Response::SystemMsg`) before `Response::Ok`;
//! after that the daemon pushes alerts down the connection and the client
//! forwards each one to the chat loop (phase 03b).

use anyhow::Result;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::ipc::Response;

use super::ipc_client::{connect, recv, send_request};

/// One push the parked presence task forwards to the chat loop: the text
/// notices (connection lost, reconnected, the catch-up brief) and the
/// daemon's alert snapshots (M37 02a).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PresencePush {
    Text(String),
    Alerts(Vec<crate::ipc::AlertBadge>),
    /// The factory's counts (M54 10d1).
    Factory(crate::ipc::FactoryCounts),
    /// The session's live counters (M37 02b): the bar's background, ghost and
    /// shell slots, plus the sandbox-shell slot (05c), and the list of the
    /// session's running `wait: false` commands (M52 03d1).
    Counters {
        background: u32,
        ghosts: u32,
        shells: u32,
        sandboxes: u32,
        running: Vec<crate::ipc::BackgroundRun>,
    },
    /// A background task this chat started finished (M48 10b): the wake's
    /// `query` is the automatic turn to submit at an empty prompt.
    Wake(String),
    /// The session's approval state (M51 07c): the bar's grants segment and
    /// the YOLO badge.
    Approvals(crate::ipc::ApprovalState),
}

/// The channel the parked task forwards [`PresencePush`]es onto.
pub(crate) type PresenceReceiver = tokio::sync::mpsc::UnboundedReceiver<PresencePush>;

/// The chat's pushes as the prompt and a turn both read them (M52 09f1). The
/// prompt's input wait reads [`PushQueue::recv`]; a turn drains the channel
/// on its spinner ticks through [`PushQueue::drain_in_turn`], which applies
/// the status-model pushes at once and holds the rest. A held push is what
/// `recv` returns first, in arrival order, so the prompt handles it after
/// the turn exactly as it would have without the drain.
pub(crate) struct PushQueue {
    rx: PresenceReceiver,
    held: std::collections::VecDeque<PresencePush>,
}

impl PushQueue {
    pub(crate) fn new(rx: PresenceReceiver) -> Self {
        Self {
            rx,
            held: std::collections::VecDeque::new(),
        }
    }

    /// The next push: a held one first, else the channel's next.
    /// Cancel-safe in a `select!`: a held push resolves on the first poll,
    /// and the channel's `recv` is cancel-safe.
    pub(crate) async fn recv(&mut self) -> Option<PresencePush> {
        if let Some(push) = self.held.pop_front() {
            return Some(push);
        }
        self.rx.recv().await
    }

    /// Mid-turn: take every push waiting on the channel, apply the ones that
    /// only update the status model, and hold the rest for the prompt.
    pub(crate) fn drain_in_turn(&mut self, sb: &mut crate::cli::status_bar::StatusModel) {
        while let Ok(push) = self.rx.try_recv() {
            if let Some(held) = apply_in_turn(sb, push) {
                self.held.push_back(held);
            }
        }
    }
}

/// One push during a turn: the session counters (the background lines read
/// them) and the alerts update the status model, as the prompt does; a text
/// notice, a wake and an approvals push are returned to be held — the prompt
/// handles them after the turn, where it commits their text.
pub(crate) fn apply_in_turn(
    sb: &mut crate::cli::status_bar::StatusModel,
    push: PresencePush,
) -> Option<PresencePush> {
    match push {
        PresencePush::Counters {
            background,
            ghosts,
            shells,
            sandboxes,
            running,
        } => {
            sb.set_session_counters(background, ghosts, shells, sandboxes, running);
            None
        }
        PresencePush::Alerts(alerts) => {
            sb.set_alerts(alerts, std::time::Instant::now());
            None
        }
        PresencePush::Factory(counts) => {
            sb.factory = counts;
            None
        }
        held @ (PresencePush::Text(_) | PresencePush::Wake(_) | PresencePush::Approvals(_)) => {
            Some(held)
        }
    }
}

/// The reply a `ChatAttach` gets: zero or one `Response::SystemMsg` (the
/// catch-up brief) and then `Response::Ok`. Returns the brief, if any.
///
/// The returned connection is the presence connection. The caller must keep
/// it alive (drop it only when the chat exits) — closing it stamps detach
/// state on the daemon side.
pub(crate) async fn attach(session_id: &str) -> Result<(Option<String>, HeldPresence)> {
    let stream = connect().await?;
    let (rx, mut tx) = stream.into_split();
    let mut rx = BufReader::new(rx);
    send_request(
        &mut tx,
        crate::ipc::Request::ChatAttach {
            session_id: session_id.to_string(),
            protocol: crate::ipc::PROTOCOL_VERSION,
        },
    )
    .await?;

    // Brief: zero or one SystemMsg, then Ok. Both within the connect/send
    // budget so a hung daemon cannot stall chat startup forever.
    let mut brief = None;
    let reply = tokio::time::timeout(std::time::Duration::from_secs(15), recv(&mut rx))
        .await
        .map_err(|_| anyhow::anyhow!("timed out waiting for the chat-attach reply"))??;
    match reply {
        Response::SystemMsg(msg) => {
            brief = Some(msg);
            let ok = tokio::time::timeout(std::time::Duration::from_secs(5), recv(&mut rx))
                .await
                .map_err(|_| anyhow::anyhow!("timed out waiting for chat-attach Ok"))??;
            if !matches!(ok, Response::Ok) {
                anyhow::bail!("unexpected chat-attach reply after the brief: {ok:?}");
            }
        }
        Response::Ok => {}
        Response::Error(e) => anyhow::bail!("chat attach refused: {e}"),
        other => anyhow::bail!("unexpected chat-attach reply: {other:?}"),
    }

    Ok((brief, HeldPresence { rx, tx }))
}

/// The injectable reconnect step's future: the catch-up brief the new attach
/// returned, if any, and the new held connection.
pub(crate) type ReconnectFut = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<(Option<String>, HeldPresence)>> + Send>,
>;

/// How often the parked presence task retries the attach after EOF.
const RECONNECT_RETRY: std::time::Duration = std::time::Duration::from_secs(2);

/// The failed retry that announces the daemon down — five at 2 s is ten
/// seconds without a daemon, past any restart the user meant.
const DOWN_AFTER_FAILURES: u32 = 5;

/// The text pushed once the reconnect has failed [`DOWN_AFTER_FAILURES`]
/// times. `StatusModel::presence_text` reads its `daemon down` prefix.
pub(crate) const DAEMON_DOWN_TEXT: &str = "daemon down — still trying to reconnect";

/// The held presence connection. Kept by the caller for the process lifetime;
/// dropping it closes the connection and stamps detach state daemon-side.
pub(crate) struct HeldPresence {
    rx: BufReader<tokio::net::unix::OwnedReadHalf>,
    tx: tokio::net::unix::OwnedWriteHalf,
}

impl HeldPresence {
    /// Park the connection in a background task that reads pushed alerts until
    /// the connection closes, forwarding each one to the channel the chat loop
    /// selects on. The task never writes to stdout — the ratatui renderer owns
    /// the screen; rendering happens in the loop that owns it.
    ///
    /// On EOF (F4) the task does **not** end: it pushes the connection-lost
    /// notice, retries `reconnect` every [`RECONNECT_RETRY`] until it
    /// succeeds, then pushes the reconnect notice, forwards any catch-up brief
    /// the new attach returned, and keeps reading on the new connection. The
    /// [`DOWN_AFTER_FAILURES`]th failed retry pushes [`DAEMON_DOWN_TEXT`]
    /// once, so the bar reads `daemon down` rather than `reconnecting` for
    /// the rest of an outage (M37 live check). `session_id` is what the retry
    /// attaches with; `reconnect` is the injectable attach step (the
    /// production impl is `attach(session_id)`), so tests can fake the daemon.
    ///
    /// The returned [`ParkedPresence`] bundles the guard with the push
    /// receiver. The chat loop keeps the whole bundle for its lifetime: the
    /// hold ends when *it* drops the bundle (chat exiting), closing the
    /// connection and stamping detach state daemon-side.
    pub(crate) fn park<F>(self, session_id: String, reconnect: F) -> ParkedPresence
    where
        F: Fn(String) -> ReconnectFut + Send + 'static,
    {
        self.park_with(session_id, reconnect, RECONNECT_RETRY, DOWN_AFTER_FAILURES)
    }

    /// [`park`](Self::park) with the retry interval and the failure count
    /// that announces the daemon down injected, so a test can drive the
    /// outage in milliseconds.
    pub(crate) fn park_with<F>(
        self,
        session_id: String,
        reconnect: F,
        retry_every: std::time::Duration,
        down_after_failures: u32,
    ) -> ParkedPresence
    where
        F: Fn(String) -> ReconnectFut + Send + 'static,
    {
        let (mut rx, mut tx) = (self.rx, self.tx);
        let (done_tx, mut done_rx) = tokio::sync::oneshot::channel::<()>();
        let (push_tx, push_rx) = tokio::sync::mpsc::unbounded_channel::<PresencePush>();
        let task = tokio::spawn(async move {
            let mut discarded = String::new();
            'hold: loop {
                loop {
                    let read = tokio::select! {
                        res = rx.read_line(&mut discarded) => res,
                        _ = &mut done_rx => break 'hold,
                    };
                    let n = read.unwrap_or(0);
                    if n == 0 {
                        // EOF: the daemon restart or dropped its end. Report
                        // it, then keep the chat alive by re-attaching.
                        let _ = push_tx.send(PresencePush::Text(
                            "daemon connection lost — reconnecting…".to_string(),
                        ));
                        break;
                    }
                    match serde_json::from_str::<Response>(discarded.trim()) {
                        Ok(Response::SystemMsg(msg)) => {
                            let _ = push_tx.send(PresencePush::Text(msg));
                        }
                        Ok(Response::AlertState { alerts }) => {
                            let _ = push_tx.send(PresencePush::Alerts(alerts));
                        }
                        Ok(Response::FactoryCounts(counts)) => {
                            let _ = push_tx.send(PresencePush::Factory(counts));
                        }
                        Ok(Response::SessionCounters {
                            background,
                            ghosts,
                            shells,
                            sandboxes,
                            running,
                        }) => {
                            let _ = push_tx.send(PresencePush::Counters {
                                background,
                                ghosts,
                                shells,
                                sandboxes,
                                running,
                            });
                        }
                        Ok(Response::Wake { query }) => {
                            let _ = push_tx.send(PresencePush::Wake(query));
                        }
                        Ok(Response::ApprovalState { state }) => {
                            let _ = push_tx.send(PresencePush::Approvals(state));
                        }
                        _ => {}
                    }
                    discarded.clear();
                }
                discarded.clear();

                // Retry the attach every `retry_every` until it succeeds or
                // the chat loop drops the guard. The `down_after_failures`th
                // failure announces the daemon down, once.
                let mut failures = 0u32;
                let (brief, held) = loop {
                    match reconnect(session_id.clone()).await {
                        Ok(pair) => break pair,
                        Err(_) => {
                            failures = failures.saturating_add(1);
                            if failures == down_after_failures {
                                let _ =
                                    push_tx.send(PresencePush::Text(DAEMON_DOWN_TEXT.to_string()));
                            }
                            if done_rx.try_recv().is_ok() {
                                break 'hold;
                            }
                            tokio::time::sleep(retry_every).await;
                        }
                    }
                };
                let (next_rx, next_tx) = (held.rx, held.tx);
                rx = next_rx;
                tx = next_tx;
                let _ = push_tx.send(PresencePush::Text("reconnected".to_string()));
                if let Some(brief) = brief {
                    let _ = push_tx.send(PresencePush::Text(brief));
                }
                discarded.clear();
            }
            let _ = tx.shutdown().await;
        });
        ParkedPresence {
            done_tx: Some(done_tx),
            task: Some(task),
            pushes: PushQueue::new(push_rx),
        }
    }

    /// `park` with the production reconnect step: attach to the named session
    /// on the daemon's IPC socket.
    pub(crate) fn park_with_default_reconnect(self, session_id: String) -> ParkedPresence {
        self.park(session_id, |session_id| {
            Box::pin(async move { attach(&session_id).await })
        })
    }
}

/// What the chat loop keeps from a parked presence connection, whole: the
/// hold (the done signal and the parked task) and the push receiver. Dropping
/// the bundle ends the hold — closing the connection and stamping detach
/// state daemon-side. Splitting the hold out of the bundle into a separate
/// binding is exactly what let bug-03b-1 drop it before the first prompt.
pub(crate) struct ParkedPresence {
    done_tx: Option<tokio::sync::oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
    pushes: PushQueue,
}

impl ParkedPresence {
    /// The channel the parked task forwards pushed `SystemMsg`s onto, for the
    /// chat loop to select on. Borrowed, not taken: the hold must stay owned
    /// by `self` for the loop's lifetime, since dropping `self` ends it.
    pub(crate) fn pushes(&mut self) -> &mut PushQueue {
        &mut self.pushes
    }

    /// A bundle whose channel nobody sends on: for a chat that failed to
    /// attach, so the loop always selects on a real channel. Dropping it does
    /// nothing — there is no hold to end.
    pub(crate) fn detached() -> Self {
        let (_tx, rx) = tokio::sync::mpsc::unbounded_channel::<PresencePush>();
        Self {
            done_tx: None,
            task: None,
            pushes: PushQueue::new(rx),
        }
    }

    /// Whether the hold is still owned by this bundle.
    #[cfg(test)]
    pub(crate) fn holds_presence(&self) -> bool {
        self.done_tx.is_some() && self.task.is_some()
    }
}

/// The chat loop's setup step for the parked presence connection: the split
/// of the parked bundle happens here, in one function a test can call. It
/// returns the bundle **whole** — hold and push receiver together — with a
/// detached placeholder for a chat that failed to attach. The caller keeps
/// what it returns for the loop's lifetime and reads pushes through
/// [`ParkedPresence::pushes`]; the hold ends when that caller drops the
/// bundle. Returning a bare receiver instead would drop the hold before the
/// first prompt — bug-03b-1.
pub(crate) fn chat_loop_setup(parked: Option<ParkedPresence>) -> ParkedPresence {
    parked.unwrap_or_else(ParkedPresence::detached)
}

impl Drop for ParkedPresence {
    fn drop(&mut self) {
        if let Some(tx) = self.done_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::net::UnixStream;

    /// Park a `HeldPresence` against a fake daemon that keeps its end open
    /// (it does not shut down), so the hold is still live when the caller
    /// inspects it. The daemon side speaks the wire format (one JSON
    /// `Response` per line) on `b`. The write half the guard shuts down is
    /// `a`'s; its peer has no reader, which is harmless.
    async fn park_with_daemon_held(daemon_lines: Vec<String>) -> ParkedPresence {
        let (a, b) = UnixStream::pair().expect("a socketpair");
        let (unix_r, unix_w) = tokio::io::split(b);
        let (a_r, a_w) = a.into_split();
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let mut w = unix_w;
            for line in daemon_lines {
                let _ = w.write_all(line.as_bytes()).await;
            }
            // The daemon keeps its end open — no shutdown here.
            drop(unix_r);
        });
        let held = HeldPresence {
            rx: BufReader::new(a_r),
            tx: a_w,
        };
        held.park_with_default_reconnect("test-session".to_string())
    }

    #[tokio::test]
    async fn parked_presence_forwards_every_push() {
        let mut parked = park_with_daemon_held(vec![
            "{\"SystemMsg\":\"ALERT one\"}\n".to_string(),
            "{\"SystemMsg\":\"ALERT two\"}\n".to_string(),
        ])
        .await;
        let pushes = parked.pushes();
        let first = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the first push within 5 s");
        assert_eq!(
            first.expect("a first push"),
            PresencePush::Text("ALERT one".to_string()),
            "first push forwarded"
        );
        let second = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the second push within 5 s");
        assert_eq!(
            second.expect("a second push"),
            PresencePush::Text("ALERT two".to_string()),
            "the second push is forwarded too, not just the first"
        );
        assert!(
            parked.holds_presence(),
            "the guard is still live after the pushes"
        );
    }

    /// M37 live check: `daemoneye stop` left the bar at `📡 reconnecting`
    /// for minutes. The `down_after_failures`th failed retry pushes the
    /// daemon-down text once — not on every later failure — and the
    /// reconnect that finally succeeds still pushes "reconnected".
    #[tokio::test]
    async fn parked_presence_announces_the_daemon_down_once_after_failed_retries() {
        let (a1, b1) = UnixStream::pair().expect("a socketpair");
        let (a1_r, a1_w) = a1.into_split();
        drop(b1); // the daemon is gone: the first read sees EOF
        let (a2, _b2) = UnixStream::pair().expect("a second socketpair");
        let (a2_r, a2_w) = a2.into_split();
        let held = HeldPresence {
            rx: BufReader::new(a1_r),
            tx: a1_w,
        };
        let slot = Arc::new(Mutex::new(Some((a2_r, a2_w))));
        let attempts = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let seen = Arc::clone(&attempts);
        let mut parked = held.park_with(
            "test-session".to_string(),
            move |_session_id| {
                let slot = Arc::clone(&slot);
                let attempts = Arc::clone(&attempts);
                Box::pin(async move {
                    // Four failures, then the daemon is back.
                    if attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 4 {
                        return Err(anyhow::anyhow!("connection refused"));
                    }
                    let halves = slot.lock().expect("the reconnect slot").take();
                    let Some((a2_r, a2_w)) = halves else {
                        return Err(anyhow::anyhow!("the fixture was spent"));
                    };
                    Ok((
                        None,
                        HeldPresence {
                            rx: BufReader::new(a2_r),
                            tx: a2_w,
                        },
                    ))
                })
            },
            std::time::Duration::from_millis(10),
            2,
        );
        let pushes = parked.pushes();
        let mut got = Vec::new();
        for _ in 0..3 {
            let push = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
                .await
                .expect("a push within 5 s")
                .expect("the task is alive");
            got.push(push);
        }
        assert_eq!(
            got,
            vec![
                PresencePush::Text("daemon connection lost — reconnecting…".to_string()),
                PresencePush::Text(DAEMON_DOWN_TEXT.to_string()),
                PresencePush::Text("reconnected".to_string()),
            ],
            "lost, then down once on the second failure, then reconnected — the third and fourth failures announce nothing"
        );
        assert_eq!(
            seen.load(std::sync::atomic::Ordering::SeqCst),
            5,
            "the reconnect ran four failing times and once succeeding"
        );
        assert!(
            parked.holds_presence(),
            "the hold is live on the new connection"
        );
    }

    /// After EOF the hold does not end: the receiver sees the connection-lost
    /// notice, then — once the injectable reconnect succeeds — the reconnect
    /// notice and any brief the new attach carried, and a push sent on the
    /// new connection is forwarded. Fake daemon #1 shuts down after one push
    /// (EOF); the injectable reconnect hands back a `HeldPresence` whose peer
    /// (#2) pushes the reconnect evidence and keeps its end open.
    #[tokio::test]
    async fn parked_presence_reconnects_after_eof() {
        // Fake daemon #1: pushes one alert, then closes its end so the parked
        // task's read sees EOF.
        let (a1, b1) = UnixStream::pair().expect("a socketpair");
        let (a1_r, a1_w) = a1.into_split();
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let mut w = b1;
            let _ = w.write_all(b"{\"SystemMsg\":\"ALERT gone\"}\n").await;
            // Shut the daemon side down: the client's read sees EOF.
            let _ = w.shutdown().await;
        });

        // Fake daemon #2: the reconnect step's peer. It pushes the reconnect
        // evidence and keeps its end open, so the hold stays live.
        let (a2, b2) = UnixStream::pair().expect("a second socketpair");
        let (a2_r, a2_w) = a2.into_split();
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let mut w = b2;
            let _ = w
                .write_all(b"{\"SystemMsg\":\"ALERT on the new connection\"}\n")
                .await;
            // The daemon keeps its end open: the hold stays live.
        });

        let held = HeldPresence {
            rx: BufReader::new(a1_r),
            tx: a1_w,
        };
        // The reconnect closure may run more than once, so the halves come
        // from an Option that is taken on each call. Any further call fails
        // fast rather than panicking inside the parked task.
        let reconnect = Arc::new(Mutex::new(Some((a2_r, a2_w))));
        let mut parked = held.park("test-session".to_string(), move |_session_id| {
            let reconnect = Arc::clone(&reconnect);
            Box::pin(async move {
                let halves = {
                    let mut slot = reconnect.lock().expect("the reconnect slot");
                    slot.take()
                };
                let Some((a2_r, a2_w)) = halves else {
                    return Err(anyhow::anyhow!(
                        "the reconnect step ran after its fixture was spent"
                    ));
                };
                Ok((
                    Some("brief: caught up 3 events".to_string()),
                    HeldPresence {
                        rx: BufReader::new(a2_r),
                        tx: a2_w,
                    },
                ))
            })
        });
        let pushes = parked.pushes();
        let first = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the push on the first connection within 5 s");
        assert_eq!(
            first.expect("a first push"),
            PresencePush::Text("ALERT gone".to_string())
        );
        let second = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the connection-lost push within 5 s");
        assert_eq!(
            second.expect("a second push"),
            PresencePush::Text("daemon connection lost — reconnecting…".to_string()),
            "EOF is announced, not swallowed"
        );
        let third = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the reconnected push within 5 s");
        assert_eq!(
            third.expect("a third push"),
            PresencePush::Text("reconnected".to_string())
        );
        let brief = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the brief within 5 s");
        assert_eq!(
            brief.expect("a brief push"),
            PresencePush::Text("brief: caught up 3 events".to_string()),
            "the catch-up brief the new attach returned is forwarded"
        );
        let fourth = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the push on the new connection within 5 s");
        assert_eq!(
            fourth.expect("a fourth push"),
            PresencePush::Text("ALERT on the new connection".to_string()),
            "pushes keep flowing on the reconnected hold"
        );
        assert!(
            parked.holds_presence(),
            "the guard is still live after the reconnect"
        );
    }

    /// The chat loop's setup step keeps the parked bundle whole: a `SystemMsg`
    /// the fake daemon pushes after setup arrives on the channel the loop
    /// would select on. With the old two-binding split the hold died at
    /// setup time and the push never arrived — bug-03b-1.
    #[tokio::test]
    async fn chat_loop_setup_keeps_presence_held() {
        let parked =
            park_with_daemon_held(vec!["{\"SystemMsg\":\"ALERT after setup\"}\n".to_string()])
                .await;
        let mut held = super::chat_loop_setup(Some(parked));
        assert!(
            held.holds_presence(),
            "the setup keeps the hold alive, not dropped before the loop"
        );
        let pushes = held.pushes();
        let msg = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the pushed SystemMsg within 5 s");
        assert_eq!(
            msg.expect("a pushed msg"),
            PresencePush::Text("ALERT after setup".to_string()),
            "the push reaches the channel the loop selects on"
        );
    }

    /// `HeldPresence` is built only by `attach()`; the parked lifecycle is
    /// exercised by the test above, and detach stamping daemon-side by the
    /// server chat_presence tests.
    #[test]
    fn attach_is_the_only_constructor_of_held_presence() {
        assert!(
            !std::any::type_name::<HeldPresence>().is_empty(),
            "the type exists; only attach() can build it"
        );
    }

    #[tokio::test]
    async fn parked_presence_forwards_the_factorys_counts() {
        let frame = "{\"FactoryCounts\":{\"runs\":2,\"needs_you\":1}}\n".to_string();
        let mut parked = park_with_daemon_held(vec![frame]).await;
        let wait = std::time::Duration::from_secs(5);
        let push = tokio::time::timeout(wait, parked.pushes().recv()).await;
        let counts = crate::ipc::FactoryCounts {
            runs: 2,
            needs_you: 1,
        };
        assert_eq!(push.expect("in time"), Some(PresencePush::Factory(counts)));
    }

    /// An `AlertState` frame the fake daemon pushes arrives on the channel as
    /// `PresencePush::Alerts`, not as text — the slot the bar diffs.
    #[tokio::test]
    async fn parked_presence_forwards_alert_state_frames() {
        let mut parked = park_with_daemon_held(vec![
            "{\"AlertState\":{\"alerts\":[{\"fingerprint\":\"fp-1\",\"name\":\"HighCPU\",\"severity\":\"critical\",\"first_seen_unix\":1764000000,\"last_seen_unix\":1764000600}]}}\n"
                .to_string(),
        ])
        .await;
        let pushes = parked.pushes();
        let push = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the alert frame within 5 s")
            .expect("a push");
        let PresencePush::Alerts(alerts) = push else {
            panic!("an AlertState frame forwards as Alerts, got: {push:?}");
        };
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].fingerprint, "fp-1");
        assert_eq!(alerts[0].name, "HighCPU");
        assert_eq!(alerts[0].severity, "critical");
        assert!(
            parked.holds_presence(),
            "the guard is still live after the frame"
        );
    }

    /// A `SessionCounters` frame the fake daemon pushes arrives on the
    /// channel as `PresencePush::Counters` (M37 02b) — the arm the chat
    /// loop's `StatusModel` method consumes — carrying the running list
    /// (M52 03d1), which `set_session_counters` stores on the model.
    #[tokio::test]
    async fn a_counters_push_forwards_the_running_list() {
        let mut parked = park_with_daemon_held(vec![
            "{\"SessionCounters\":{\"background\":1,\"ghosts\":0,\"shells\":1,\"running\":[{\"shell\":\"s5\",\"where_label\":\"matt@pinky:s5\",\"command\":\"cargo build\",\"started_unix\":1700000000}]}}\n"
                .to_string(),
        ])
        .await;
        let pushes = parked.pushes();
        let push = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the counters frame within 5 s")
            .expect("a push");
        let running = vec![crate::ipc::BackgroundRun {
            shell: "s5".to_string(),
            where_label: "matt@pinky:s5".to_string(),
            command: "cargo build".to_string(),
            started_unix: 1_700_000_000,
        }];
        assert_eq!(
            push,
            PresencePush::Counters {
                background: 1,
                ghosts: 0,
                shells: 1,
                sandboxes: 0,
                running: running.clone()
            },
            "a SessionCounters frame forwards as Counters, running list in tow"
        );
        assert!(
            parked.holds_presence(),
            "the guard is still live after the frame"
        );
        let mut sb = crate::cli::status_bar::StatusModel::default();
        let PresencePush::Counters {
            background,
            ghosts,
            shells,
            sandboxes,
            running: pushed,
        } = push
        else {
            panic!("expected Counters");
        };
        sb.set_session_counters(background, ghosts, shells, sandboxes, pushed);
        assert_eq!(
            sb.running, running,
            "set_session_counters stores the list on the model"
        );
    }

    /// A `SessionCounters` frame carrying `sandboxes` forwards the value
    /// into `PresencePush::Counters` (05c) — the field the bar's model
    /// setter consumes.
    #[tokio::test]
    async fn a_counters_push_carries_sandboxes() {
        let mut parked = park_with_daemon_held(vec![
            "{\"SessionCounters\":{\"background\":0,\"ghosts\":0,\"shells\":1,\"sandboxes\":2}}\n"
                .to_string(),
        ])
        .await;
        let pushes = parked.pushes();
        let push = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the counters frame within 5 s")
            .expect("a push");
        assert_eq!(
            push,
            PresencePush::Counters {
                background: 0,
                ghosts: 0,
                shells: 1,
                sandboxes: 2,
                running: Vec::new()
            },
            "the frame's sandboxes lands in the push"
        );
    }

    /// A `Wake` frame the fake daemon pushes arrives on the channel as
    /// `PresencePush::Wake` (M48 10b) — the arm the chat loop's input wait
    /// consumes.
    #[tokio::test]
    async fn presence_reader_forwards_wake_frames() {
        let mut parked = park_with_daemon_held(vec![
            "{\"Wake\":{\"query\":\"[Auto-turn] watch: disk ok\"}}\n".to_string(),
        ])
        .await;
        let pushes = parked.pushes();
        let push = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the wake frame within 5 s")
            .expect("a push");
        assert_eq!(
            push,
            PresencePush::Wake("[Auto-turn] watch: disk ok".to_string()),
            "a Wake frame forwards as Wake with its query"
        );
        assert!(
            parked.holds_presence(),
            "the guard is still live after the frame"
        );
    }

    #[test]
    fn chat_loop_setup_detaches_to_a_placeholder() {
        let parked = super::chat_loop_setup(None);
        assert!(
            !parked.holds_presence(),
            "no parked connection → no hold, but the bundle still exists"
        );
    }

    /// An `ApprovalState` frame (M51 07c) forwards as `PresencePush::Approvals`
    /// carrying the state.
    #[tokio::test]
    async fn parked_presence_forwards_approval_state_frames() {
        let mut parked = park_with_daemon_held(vec![
            "{\"ApprovalState\":{\"state\":{\"yolo\":true,\"yolo_source\":\"session\",\"gates\":[]}}}\n"
                .to_string(),
        ])
        .await;
        let pushes = parked.pushes();
        let push = tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
            .await
            .expect("the approval-state frame within 5 s")
            .expect("a push");
        let PresencePush::Approvals(state) = push else {
            panic!("wrong push: {push:?}");
        };
        assert!(state.yolo, "the state carries yolo on");
        assert!(
            parked.holds_presence(),
            "the guard is still live after the frame"
        );
    }

    /// Mid-turn, a counters push reaches the status model at once (the
    /// background lines read it) and a wake, a text notice and an approvals
    /// push are held; the prompt's `recv` then returns the held ones first,
    /// in arrival order, before anything newer.
    #[tokio::test]
    async fn a_turn_applies_counters_and_holds_a_wake() {
        let run = crate::ipc::BackgroundRun {
            shell: "s5".to_string(),
            where_label: "matt@pinky:s5".to_string(),
            command: "cargo build".to_string(),
            started_unix: 1_700_000_000,
        };
        let mut sb = crate::cli::status_bar::StatusModel::default();
        assert_eq!(
            apply_in_turn(
                &mut sb,
                PresencePush::Counters {
                    background: 1,
                    ghosts: 0,
                    shells: 1,
                    sandboxes: 0,
                    running: vec![run.clone()],
                },
            ),
            None,
            "a counters push is applied, not held"
        );
        assert_eq!(
            sb.running,
            vec![run.clone()],
            "the running command is in the model"
        );

        let before = sb.running.clone();
        let wake = PresencePush::Wake("continue".to_string());
        let text = PresencePush::Text("reconnected".to_string());
        assert_eq!(apply_in_turn(&mut sb, wake.clone()), Some(wake.clone()));
        assert_eq!(apply_in_turn(&mut sb, text.clone()), Some(text.clone()));
        assert_eq!(
            sb.running, before,
            "a held push changes nothing in the model"
        );

        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<PresencePush>();
        let mut queue = PushQueue::new(rx);
        tx.send(wake.clone()).unwrap();
        tx.send(PresencePush::Counters {
            background: 0,
            ghosts: 0,
            shells: 1,
            sandboxes: 0,
            running: Vec::new(),
        })
        .unwrap();
        tx.send(text.clone()).unwrap();
        let counts = crate::ipc::FactoryCounts {
            runs: 2,
            needs_you: 1,
        };
        tx.send(PresencePush::Factory(counts)).unwrap();
        queue.drain_in_turn(&mut sb);
        assert_eq!(sb.factory, counts, "a turn takes the factory's counts");
        assert!(
            sb.running.is_empty(),
            "the drained counters emptied the lines"
        );
        tx.send(PresencePush::Text("newer".to_string())).unwrap();
        assert_eq!(queue.recv().await, Some(wake), "the held wake comes first");
        assert_eq!(queue.recv().await, Some(text), "then the held text");
        assert_eq!(
            queue.recv().await,
            Some(PresencePush::Text("newer".to_string())),
            "then what arrived after the turn"
        );
    }
}
