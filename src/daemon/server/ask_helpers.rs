//! Helper routines for `handle_ask`: session upsert and token-scale loading,
//! the three-tier token-pressure compaction ladder (emergency / compact /
//! elide), activity-based pane snapshot detection, prompt assembly, and
//! pre-turn `SessionInfo` / compaction notice emission.

use super::*;

pub(super) struct AskSessionState {
    pub messages: Vec<Message>,
    pub session_cost_usd: f64,
    pub has_untracked_cost: bool,
    pub session_active_model: Option<String>,
    pub effective_prompt_tokens: u32,
    pub session_token_scale: f64,
    pub inbox_guard: Option<TurnInboxGuard>,
}

pub(super) fn upsert_ask_session_and_load_state(
    session_id: Option<&String>,
    sessions: &SessionStore,
) -> AskSessionState {
    let mut inbox_guard: Option<TurnInboxGuard> = None;
    let messages: Vec<Message> = match session_id {
        Some(id) => match take_turn_snapshot(sessions, id) {
            Some((msgs, token)) => {
                inbox_guard = Some(TurnInboxGuard::new(sessions, id, token));
                msgs
            }
            None => read_session_file(id, None),
        },
        None => Vec::new(),
    };
    let (session_cost_usd, has_untracked_cost): (f64, bool) = if let Some(id) = session_id {
        let absent = !with_sessions(sessions, |store| store.contains_key(id.as_str()));
        let built = if absent {
            Some(SessionEntry::from_disk(id))
        } else {
            None
        };
        // The cold path's token comes out of the closure and its guard is
        // built after it: assigning `inbox_guard` inside would drop a warm
        // guard (the session was evicted after the snapshot) while the store
        // is held, and that guard's `Drop` takes the store itself (bug-11-1).
        let (cold_token, cost) = with_sessions(sessions, |store| {
            let cold_token =
                built.map(|built| store.entry(id.clone()).or_insert(built).begin_turn());
            let Some(entry) = store.get_mut(id.as_str()) else {
                return (cold_token, (0.0, false));
            };
            (
                cold_token,
                (entry.ledger.cost_usd, entry.ledger.has_untracked_cost),
            )
        });
        if let Some(token) = cold_token {
            inbox_guard = Some(TurnInboxGuard::new(sessions, id, token));
        }
        cost
    } else {
        (0.0, false)
    };

    let session_active_model: Option<String> = session_id.and_then(|id| {
        with_sessions(sessions, |store| {
            store.get(id.as_str()).and_then(|e| e.active_model.clone())
        })
    });

    let (effective_prompt_tokens, session_token_scale): (u32, f64) = if let Some(id) = session_id {
        with_sessions(sessions, |store| {
            if let Some(entry) = store.get(id.as_str()) {
                let lpt = entry.ledger.last_prompt_tokens;
                let scale = entry.ledger.token_scale;
                if lpt > 0 {
                    (lpt, scale)
                } else {
                    let est = crate::daemon::context::estimate::estimate_history_tokens(&messages);
                    ((est as f64 * scale).min(u32::MAX as f64) as u32, scale)
                }
            } else {
                (0, 1.5)
            }
        })
    } else {
        (0, 1.5)
    };

    AskSessionState {
        messages,
        session_cost_usd,
        has_untracked_cost,
        session_active_model,
        effective_prompt_tokens,
        session_token_scale,
        inbox_guard,
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_emergency_compaction(
    messages: &mut Vec<Message>,
    session_id: Option<&String>,
    sessions: &SessionStore,
    config: &Config,
    context_window: u32,
    session_token_scale: f64,
    token_pct: u32,
    pre_trim_len: usize,
    spend: &crate::daemon::spend::SpendLedger,
) {
    let elided = crate::daemon::digest::elide_old_tool_results(messages, true);
    let started_at = session_id.and_then(|id| {
        with_sessions(sessions, |store| {
            store.get(id).map(|e| e.persistence.started_at)
        })
    });
    let Some(since) = started_at else {
        log::info!(
            "Emergency compaction (elide): tokens {}% — elided {} chars, no session start recorded; keeping {} messages",
            token_pct,
            elided,
            messages.len()
        );
        return;
    };

    // The session's activated skills, read before any state changes; the
    // compaction head names them and the set is cleared below when the
    // compacted history is installed.
    let active_skill_names: Vec<String> = session_id
        .and_then(|id| {
            with_sessions(sessions, |store| {
                store
                    .get(id)
                    .map(|e| e.active_skills.iter().cloned().collect())
            })
        })
        .unwrap_or_default();
    let skills_block =
        crate::skills::catalog::compaction_block(&config.skills, &active_skill_names);

    let budget = (context_window as u64 * config.compaction.target_pct as u64) / 100;
    let tail_start =
        crate::daemon::digest::planned_tail_start_by_budget(messages, budget, session_token_scale)
            .or_else(|| {
                crate::daemon::digest::synthesized_tail_start(messages, budget, session_token_scale)
            });

    match tail_start {
        Some(ts) => {
            let id = session_id.map(String::as_str).unwrap_or("-");
            let prior = crate::daemon::context::epochs::read_epochs(id);
            let span_start = prior.last().map(|e| e.ts_end).unwrap_or(since);
            let span_end = chrono::Utc::now();
            let dropped = &messages[..ts];
            let record = crate::daemon::context::epochs::EpochRecord {
                seq: prior.last().map(|e| e.seq + 1).unwrap_or(1),
                kind: "epoch".into(),
                turn_start: crate::daemon::context::epochs::first_turn_of(dropped),
                turn_end: crate::daemon::context::epochs::last_turn_of(dropped),
                ts_start: span_start,
                ts_end: span_end,
                msg_count: dropped.len() as u32,
                narrative: None,
                tally: crate::daemon::context::epochs::tally_span(id, span_start, span_end),
                artifacts: crate::daemon::context::epochs::scan_artifacts_span(
                    span_start, span_end,
                ),
                covers: None,
            };
            crate::daemon::context::epochs::append_epoch(id, &record);
            log_event(
                "epoch_created",
                serde_json::json!({
                    "session": id,
                    "seq": record.seq,
                    "turns": [record.turn_start, record.turn_end],
                    "msgs": record.msg_count,
                }),
            );
            let _ = crate::daemon::context::epochs::maybe_rollup(id, config, spend).await;
            let chain = crate::daemon::context::epochs::read_epochs(id);
            let env = config.context.environment.as_str();
            let host = crate::daemon::utils::daemon_hostname();
            let rendered = crate::daemon::context::epochs::render_context_block(&chain);
            let skills_block = skills_block.as_str();
            *messages = crate::daemon::context::epochs::compact_with_epochs(
                std::mem::take(messages),
                &rendered,
                skills_block,
                env,
                &host,
                record.turn_end as usize,
                ts,
            );
            if 2 < messages.len() {
                let tail = &mut messages[2..];
                crate::daemon::digest::repair_tail_head(tail);
            }
            // The compacted head names the activated skills, so the model can
            // activate them again; a second activate_skill must return the
            // full body, not the already-active note.
            if let Some(id) = session_id {
                with_sessions(sessions, |store| {
                    if let Some(entry) = store.get_mut(id) {
                        entry.active_skills.clear();
                        entry.persistence.dirty = true;
                    }
                });
            }
            log::info!(
                "Emergency compaction (epoch {}): tokens {}% — compacted {} → {} messages",
                record.seq,
                token_pct,
                pre_trim_len,
                messages.len()
            );
        }
        None => {
            log::info!(
                "Emergency compaction: tokens {}% — no viable tail start found, keeping history as-is",
                token_pct
            );
        }
    }
}

pub(super) struct CompactionOutcome {
    pub pre_trim_len: usize,
    pub post_trim_len: usize,
    pub needs_compaction: bool,
    pub wants_background_compaction: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn apply_turn_compaction_ladder(
    messages: &mut Vec<Message>,
    session_id: Option<&String>,
    sessions: &SessionStore,
    config: &Config,
    session_active_model: Option<&str>,
    effective_prompt_tokens: u32,
    session_token_scale: f64,
    spend: &crate::daemon::spend::SpendLedger,
) -> CompactionOutcome {
    let context_window = config.resolve_model(session_active_model).context_window();
    let token_pct = if context_window > 0 {
        (effective_prompt_tokens as f64 / context_window as f64 * 100.0) as u32
    } else {
        0
    };
    let pre_trim_len = messages.len();
    use crate::daemon::digest::DIGEST_THRESHOLD;
    let above_floor = messages.len() >= DIGEST_THRESHOLD;

    let is_emergency = token_pct >= config.compaction.emergency_pct;
    let is_compact = token_pct >= config.compaction.compact_at_pct;
    let is_elide = token_pct >= config.compaction.elide_at_pct;
    let mut wants_background_compaction = false;

    if is_emergency && above_floor {
        run_emergency_compaction(
            messages,
            session_id,
            sessions,
            config,
            context_window,
            session_token_scale,
            token_pct,
            pre_trim_len,
            spend,
        )
        .await;
    } else if is_compact && above_floor {
        let elided = crate::daemon::digest::elide_old_tool_results(messages, true);
        wants_background_compaction = true;
        if elided > 0 {
            log::info!(
                "Compaction (compact/elide): tokens {}% — elided {} chars; epoch build deferred to background",
                token_pct,
                elided
            );
        }
    } else if is_elide && above_floor {
        let elided = crate::daemon::digest::elide_old_tool_results(messages, false);
        if elided > 0 {
            log::info!(
                "Compaction (elide only): tokens {}% — elided {} chars from old tool results",
                token_pct,
                elided
            );
        }
    }

    let did_inline_elide = (is_compact || is_elide) && above_floor && !is_emergency;
    let needs_compaction = messages.len() < pre_trim_len || did_inline_elide;
    let post_trim_len = messages.len();

    CompactionOutcome {
        pre_trim_len,
        post_trim_len,
        needs_compaction,
        wants_background_compaction,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn send_pre_turn_session_notices<W: AsyncWrite + Unpin>(
    tx: &mut W,
    session_id: Option<&String>,
    sessions: &SessionStore,
    history_count: usize,
    this_turn_count: usize,
    session_cost_usd: f64,
    has_untracked_cost: bool,
    compaction: &CompactionOutcome,
) -> Result<()> {
    send_response_split(
        tx,
        Response::SessionInfo {
            message_count: history_count,
            turn_count: this_turn_count,
            session_cost_usd,
            has_untracked_cost,
        },
    )
    .await?;

    if compaction.needs_compaction {
        let ratio = compaction.pre_trim_len as f64 / compaction.post_trim_len.max(1) as f64;
        log::info!(
            "Session {} history compacted: {} → {} messages ({:.1}:1)",
            session_id.map(String::as_str).unwrap_or("-"),
            compaction.pre_trim_len,
            compaction.post_trim_len,
            ratio,
        );
        log_event(
            "compaction",
            serde_json::json!({
                "session": session_id.map(String::as_str).unwrap_or("-"),
                "msgs_before": compaction.pre_trim_len,
                "msgs_after": compaction.post_trim_len,
                "ratio": (ratio * 10.0).round() / 10.0,
            }),
        );
        crate::daemon::stats::record_compaction(compaction.pre_trim_len, compaction.post_trim_len);
        send_response_split(
            tx,
            Response::SystemMsg(format!(
                "↩ Session history compacted ({} → {} messages) — older turns in the session archive",
                compaction.pre_trim_len, compaction.post_trim_len
            )),
        )
        .await?;
    }

    let pending_notice: Option<String> = session_id.and_then(|id| {
        with_sessions(sessions, |store| {
            store
                .get_mut(id)
                .and_then(|e| e.history.pending_compaction_notice.take())
        })
    });
    if let Some(notice) = pending_notice {
        send_response_split(tx, Response::SystemMsg(notice)).await?;
    }
    Ok(())
}

pub(super) struct AssembledAskPrompts {
    pub user_prompt: String,
    pub sys_prompt: String,
    pub is_ghost_session: bool,
    pub cost_attribution: CostAttribution,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn assemble_ask_prompts_off_runtime(
    req: &AskRequest,
    sessions: &SessionStore,
    config: &Config,
    shells: crate::shell::ShellRegistry,
    is_first_turn: bool,
    is_ghost_session_initial: bool,
    effective_prompt_tokens: u32,
    history_count: usize,
    this_turn_count: usize,
    mcp_servers: Vec<crate::mcp::McpServerStatus>,
) -> Result<AssembledAskPrompts> {
    let (req, sessions, config) = (req.clone(), sessions.clone(), config.clone());
    tokio::task::spawn_blocking(move || {
        assemble_ask_prompts(
            &req,
            &sessions,
            &config,
            &shells,
            is_first_turn,
            is_ghost_session_initial,
            effective_prompt_tokens,
            history_count,
            this_turn_count,
            &mcp_servers,
        )
    })
    .await
    .map_err(|e| anyhow::anyhow!("prompt assembly failed: {e}"))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn assemble_ask_prompts(
    req: &AskRequest,
    sessions: &SessionStore,
    config: &Config,
    shells: &crate::shell::ShellRegistry,
    is_first_turn: bool,
    is_ghost_session_initial: bool,
    effective_prompt_tokens: u32,
    history_count: usize,
    this_turn_count: usize,
    mcp_servers: &[crate::mcp::McpServerStatus],
) -> AssembledAskPrompts {
    let safe_query = mask_sensitive(&req.effective_query);
    let inject_snapshot = is_first_turn;

    let ghost_turn_limit: Option<usize> = req.session_id.as_ref().and_then(|id| {
        with_sessions(sessions, |store| {
            let g = store.get(id)?.as_ghost()?;
            let ceiling = config.ghost.max_ghost_turns;
            let limit = if g.config.max_ghost_turns > 0 {
                g.config.max_ghost_turns.min(ceiling)
            } else {
                ceiling
            };
            Some(limit)
        })
    });

    let memory_namespaces_owned = crate::daemon::executor::build_memory_namespaces(
        req.session_id.as_deref(),
        sessions,
        is_ghost_session_initial,
    );
    let memory_namespaces: Vec<&str> = memory_namespaces_owned.iter().map(|s| s.as_str()).collect();
    let (tool_policy_owned, agent_name_owned, is_ghost_session, parent_job_id_owned) = req
        .session_id
        .as_ref()
        .and_then(|id| {
            with_sessions(sessions, |store| {
                let entry = store.get(id)?;
                if let Some(g) = entry.as_ghost() {
                    Some((
                        g.config.tool_policy.clone(),
                        g.config.agent.clone(),
                        true,
                        g.config.parent_job_id.clone(),
                    ))
                } else {
                    Some((None, None, false, None))
                }
            })
        })
        .unwrap_or((None, None, false, None));
    let cost_attribution = CostAttribution {
        agent_name: agent_name_owned
            .clone()
            .unwrap_or_else(|| "chat".to_string()),
        is_ghost: is_ghost_session,
        parent_job_id: parent_job_id_owned,
    };
    let prompt_ctx = PromptCtx {
        config,
        chat_width: req.chat_width,
        safe_query: &safe_query,
        last_prompt_tokens: effective_prompt_tokens,
        history_count,
        this_turn_count,
        ghost_turn_limit,
        inject_snapshot,
        memory_namespaces: &memory_namespaces,
        session_id: req.session_id.as_deref(),
        tool_policy: tool_policy_owned.as_ref(),
        agent_name: agent_name_owned.as_deref(),
        mcp_servers,
    };

    let user_prompt = if is_first_turn {
        crate::daemon::prompt::build_first_turn_prompt_in(&prompt_ctx, shells)
    } else {
        crate::daemon::prompt::build_subsequent_turn_prompt_in(&prompt_ctx, shells)
    };
    let prompt_name = req.prompt_override.as_deref().unwrap_or(&config.ai.role);
    let sys_prompt = crate::config::system_prompt(prompt_name);

    AssembledAskPrompts {
        user_prompt,
        sys_prompt,
        is_ghost_session,
        cost_attribution,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_msg(role: &str, content: &str) -> Message {
        Message {
            role: role.to_string(),
            content: content.to_string(),
            tool_calls: None,
            tool_results: None,
            turn: None,
        }
    }

    #[test]
    fn upsert_state_drop_closes_the_inbox() {
        let (_home, _dir) = crate::test_home();
        let id = "state-drop".to_string();
        crate::daemon::session::write_session_file(&id, &[make_msg("user", "hello")]);
        let sessions = SessionStore::new();
        {
            let state = upsert_ask_session_and_load_state(Some(&id), &sessions);
            let open = with_sessions(&sessions, |store| {
                store
                    .get(id.as_str())
                    .map(|e| e.history.turn_inbox.is_some())
            });
            assert_eq!(open, Some(true), "the turn opened the inbox");
            drop(state);
        }
        let open = with_sessions(&sessions, |store| {
            store
                .get(id.as_str())
                .map(|e| e.history.turn_inbox.is_some())
        });
        assert_eq!(
            open,
            Some(false),
            "dropping the state without finish_turn closes the inbox"
        );
    }

    /// bug-11-1: a session evicted between the warm snapshot and the cold
    /// check must not drop the warm guard inside `with_sessions` — its
    /// `Drop` takes the store itself, which panics on re-entry.
    #[test]
    fn upsert_survives_an_eviction_race() {
        let (_home, _dir) = crate::test_home();
        let id = "evict-race".to_string();
        crate::daemon::session::write_session_file(&id, &[make_msg("user", "hello")]);
        let sessions = SessionStore::new();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let remover = {
            let (sessions, stop, id) = (sessions.clone(), stop.clone(), id.clone());
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    with_sessions(&sessions, |store| {
                        store.remove(id.as_str());
                    });
                    std::thread::yield_now();
                }
            })
        };
        let asker = {
            let (sessions, id) = (sessions.clone(), id.clone());
            std::thread::spawn(move || {
                for _ in 0..20_000 {
                    drop(upsert_ask_session_and_load_state(Some(&id), &sessions));
                }
            })
        };
        let asked = asker.join();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let removed = remover.join();
        assert!(
            asked.is_ok(),
            "the asker never panics while the session is evicted under it"
        );
        assert!(removed.is_ok(), "the remover never panics either");
    }
    #[test]
    fn cold_reload_opens_the_turn_inbox() {
        let (_home, _dir) = crate::test_home();
        let id = "cold-inbox-opens".to_string();
        crate::daemon::session::write_session_file(&id, &[make_msg("user", "hello")]);
        let sessions = SessionStore::new();
        let state = upsert_ask_session_and_load_state(Some(&id), &sessions);
        let resident = with_sessions(&sessions, |store| store.contains_key(id.as_str()));
        assert!(resident, "the cold session is resident after the upsert");
        let inbox_open = with_sessions(&sessions, |store| {
            store
                .get(id.as_str())
                .map(|e| e.history.turn_inbox.is_some())
        });
        assert_eq!(
            inbox_open,
            Some(true),
            "a cold reload opens the turn inbox for the turn it starts"
        );
        assert_eq!(
            state
                .messages
                .iter()
                .map(|m| m.content.as_str())
                .collect::<Vec<_>>(),
            vec!["hello"],
            "the returned messages are the ones on disk"
        );
    }

    #[test]
    fn cold_reload_turn_keeps_a_mid_turn_event() {
        let (_home, _dir) = crate::test_home();
        let id = "cold-inbox-event".to_string();
        crate::daemon::session::write_session_file(&id, &[make_msg("user", "hello")]);
        let sessions = SessionStore::new();
        let state = upsert_ask_session_and_load_state(Some(&id), &sessions);
        with_sessions(&sessions, |store| {
            store
                .get_mut(id.as_str())
                .expect("the cold session is resident")
                .push_event(make_msg("user", "[notice] disk 95%"));
        });
        let mut turn = state.messages.clone();
        turn.push(make_msg("assistant", "done"));
        with_sessions(&sessions, |store| {
            store
                .get_mut(id.as_str())
                .expect("the cold session is resident")
                .finish_turn(turn);
        });
        let contents: Vec<String> = with_sessions(&sessions, |store| {
            store
                .get(id.as_str())
                .expect("the cold session is resident")
                .history
                .messages
                .iter()
                .map(|m| m.content.clone())
                .collect()
        });
        assert!(
            contents.contains(&"[notice] disk 95%".to_string()),
            "the mid-turn event survives finish_turn: {:?}",
            contents
        );
    }
}

#[cfg(test)]
mod off_runtime_tests {
    use super::*;

    /// The assembly logs events, and under test `log_event` demands the
    /// HOME lock on its own thread: this test holds it, and the runtime marks
    /// every thread it starts — the blocking pool included — as holding it.
    #[test]
    fn assemble_off_runtime_matches_the_inline_assembly() {
        let (_home, _dir) = crate::test_home();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .on_thread_start(|| crate::HOLDS_HOME_GUARD.with(|c| c.set(true)))
            .build()
            .unwrap();
        let sessions = SessionStore::new();
        let config = Config::default();
        let req = AskRequest {
            effective_query: "what changed".to_string(),
            session_id: Some("off-runtime".to_string()),
            prompt_override: None,
            chat_width: None,
            skill: None,
            auto: false,
            unattended: false,
        };
        let inline = assemble_ask_prompts(
            &req,
            &sessions,
            &config,
            &crate::shell::ShellRegistry::default(),
            false,
            false,
            1000,
            2,
            3,
            &[],
        );
        let off = rt
            .block_on(assemble_ask_prompts_off_runtime(
                &req,
                &sessions,
                &config,
                crate::shell::ShellRegistry::default(),
                false,
                false,
                1000,
                2,
                3,
                Vec::new(),
            ))
            .expect("off-runtime assembly succeeds in tests");
        // The clock can tick between the two.
        let timeless = |prompt: &str| {
            let (timed, rest): (Vec<_>, Vec<_>) = prompt
                .lines()
                .map(String::from)
                .partition(|line| line.starts_with("[Current time: "));
            assert_eq!(timed.len(), 1, "{prompt}");
            rest
        };
        assert_eq!(
            timeless(&off.user_prompt),
            timeless(&inline.user_prompt),
            "user prompt matches"
        );
        assert_eq!(off.sys_prompt, inline.sys_prompt, "system prompt matches");
        assert_eq!(
            off.is_ghost_session, inline.is_ghost_session,
            "ghost flag matches"
        );
    }
}

#[cfg(test)]
mod role_prompt_tests {
    use super::*;

    #[test]
    fn a_chat_turn_sends_role_then_base() {
        let (_home, _dir) = crate::test_home();
        let sessions = SessionStore::new();
        let config = Config::default();
        let mut req = AskRequest {
            effective_query: "hello".to_string(),
            session_id: Some("roles".to_string()),
            prompt_override: Some("sre".to_string()),
            chat_width: None,
            skill: None,
            auto: false,
            unattended: false,
        };
        let shells = crate::shell::ShellRegistry::default();
        let assembled = assemble_ask_prompts(
            &req,
            &sessions,
            &config,
            &shells,
            false,
            false,
            1000,
            2,
            3,
            &[],
        );
        let sre_role = crate::config::roles::builtin_role_of("sre").unwrap_or_default();
        assert!(
            assembled.sys_prompt.starts_with(sre_role.trim_end()),
            "the sre role's text comes first"
        );
        assert!(
            assembled.sys_prompt.ends_with(crate::config::BASE_PROMPT),
            "the base follows the role"
        );

        req.prompt_override = None;
        let assembled = assemble_ask_prompts(
            &req,
            &sessions,
            &config,
            &shells,
            false,
            false,
            1000,
            2,
            3,
            &[],
        );
        let daemoneye_role = crate::config::roles::builtin_role_of("daemoneye").unwrap_or_default();
        assert!(
            assembled.sys_prompt.starts_with(daemoneye_role.trim_end()),
            "no override and the default config starts with the daemoneye role"
        );
    }

    /// A role switch inside one session changes the next turn's system
    /// prompt and the session's earlier messages stay in what is sent.
    #[test]
    fn a_role_switch_keeps_the_conversation() {
        let (_home, _dir) = crate::test_home();
        let sessions = SessionStore::new();
        let id = "role-switch".to_string();
        let earlier = Message {
            role: "user".to_string(),
            content: "earlier question".to_string(),
            tool_calls: None,
            tool_results: None,
            turn: Some(1),
        };
        with_sessions(&sessions, |store| {
            let mut entry = SessionEntry::new_interactive();
            entry.history.messages = vec![earlier.clone()];
            store.insert(id.clone(), entry);
        });
        let config = Config::default();
        let shells = crate::shell::ShellRegistry::default();
        let base_req = AskRequest {
            effective_query: "next question".to_string(),
            session_id: Some(id),
            prompt_override: None,
            chat_width: None,
            skill: None,
            auto: false,
            unattended: false,
        };

        let mut req = base_req;
        req.prompt_override = Some("sre".to_string());
        let sre_turn = assemble_ask_prompts(
            &req,
            &sessions,
            &config,
            &shells,
            false,
            false,
            1000,
            1,
            2,
            &[],
        );

        req.prompt_override = Some("daemoneye".to_string());
        let daemoneye_turn = assemble_ask_prompts(
            &req,
            &sessions,
            &config,
            &shells,
            false,
            false,
            1000,
            1,
            2,
            &[],
        );

        let sre_role = crate::config::roles::builtin_role_of("sre").unwrap_or_default();
        let daemoneye_role = crate::config::roles::builtin_role_of("daemoneye").unwrap_or_default();
        assert!(
            sre_turn.sys_prompt.starts_with(sre_role.trim_end()),
            "the override names the sre role for its turn"
        );
        assert!(
            daemoneye_turn
                .sys_prompt
                .starts_with(daemoneye_role.trim_end()),
            "the second turn's system prompt starts with the daemoneye role"
        );
        // The override reaches only the system prompt: the session's
        // history, which the next turn sends, is the earlier message still.
        let kept = with_sessions(&sessions, |store| {
            store.get("role-switch").map(|e| e.history.messages.clone())
        })
        .unwrap_or_default();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].content, "earlier question");
    }
}
