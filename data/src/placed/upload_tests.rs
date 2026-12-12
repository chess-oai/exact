//! An in-flight upload whose finite `with` context changes keeps matching its
//! original argument key on both main-thread and worker-placed sources, through
//! progress messages and the final reply (LLP 1016.000 D10).
use super::*;
use exact_kernel::{Kernel, NodeType};
use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode, TypeKind};
use exact_runner::{Message, Response, Runner};
use std::sync::mpsc::Receiver;
use std::time::Duration;

fn send(dispatch: Dispatch) -> Receiver<Outcome> {
    let Dispatch::Run(Work::Later(work)) = dispatch else {
        panic!("an owner turn");
    };
    let (tx, rx) = channel();
    work(Reply::new(move |outcome| {
        tx.send(outcome).unwrap();
    }));
    rx
}

struct Upload {
    asked: Arc<Mutex<Vec<(String, f64)>>>,
    parsed: Arc<Mutex<Vec<(String, f64)>>>,
}

impl DataSource for Upload {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        unreachable!()
    }

    fn answer(&mut self, _: &mut Store, _: &str, args: &[Value]) -> Result<Answer, DataError> {
        self.asked.lock().unwrap().push((
            args[0].as_str().unwrap().to_owned(),
            args[1].as_number().unwrap(),
        ));
        Ok(Answer::stream(
            Request::post_json("https://example.test/upload", "{}").upload_progress(),
        ))
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        let key = args[0].as_str().unwrap().to_owned();
        let ctx = args[1].as_number().unwrap();
        self.parsed.lock().unwrap().push((key, ctx));
        match outcome {
            Outcome::Message(m) if m.event == "exact:progress" => {
                Ok(Answer::Now(Value::str(&format!("progress:{ctx}"))))
            }
            Outcome::Response(_) => Ok(Answer::Now(Value::str(&format!("done:{ctx}")))),
            other => Err(DataError::Unavailable(format!("unexpected: {other:?}"))),
        }
    }
}

fn drain_worker_turns(r: &mut Runner<Placed<Upload>>) -> Option<u64> {
    let mut upload_ticket = None;
    loop {
        let reqs = r.take_requests();
        if reqs.is_empty() {
            return upload_ticket;
        }
        for out in reqs {
            if let Some(token) = out.request.continuation {
                let outcome = send(r.dispatch_work(token))
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
                r.fulfill(out.ticket, outcome).unwrap();
            } else {
                assert!(out.request.upload_progress);
                upload_ticket = Some(out.ticket);
            }
        }
    }
}

#[test]
fn an_in_flight_upload_keeps_its_original_key_across_finite_context_change_on_main_and_worker() {
    for placement in [Placement::Main, Placement::Worker] {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let num = b.primitive(TypeKind::Number);
        let string = b.primitive(TypeKind::String);
        let mut init_ctx = Asm::new();
        init_ctx.number(1.0).simple(Opcode::Return);
        let init_ctx = b.code(init_ctx);
        let ctx = b.slot("ctx", num, init_ctx);
        let key_str = b.str("asset");
        let mut arg0 = Asm::new();
        arg0.str(key_str).simple(Opcode::Return);
        let arg0 = b.code(arg0);
        let mut arg1 = Asm::new();
        arg1.load_slot(ctx).simple(Opcode::Return);
        let arg1 = b.code(arg1);
        let _ = b.source("upload", &[string, num], string);
        b.resource("up", "upload", &[arg0, arg1], string, None);

        let mut bump = Asm::new();
        bump.number(2.0)
            .store_slot(ctx)
            .simple(Opcode::Unit)
            .simple(Opcode::Return);
        let bump = b.code(bump);
        b.action("bump", &[], &[ctx], bump);
        b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let mut plan = b.finish().unwrap();
        plan.resources[0].context = 1;

        let asked = Arc::new(Mutex::new(Vec::new()));
        let parsed = Arc::new(Mutex::new(Vec::new()));
        let mut placed = Placed::new(
            Upload {
                asked: asked.clone(),
                parsed: parsed.clone(),
            },
            placement,
        );
        placed.activate().unwrap();
        let mut r = Runner::boot(
            plan,
            placed,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let ticket = drain_worker_turns(&mut r).expect("upload request");

        // Start upload, then change finite `with` context while it is in flight.
        r.fulfill(ticket, Outcome::Message(Message::upload_start()))
            .unwrap();
        r.act("bump", vec![]).unwrap();
        assert!(
            r.take_requests().is_empty(),
            "{placement:?}: must not re-ask"
        );

        // Progress message and final reply must both parse at the original asked context (1.0).
        r.fulfill(ticket, Outcome::Message(Message::upload_progress(50, 100)))
            .unwrap();
        drain_worker_turns(&mut r);
        assert_eq!(
            r.resource("up"),
            Some(&Value::str("progress:1")),
            "{placement:?}: progress must parse with asked context"
        );

        r.fulfill(
            ticket,
            Outcome::Response(Response {
                status: 201,
                headers: vec![],
                body: vec![],
            }),
        )
        .unwrap();
        drain_worker_turns(&mut r);
        assert_eq!(
            r.resource("up"),
            Some(&Value::str("done:1")),
            "{placement:?}: final reply must match original worker key and parse with asked context"
        );
        assert!(r.failed_resources().is_empty(), "{placement:?}");
        assert_eq!(
            r.resource_args("up"),
            Some([Value::str("asset"), Value::Number(2.0)].as_slice()),
            "{placement:?}: ended upload stands at current context args"
        );

        let original = ("asset".to_owned(), 1.0);
        assert_eq!(
            *asked.lock().unwrap(),
            vec![original.clone()],
            "{placement:?}"
        );
        assert_eq!(
            *parsed.lock().unwrap(),
            vec![original.clone(), original],
            "{placement:?}"
        );
    }
}
