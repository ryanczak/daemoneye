//! Ingress validation: client-supplied names that become paths under the
//! daemon's config directory are checked before the request is dispatched.

use crate::ipc::{PROTOCOL_VERSION, Request};
use crate::util::validate_path_name;

fn check(kind: &str, name: &str) -> Option<String> {
    validate_path_name(kind, name).err()
}

/// Returns an error when a request carries an IPC protocol that is neither
/// `0` (the client predates protocol versioning) nor this daemon's own
/// `PROTOCOL_VERSION`. Checked at the single IPC ingress point.
pub fn ingress_protocol_error(req: &Request) -> Option<String> {
    let client_protocol = match req {
        Request::Ask { protocol, .. } | Request::ChatAttach { protocol, .. } => *protocol,
        _ => return None,
    };
    if client_protocol == 0 || client_protocol == PROTOCOL_VERSION {
        return None;
    }
    Some(format!(
        "this client speaks IPC protocol {client_protocol}, but the daemon (daemoneye {}) \
         speaks protocol {PROTOCOL_VERSION}: restart the daemon (daemoneye stop, then \
         daemoneye daemon) so both run the same binary",
        env!("CARGO_PKG_VERSION")
    ))
}

/// Returns an error when a client-supplied name that will be joined into a
/// path fails `validate_path_name`. Session ids and prompt names are checked
/// here, at the single IPC ingress point.
pub fn ingress_name_error(req: &Request) -> Option<String> {
    match req {
        Request::Ask {
            session_id, prompt, ..
        } => {
            if let Some(id) = session_id
                && let Some(e) = check("session id", id)
            {
                return Some(e);
            }
            if let Some(p) = prompt
                && let Some(e) = check("prompt name", p)
            {
                return Some(e);
            }
            None
        }
        Request::SaveSession {
            session_id, name, ..
        }
        | Request::LoadSession {
            session_id, name, ..
        } => check("session id", session_id).or_else(|| check("session id", name)),
        Request::SetModel { session_id, .. }
        | Request::ListModels { session_id }
        | Request::QueryLimits { session_id }
        | Request::Cancel { session_id }
        | Request::HandOffNow { session_id }
        | Request::ChatAttach { session_id, .. } => check("session id", session_id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Request;

    fn ask(session_id: Option<&str>, prompt: Option<&str>) -> Request {
        Request::Ask {
            query: "q".into(),
            session_id: session_id.map(str::to_string),
            prompt: prompt.map(str::to_string),
            chat_width: None,
            skill: None,
            protocol: crate::ipc::PROTOCOL_VERSION,
            auto: false,
            unattended: false,
        }
    }

    #[test]
    fn ingress_refuses_traversing_names() {
        assert!(
            ingress_name_error(&ask(Some("../x"), None)).is_some(),
            "Ask with a traversing session_id must be refused"
        );
        assert!(
            ingress_name_error(&ask(Some("266f80f28f5db7e6"), Some("../config"))).is_some(),
            "Ask with a traversing prompt must be refused"
        );
        let set_model_bad = Request::SetModel {
            session_id: "a/b".into(),
            model: "m".into(),
        };
        assert!(
            ingress_name_error(&set_model_bad).is_some(),
            "SetModel with a path separator in session_id must be refused"
        );
    }

    #[test]
    fn ingress_accepts_the_ids_the_daemon_and_cli_mint() {
        assert!(
            ingress_name_error(&ask(Some("266f80f28f5db7e6"), None)).is_none(),
            "a 16-hex session id must pass"
        );
        assert!(
            ingress_name_error(&ask(
                Some("3f2a9c1e-7b4d-4e8a-9f00-12ab34cd56ef"),
                Some("sre")
            ))
            .is_none(),
            "a UUID session id with prompt 'sre' must pass"
        );
        assert!(
            ingress_name_error(&ask(None, None)).is_none(),
            "Ask without a session id must pass"
        );
        assert!(
            ingress_name_error(&Request::Status).is_none(),
            "Status carries no names and must pass"
        );
    }

    #[test]
    fn a_mismatched_protocol_is_refused_with_both_versions() {
        let ask_bad = Request::Ask {
            query: "q".into(),
            session_id: None,
            prompt: None,
            chat_width: None,
            skill: None,
            protocol: 99,
            auto: false,
            unattended: false,
        };
        let msg =
            ingress_protocol_error(&ask_bad).expect("an Ask with protocol 99 must be refused");
        assert!(
            msg.contains("protocol 99"),
            "names the client's protocol: {msg}"
        );
        assert!(
            msg.contains("protocol 2"),
            "names the daemon's protocol: {msg}"
        );
        assert!(msg.contains("daemoneye stop"), "names the restart: {msg}");
        let attach_bad = Request::ChatAttach {
            session_id: "266f80f28f5db7e6".into(),
            protocol: 99,
        };
        let msg = ingress_protocol_error(&attach_bad)
            .expect("a ChatAttach with protocol 99 must be refused");
        assert!(
            msg.contains("protocol 99"),
            "names the client's protocol: {msg}"
        );
        assert!(
            msg.contains("protocol 2"),
            "names the daemon's protocol: {msg}"
        );
        assert!(msg.contains("daemoneye stop"), "names the restart: {msg}");
    }

    #[test]
    fn a_pre_versioning_client_is_accepted() {
        for req in [
            ask_protocol(0),
            ask_protocol(crate::ipc::PROTOCOL_VERSION),
            Request::ChatAttach {
                session_id: "266f80f28f5db7e6".into(),
                protocol: 0,
            },
            Request::ChatAttach {
                session_id: "266f80f28f5db7e6".into(),
                protocol: crate::ipc::PROTOCOL_VERSION,
            },
            serde_json::from_str::<Request>(r#"{"Ask": {"query": "q", "chat_width": null}}"#)
                .expect("an old-client Ask without a protocol key parses"),
        ] {
            assert!(
                ingress_protocol_error(&req).is_none(),
                "protocol 0 or the current protocol must be accepted"
            );
        }
        match serde_json::from_str::<Request>(r#"{"Ask": {"query": "q", "chat_width": null}}"#)
            .expect("the old-client Ask parses")
        {
            Request::Ask { protocol, .. } => assert_eq!(protocol, 0, "missing reads as 0"),
            other => panic!("wrong variant: {other:?}"),
        }
    }

    fn ask_protocol(protocol: u32) -> Request {
        Request::Ask {
            query: "q".into(),
            session_id: None,
            prompt: None,
            chat_width: None,
            skill: None,
            protocol,
            auto: false,
            unattended: false,
        }
    }
}
