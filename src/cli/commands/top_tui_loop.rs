//! The live Ratatui loop for `daemoneye top`: raw-mode and alternate-screen
//! lifecycle, background key reader thread, and the 500 ms tick / event /
//! disk-read / attach-frame `tokio::select!` driver.

use super::*;
use crate::util::UnpoisonExt;

/// Wait for one frame from the open attach view's channel: `Some` applies
/// it, `None` marks the model's stream ended and keeps the view. Called
/// from `run_tui`'s select arm; the receive is cancel-safe, and the channel
/// closing (its task ended) is the stream ending too.
async fn attach_frame(model: &mut TopModel) -> Option<Response> {
    model.attach.as_mut()?.view.frames.recv().await
}

/// The page of the project of that name.
type PageAnswer = (String, Result<Box<crate::ipc::FactoryView>, String>);

/// The pages of factory projects, asked for beside the loop: the daemon runs
/// git for one, and the keys must not wait for that.
struct ProjectPages {
    /// One question at a time.
    asked: bool,
    asker: tokio::sync::mpsc::UnboundedSender<PageAnswer>,
    answers: tokio::sync::mpsc::UnboundedReceiver<PageAnswer>,
    /// The person's answers.
    sending: Sending,
}

impl ProjectPages {
    fn new() -> ProjectPages {
        let (asker, answers) = tokio::sync::mpsc::unbounded_channel();
        ProjectPages {
            asked: false,
            asker,
            answers,
            sending: Sending::default(),
        }
    }

    /// Ask for the page of a project that was only just opened.
    fn ask_first(&mut self, model: &TopModel) {
        if model.project_opened() {
            self.ask(model);
        }
    }

    /// Show an answer. Another project may have been opened meanwhile.
    fn show(&mut self, model: &mut TopModel, (name, view): PageAnswer) {
        self.asked = false;
        model.apply_project(&name, view);
        self.ask_first(model);
    }

    /// Send the answer the last key gave.
    fn send(&mut self, model: &mut TopModel) {
        if let Some(request) = model.to_send.take() {
            let what = Answering::name(&request);
            let reply = crate::cli::commands::ipc_client::request_once(request);
            self.sending.send(what, reply);
            model.sending = true;
        }
    }

    fn tell(&mut self, model: &mut TopModel, told: Told) {
        model.told.push(told);
        model.sending = !self.sending.is_empty();
    }

    /// Ask for the open project's page when the one it shows is not current.
    fn ask(&mut self, model: &TopModel) {
        let Some(name) = model.project_due().filter(|_| !self.asked) else {
            return;
        };
        self.asked = true;
        let asker = self.asker.clone();
        tokio::spawn(async move {
            let view = crate::cli::commands::top::factory::project_view(&name).await;
            let _ = asker.send((name, view));
        });
    }
}

/// Open the attach view the last key asked for: the request, the first
/// frame, and the forwarding task. A failure names itself in the footer and
/// the panels stay.
async fn open_requested_attach(model: &mut TopModel) {
    let Some(id) = model
        .attach_requested
        .then(|| model.attach_candidate())
        .flatten()
    else {
        model.attach_requested = false;
        return;
    };
    model.attach_requested = false;
    match open_attach(&id).await {
        AttachOpen::Opened(view) => model.attach = Some(AttachBox { view: *view }),
        AttachOpen::Failed(msg) => model.attach_note = Some(msg),
    }
}

/// The steps `top`'s terminal setup runs, injected so tests can count them
/// and make one fail (a step `fn` reads its own static flag). Plain `fn`
/// values: [`TerminalGuard::arm`] takes one, and the test counters are
/// statics the `fn`s read.
pub(crate) type TopTerminalStep = fn() -> std::io::Result<()>;

/// `top`'s terminal setup, in one order the tests can pin: raw mode on, the
/// restore duty armed (the guard and the panic hook) **before** the first
/// fallible step after raw mode, then the alternate screen with a hidden
/// cursor. A failure after raw mode succeeded returns the error; the armed
/// guard restores on the way out, so the terminal is never left in raw mode.
/// On success the caller holds the returned guard for its lifetime; dropping
/// it runs `restore` once.
pub(crate) fn setup_top_terminal(
    enable_raw: TopTerminalStep,
    enter_alt: TopTerminalStep,
    restore: fn(),
) -> std::io::Result<crate::cli::terminal_guard::TerminalGuard> {
    enable_raw()?;
    let guard = crate::cli::terminal_guard::TerminalGuard::arm(restore);
    crate::cli::terminal_guard::install_panic_restore();
    enter_alt()?;
    Ok(guard)
}

/// The real crossterm steps [`run_tui`] wires into [`setup_top_terminal`]:
/// raw mode on, the alternate screen entered with the cursor hidden, and the
/// restore that leaves all three.
fn real_top_steps() -> (TopTerminalStep, TopTerminalStep, fn()) {
    fn enter_alt_screen() -> std::io::Result<()> {
        crossterm::execute!(
            std::io::stdout(),
            crossterm::terminal::EnterAlternateScreen,
            crossterm::event::EnableBracketedPaste,
            crossterm::cursor::Hide
        )
    }
    fn restore() {
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::DisableBracketedPaste,
            crossterm::terminal::LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        let _ = crossterm::terminal::disable_raw_mode();
    }
    (
        crossterm::terminal::enable_raw_mode,
        enter_alt_screen,
        restore,
    )
}

/// The live loop. Enters raw mode, the alternate screen and a hidden cursor;
/// the `AltScreenGuard` teardown leaves all three, so `?` cannot strand the
/// terminal. A thread reads keys into a channel; the tokio loop waits on it
/// and a 500 ms tick, re-reading only what [`plan_refresh`] asked for, and
/// redraws after every key and every tick.
pub(crate) async fn run_tui(
    config_cap: f64,
    filter: String,
    open_run: Option<crate::daemon::run::RunId>,
) -> Result<()> {
    let (enable_raw, enter_alt, restore) = real_top_steps();
    let guard = setup_top_terminal(enable_raw, enter_alt, restore)?;
    let backend = CrosstermBackend::new(std::io::stdout());
    let mut terminal = Terminal::new(backend)?;

    // One run cache for the whole session, so a finished run's log is read
    // once (09b2). The first frame fills it here; the disk refreshes then
    // share it with their blocking thread, one at a time.
    let mut cache = crate::cli::commands::top::RunCache::default();
    let snapshot = crate::cli::commands::top::take_snapshot(&mut cache, config_cap).await;
    let run_cache = std::sync::Arc::new(std::sync::Mutex::new(cache));
    let mut model = TopModel::with_glyphs(
        snapshot,
        crate::cli::commands::top::top_glyph_set(),
        crate::cli::palette::Palette::from_env(),
    );
    model.filter = filter;
    // The snapshot's panels are the content the first frame sizes to, so the
    // key handling clamps against real heights from the first key.
    if let Ok(size) = terminal.size() {
        model.after_refresh(Some(ratatui::layout::Rect::new(
            0,
            0,
            size.width,
            size.height,
        )));
    }

    let running = Arc::new(AtomicBool::new(true));
    let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel();
    let reader_running = Arc::clone(&running);
    let reader = std::thread::spawn(move || {
        while reader_running.load(Ordering::Relaxed) {
            if crossterm::event::poll(TICK).unwrap_or(false)
                && let Ok(event) = crossterm::event::read()
                && event_tx.send(event).is_err()
            {
                break;
            }
        }
    });

    let mut pages = ProjectPages::new();
    if let Some(id) = open_run {
        model.open_detail(id);
        model.after_refresh(Some(ratatui::layout::Rect::new(
            0,
            0,
            terminal.size().map(|s| s.width).unwrap_or(80),
            terminal.size().map(|s| s.height).unwrap_or(24),
        )));
    }
    let result = watch(
        &mut terminal,
        &mut model,
        &mut pages,
        &mut event_rx,
        run_cache,
        config_cap,
    )
    .await;

    running.store(false, Ordering::Relaxed);
    let _ = reader.join();
    // The person's own screen again: what became of an answer is said there,
    // when they left before they saw it.
    drop(guard);
    let mut told = std::mem::take(&mut model.told);
    if !pages.sending.is_empty() {
        eprintln!("waiting for the daemon to say that it took your answer…");
    }
    told.extend(pages.sending.finish(LEAVE_WAIT).await);
    for told in told {
        eprintln!("{}", told.words);
    }
    result
}

/// The loop itself: the keys, the ticks and what was asked for, until the
/// person leaves or a frame cannot be drawn.
async fn watch(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    model: &mut TopModel,
    pages: &mut ProjectPages,
    event_rx: &mut tokio::sync::mpsc::UnboundedReceiver<Event>,
    run_cache: Arc<std::sync::Mutex<crate::cli::commands::top::RunCache>>,
    config_cap: f64,
) -> Result<()> {
    let mut last_fp = None;
    let mut since_disk = Duration::ZERO;
    let mut since_shells = Duration::ZERO;
    let mut disk_in_flight = false;
    let (disk_tx, mut disk_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let mut last_size = None;
    loop {
        let size = terminal
            .size()
            .ok()
            .map(|s| ratatui::layout::Rect::new(0, 0, s.width, s.height));
        if size != last_size {
            last_size = size;
            model.after_refresh(size);
        }
        tokio::select! {
            maybe_event = event_rx.recv() => {
                match maybe_event {
                    Some(Event::Key(key)) => model.handle_key(key),
                    Some(Event::Paste(text)) => model.handle_paste(&text),
                    Some(_) => {}
                    None => break Ok(()),
                }
                if model.attach_requested && model.attach.is_none() {
                    open_requested_attach(model).await;
                }
                pages.send(model);
                if model.quit {
                    break Ok(());
                }
                pages.ask_first(model);
                terminal.draw(|f| draw(f, model))?;
            }
            _ = tick.tick() => {
                since_disk += TICK;
                since_shells += TICK;
                let now_fp = fingerprint();
                let plan =
                    plan_refresh(last_fp, now_fp, since_disk, since_shells, disk_in_flight);
                if plan.disk && !disk_in_flight {
                    let tx = disk_tx.clone();
                    let cap = config_cap;
                    let in_flight = model.snapshot.in_flight_runs.clone();
                    let run_cache = std::sync::Arc::clone(&run_cache);
                    tokio::task::spawn_blocking(move || {
                        let mut cache = run_cache.lock().unwrap_or_log();
                        let disk = crate::cli::commands::top::disk_panels(
                            &mut cache,
                            cap,
                            in_flight.as_deref(),
                        );
                        let _ = tx.send(disk);
                    });
                    disk_in_flight = true;
                    last_fp = Some(now_fp);
                }
                if plan.shells {
                    shells_refresh(model, &IpcFetcher).await;
                    pages.ask(model);
                    model.after_refresh(size);
                    since_shells = Duration::ZERO;
                }
                terminal.draw(|f| draw(f, model))?;
            }
            Some(answer) = pages.answers.recv() => {
                pages.show(model, answer);
                terminal.draw(|f| draw(f, model))?;
            }
            told = pages.sending.next() => {
                pages.tell(model, told);
                terminal.draw(|f| draw(f, model))?;
            }
            Some(disk) = disk_rx.recv() => {
                disk_in_flight = false;
                since_disk = Duration::ZERO;
                model.apply_disk(disk);
                model.after_refresh(size);
                terminal.draw(|f| draw(f, model))?;
            }
            frame = attach_frame(model), if model.attach.is_some() => {
                model.apply_attach_frame(frame);
                terminal.draw(|f| draw(f, model))?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Each test owns its counters: the two run in parallel, and shared
    // statics let one test's steps count in the other's assertions.
    static FAIL_RAW: AtomicUsize = AtomicUsize::new(0);
    fn fail_case_raw() -> std::io::Result<()> {
        FAIL_RAW.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn fail_case_alt() -> std::io::Result<()> {
        Err(std::io::Error::other("alt screen refused"))
    }
    static FAIL_RESTORE: AtomicUsize = AtomicUsize::new(0);
    fn fail_case_restore() {
        FAIL_RESTORE.fetch_add(1, Ordering::SeqCst);
    }

    static OK_RAW: AtomicUsize = AtomicUsize::new(0);
    fn ok_case_raw() -> std::io::Result<()> {
        OK_RAW.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    static OK_ALT: AtomicUsize = AtomicUsize::new(0);
    fn ok_case_alt() -> std::io::Result<()> {
        OK_ALT.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    static OK_RESTORE: AtomicUsize = AtomicUsize::new(0);
    fn ok_case_restore() {
        OK_RESTORE.fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn top_terminal_setup_restores_when_the_alt_screen_fails() {
        let err = match setup_top_terminal(fail_case_raw, fail_case_alt, fail_case_restore) {
            Ok(_) => panic!("a failed alt-screen enter must return the error"),
            Err(e) => e,
        };
        assert_eq!(
            err.to_string(),
            "alt screen refused",
            "the alt-screen failure must surface as the setup's error"
        );
        assert_eq!(FAIL_RAW.load(Ordering::SeqCst), 1, "raw mode ran once");
        assert_eq!(
            FAIL_RESTORE.load(Ordering::SeqCst),
            1,
            "the restore ran exactly once after the alt-screen failure"
        );
    }

    #[test]
    fn top_terminal_setup_arms_a_guard_that_restores_once() {
        let guard = setup_top_terminal(ok_case_raw, ok_case_alt, ok_case_restore)
            .expect("a successful setup returns the armed guard");
        assert_eq!(OK_RAW.load(Ordering::SeqCst), 1, "raw mode ran once");
        assert_eq!(
            OK_ALT.load(Ordering::SeqCst),
            1,
            "entering the alternate screen ran once"
        );
        assert_eq!(
            OK_RESTORE.load(Ordering::SeqCst),
            0,
            "the restore has not run while the guard is held"
        );
        drop(guard);
        assert_eq!(
            OK_RESTORE.load(Ordering::SeqCst),
            1,
            "dropping the guard runs the restore exactly once"
        );
    }
}
