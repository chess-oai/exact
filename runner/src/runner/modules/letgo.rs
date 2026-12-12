//! A data-code call of a module's send is let go with the request that
//! made it (LLP 1133.035 D16 item 4). A Contract send forwarded to an
//! implementation carries a number that `cancel` names when it is let go
//! (LLP 1133.016 D15 item 2, `bound.rs`); a data-code call's body gets one
//! as the request it travels in is handed out, so the same bookkeeping
//! covers it, and a call the substitute or the agent holds for its value
//! is retired when that request is no longer in flight: the answer that made it is no
//! longer kept, and a write it started never settles against a later tag.

use super::super::{DataSource, Runner};
use super::{Json, Waits};
use crate::request::Request;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// The data-code calls held for the agent, each by its held token: the
/// request that made it. `dropped` keeps tokens whose owning request left
/// while the call waited on a permission prompt, so granting that permission
/// releases the call instead of issuing a value ticket or claiming an arrival.
#[derive(Default)]
pub(in crate::runner) struct LetGo {
    held: BTreeMap<u64, u64>,
    dropped: BTreeSet<u64>,
}

impl LetGo {
    /// Whether pending request `ticket` is waiting on a currently held data-code module call.
    pub(super) fn holds_ticket(&self, ticket: u64, held: &[super::Held]) -> bool {
        self.held
            .iter()
            .any(|(token, &t)| t == ticket && held.iter().any(|h| h.token == *token))
    }

    /// Forget a held data-code call once its token is released.
    pub(super) fn release(&mut self, token: u64) {
        self.held.remove(&token);
        self.dropped.remove(&token);
    }
}

impl<D: DataSource> Runner<D> {
    /// `request`, about to be handed out, numbered when it is data code's
    /// call of one of this plan's module sends that has no number yet.
    pub(super) fn number_data_call_linked(&mut self, request: &mut Request) {
        if !request.is_native() {
            return;
        }
        let Ok(v) = serde_json::from_slice::<Json>(&request.body) else {
            return;
        };
        if v["send"].as_str().is_none() || !v["request"].is_null() {
            return;
        }
        let Some(row) = self.called(&request.body) else {
            return;
        };
        self.extensions.requests += 1;
        let exact = self.exact_capture_numbers(&row, false);
        let mut v = if exact {
            super::bound::parse_json(&request.body, true).unwrap_or(v)
        } else {
            v
        };
        v["request"] = json!(self.extensions.requests);
        request.body = v.to_string().into_bytes();
    }

    /// Data-code call `body` is held under `token`: kept beside the request
    /// in flight that carries it.
    pub(super) fn note_data_hold(&mut self, token: u64, body: &[u8]) {
        let Ok(v) = serde_json::from_slice::<Json>(body) else {
            return;
        };
        let Some(n) = v["request"].as_u64() else {
            return;
        };
        let ticket = (self.extensions.sent.iter()).find(|(_, (_, m))| *m == n);
        if let Some((&ticket, _)) = ticket {
            self.extensions.letgo.held.insert(token, ticket);
        }
    }

    /// Whether held data-code call `token` has already been let go by its
    /// owning request (either swept earlier or no longer in `self.pending`).
    pub(super) fn data_call_let_go(&self, token: u64) -> bool {
        self.extensions.letgo.dropped.contains(&token)
            || self
                .extensions
                .letgo
                .held
                .get(&token)
                .is_some_and(|ticket| !self.pending.contains_ticket(*ticket))
    }

    /// Release held data-code call `token` with its `stopped`, else `cancel`,
    /// else `AbortError`.
    pub(super) fn release_let_go(&mut self, token: u64, row: &exact_plan::ModulesRow) {
        let substitute = self.substitute(row);
        let cancel = match (&substitute["stopped"], &substitute["cancel"]) {
            (Json::Null, Json::Null) => json!({ "error": "AbortError" }),
            (Json::Null, cancel) | (cancel, _) => cancel.clone(),
        };
        self.log(format!("{}: its call was let go", self.key(row)));
        self.release(token, cancel);
    }

    /// Each held data-code call whose request is no longer in flight:
    /// retired with its ticket, its reply answered with its `stopped`
    /// (a scan let go is stopped, LLP 1133.035 §6), else its `cancel`.
    pub(super) fn let_go_data_calls(&mut self) {
        let gone: Vec<u64> = (self.extensions.letgo.held.iter())
            .filter(|(_, t)| !self.pending.contains_ticket(**t))
            .map(|(token, _)| *token)
            .collect();
        for token in gone {
            self.extensions.letgo.held.remove(&token);
            let Some((waits, hold, source)) = (self.extensions.held.iter())
                .find(|h| h.token == token)
                .map(|h| (h.waits, h.hold, h.source.clone()))
            else {
                continue;
            };
            // Only a call waiting on its value is retired immediately: a
            // ceremony runs to its end and its reply is disposed of (LLP
            // 1133.016 D11), and a permission's ticket stays for the person to
            // answer, remembering that the call itself was let go.
            match waits {
                Waits::Value => {
                    let row = self.module_row(&source);
                    self.retire_hold(hold);
                    self.release_let_go(token, &row);
                }
                Waits::Permission => {
                    self.extensions.letgo.dropped.insert(token);
                }
                _ => {}
            }
        }
        let ext = &mut *self.extensions;
        let held = &ext.held;
        (ext.letgo.held).retain(|token, _| held.iter().any(|h| h.token == *token));
        (ext.letgo.dropped).retain(|token| held.iter().any(|h| h.token == *token));
    }
}

#[cfg(test)]
mod tests {
    use crate::request::{Dispatch, Request, Work};
    use crate::{DataError, DataSource, HoldAnswer, Runner, Value};
    use exact_kernel::{Kernel, NodeType};
    use exact_plan::{builder::PlanBuilder, TypeKind};

    struct HoldData;

    impl DataSource for HoldData {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource("unused".into()))
        }
    }

    #[test]
    fn held_data_code_module_send_counts_as_held_for_agent_until_released() {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let string = b.primitive(TypeKind::String);
        let source = b.source("openBrowser", &[], string);
        b.module(
            source,
            ("in-app-browser", "@exact/in-app-browser"),
            "openBrowser",
            true,
            false,
            "never",
            "",
            r#"{"choose":{"ticket":"browser","choices":["dismissed","opened"],"typed":false}}"#,
        );
        b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let plan = b.finish().unwrap();
        let mut r = Runner::boot_stored(
            plan,
            HoldData,
            Kernel::with_monospace(),
            vec![],
            Default::default(),
            "/",
        )
        .unwrap();

        let body = br#"{"extension":"in-app-browser","send":"openBrowser","args":{"url":"https://example.com"}}"#.to_vec();
        let mut req = Request::native(body);
        // Simulate append_request numbering and recording a data-code send on ticket 77.
        r.number_data_call(&mut req);
        r.note_send(77, &req.body);
        assert!(!r.holds_data_request(77));

        let Some(Dispatch::Run(Work::Later(_))) = r.module_call(&req) else {
            panic!("expected agent hold on openBrowser choose ticket");
        };
        assert!(
            r.holds_data_request(77),
            "pending data-code request waiting on a held module call must count as held for agent"
        );
        let hold_ticket = r.device_holds[0].ticket;
        r.answer_hold(hold_ticket, &HoldAnswer::Choice("dismissed".into()))
            .unwrap();
        assert!(
            !r.holds_data_request(77),
            "releasing the hold must clear holds_data_request so clock data waits for the data call to finish"
        );
    }

    #[test]
    fn data_call_let_go_while_waiting_on_permission_is_released_without_taking_value_ticket_or_replacing_live_write(
    ) {
        let arrival = r#"{"permission":{"name":"nfc","status":"nfcStatus","field":"state","denied":"NotAllowedError"},"arrival":{"field":"field","from":"tags","status":"nfcStatus","scan":"scan","write":"write","lock":"makeReadOnly","reading":"reading","readingerror":"readingerror"}}"#;
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let string = b.primitive(TypeKind::String);
        let lock_src = b.source("lockTag", &[], string);
        b.module(
            lock_src,
            ("nfc", "@exact/nfc"),
            "makeReadOnly",
            true,
            false,
            "always",
            "",
            arrival,
        );
        let write_src = b.source("writeTag", &[], string);
        b.module(
            write_src,
            ("nfc", "@exact/nfc"),
            "write",
            true,
            false,
            "always",
            "",
            arrival,
        );
        b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let plan = b.finish().unwrap();
        let mut r = Runner::boot_stored(
            plan,
            HoldData,
            Kernel::with_monospace(),
            vec![],
            Default::default(),
            "/",
        )
        .unwrap();

        // First (live) arrival lock waits on NFC permission (person-origin call).
        let app = crate::runner::provenance::Cause::person();
        let live_msg = br#"{"extension":"nfc","send":"makeReadOnly","args":{}}"#.to_vec();
        let live_req = Request::native(live_msg);
        let Some(Dispatch::Run(Work::Later(live_work))) =
            r.as_cause(app, |r| r.module_call(&live_req))
        else {
            panic!("expected permission hold for live lock");
        };
        let (live_tx, live_rx) = std::sync::mpsc::channel();
        live_work(crate::request::Reply::new(move |out| {
            let _ = live_tx.send(out);
        }));
        assert_eq!(r.device_holds.len(), 1);
        let perm_hold = r.device_holds[0].ticket;

        // Second (data-code) write waits on the same NFC permission (numbered onto ticket 77).
        let msg = br#"{"extension":"nfc","send":"write","args":{"message":{"records":[{"recordType":"text","data":"old"}]}}}"#.to_vec();
        let mut dropped_req = Request::native(msg);
        r.number_data_call(&mut dropped_req);
        r.note_send(77, &dropped_req.body);
        let Some(Dispatch::Run(Work::Later(dropped_work))) =
            r.as_cause(app, |r| r.module_call(&dropped_req))
        else {
            panic!("expected permission hold for dropped write");
        };
        let (dropped_tx, dropped_rx) = std::sync::mpsc::channel();
        dropped_work(crate::request::Reply::new(move |out| {
            let _ = dropped_tx.send(out);
        }));
        assert_eq!(r.device_holds.len(), 1);

        // Ticket 77 leaves `r.pending`: let-go remembers the dropped token while keeping the permission hold.
        r.let_go_data_calls();
        assert_eq!(r.device_holds.len(), 1, "permission hold stays for person");
        assert!(dropped_rx.try_recv().is_err());

        // Granting permission moves live lock to Waits::Value, and releases dropped write without
        // issuing a value ticket or calling arrival_claimed to replace the live lock.
        r.answer_hold(perm_hold, &HoldAnswer::Choice("allow".into()))
            .unwrap();
        let dropped_out = dropped_rx.try_recv().expect("dropped call must release");
        let crate::Outcome::Response(resp) = dropped_out else {
            panic!("expected refusal response, got {dropped_out:?}");
        };
        assert!(
            std::str::from_utf8(&resp.body)
                .unwrap()
                .contains("AbortError"),
            "{}",
            String::from_utf8_lossy(&resp.body)
        );
        assert!(
            live_rx.try_recv().is_err(),
            "live lock must stay waiting for a tag instead of being replaced by the dropped write"
        );
        assert_eq!(
            r.device_holds.len(),
            1,
            "only the live lock should hold a value ticket"
        );
        assert!(r
            .journal()
            .any(|line| line.ends_with("nfc.write: its call was let go")));
    }
}
