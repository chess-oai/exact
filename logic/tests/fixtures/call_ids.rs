//! A source that parks each call under `store.call()` (expo/exact#3534).
//! `chain(url, tag)` reads storage, fetches `url` and writes storage;
//! `keep(url, tag)` fetches and writes, and two of its calls ask equal
//! requests. Each answers `<target>:<call>:<tag>:<body>`, or fails a reply
//! whose call it never parked as `unknown call <id>`. `cont`, `feed` and
//! `dispatch` log the call id each of their turns sees.
use exact_runner::{
    Answer, CacheMode, DataError, DataSource, Dispatch, InFlight, Outcome, Request, Store, Target,
    Value, Work,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

struct Turn;
impl exact_runner::HostWork for Turn {}

enum Stage {
    Read,
    Fetch,
    Write,
}

#[derive(Default)]
pub struct CallIds {
    /// Each parked call's stage and its answer so far.
    parked: HashMap<u64, (Stage, String)>,
    /// `<turn>:<call id>`, one per turn of `feed` and per `dispatch`.
    pub log: Arc<Mutex<Vec<String>>>,
    /// Sorted surviving call ids received by each [`DataSource::forgotten`] call.
    pub forgotten_log: Arc<Mutex<Vec<Vec<u64>>>>,
    /// `replace` forgets every parked call, as a replaced instance has; a
    /// module's `replace` answers over the message limit instead, which
    /// replaces its instance.
    pub reset_on_replace: bool,
}

impl CallIds {
    fn log(&self, turn: &str, call: Option<u64>) {
        self.log.lock().unwrap().push(format!("{turn}:{call:?}"));
    }
}

fn unavailable(why: &str) -> DataError {
    DataError::Unavailable(why.into())
}

fn file(op: &str, more: &str) -> Request {
    let json =
        format!(r#"{{"version":1,"op":"{op}","args":{{"path":"app:/data/note.txt"{more}}}}}"#);
    Request::storage(json.into_bytes())
}

fn get(args: &[Value]) -> Request {
    Request::get(args[0].as_str().unwrap()).cache(CacheMode::NoStore)
}

impl DataSource for CallIds {
    fn app_id(&self) -> &str {
        "test.callids"
    }
    fn grants(&self) -> &str {
        "net.fetch local-network development\nfs.read app:/data\nfs.write app:/data"
    }
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::str("bake placeholder"))
    }
    fn answer_for(
        &mut self,
        _: Target,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        let (stage, request) = match source {
            "guard" => return Ok(Answer::Now(Value::str("ok"))),
            "parked" => {
                let mut ids: Vec<u64> = self.parked.keys().copied().collect();
                ids.sort_unstable();
                return Ok(Answer::Now(Value::str(&format!("{ids:?}"))));
            }
            "forgottenCount" => {
                let n = self.forgotten_log.lock().unwrap().len();
                return Ok(Answer::Now(Value::str(&n.to_string())));
            }
            "cont" => return Ok(Answer::Later(Request::continuation::<Turn>(1))),
            "feed" => {
                self.log("ask", store.call());
                let events = Request::get("http://127.0.0.1/events");
                return Ok(Answer::stream(events));
            }
            "replace" if self.reset_on_replace => {
                self.parked.clear();
                return Err(DataError::Interface("replaced".into()));
            }
            "replace" => {
                let over = vec![0; exact_runner::MAX_HOST_WORK_BYTES];
                return Ok(Answer::Later(Request::storage(over)));
            }
            "chain" => (Stage::Read, file("fs.readFile", "")),
            "keep" => (Stage::Fetch, get(args)),
            _ => return Err(DataError::UnknownSource(source.into())),
        };
        let call = store.call().ok_or_else(|| unavailable("no call id"))?;
        let tag = args[1].as_str().unwrap_or_default().to_string();
        self.parked.insert(call, (stage, tag));
        Ok(Answer::Later(request))
    }
    fn parse_for(
        &mut self,
        target: Target,
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        if source == "cont" {
            return Ok(Answer::Now(Value::str(&format!("{:?}", store.call()))));
        }
        if source == "feed" {
            // A "yield" frame's mapper call waits for a turn of its own.
            let (turn, answer) = match outcome {
                Outcome::Message(m) if m.data == "yield" => {
                    ("frame1", Answer::Later(Request::continuation::<Turn>(2)))
                }
                Outcome::Message(_) => ("frame2", Answer::Now(Value::str("done2"))),
                _ => ("turn", Answer::Now(Value::str("done1"))),
            };
            self.log(turn, store.call());
            return Ok(answer);
        }
        let call = store.call().ok_or_else(|| unavailable("no call id"))?;
        let Some((stage, answer)) = self.parked.get_mut(&call) else {
            return Err(unavailable(&format!("unknown call {call}")));
        };
        match (&*stage, outcome) {
            (Stage::Read, Outcome::Storage(_)) => {
                *stage = Stage::Fetch;
                Ok(Answer::Later(get(args)))
            }
            (Stage::Fetch, Outcome::Response(r)) => {
                let body = String::from_utf8_lossy(&r.body);
                *answer = format!("{}:{call}:{answer}:{body}", target.text());
                *stage = Stage::Write;
                Ok(Answer::Later(file(
                    "fs.writeFile",
                    &format!(r#","text":"{answer}""#),
                )))
            }
            (Stage::Write, Outcome::Storage(reply)) => {
                let reply = String::from_utf8_lossy(&reply);
                if reply.contains("\"error\"") {
                    return Err(unavailable(&format!("storage write: {reply}")));
                }
                let (_, answer) = self.parked.remove(&call).unwrap();
                Ok(Answer::Now(Value::str(&answer)))
            }
            _ => Err(unavailable("unexpected outcome")),
        }
    }
    fn forgotten(&mut self, _: &Store, in_flight: &[InFlight<'_>]) {
        let live: HashSet<u64> = in_flight.iter().filter_map(|f| f.call).collect();
        self.parked.retain(|id, _| live.contains(id));
        let mut ids: Vec<u64> = live.into_iter().collect();
        ids.sort_unstable();
        self.forgotten_log.lock().unwrap().push(ids);
    }
    fn dispatch(&mut self, _: u64, store: &Store) -> Dispatch {
        self.log("dispatch", store.call());
        Dispatch::Run(Work::Now(Box::new(|| Outcome::Storage(vec![]))))
    }
}

#[cfg(not(test))]
exact_logic_abi::export!(CallIds, CallIds::default());
