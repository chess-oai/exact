//! A turn's store writes, applied to the runner's store as Hermes makes them:
//! even when the answer then throws or answers outside its shape. What a
//! refused commit keeps of them is the runner's (LLP 1146 §2.3).
use super::unavailable;
use exact_js_value::json::Json;
use exact_runner::{DataError, Store};

/// Apply `turn`'s writes (`[name, value, durable, before]`) in order, and say
/// which stand. The realm marks `before` on what an answer's first turn wrote
/// before its first `await`: the asking commit's, which asks no failed reader
/// again. What follows that `await` a browser writes outside every commit, so
/// it stands and asks them ([`Store::continue_answer`]); a resumed turn marks
/// nothing. A realm runs even a first turn at dispatch, so the asking commit
/// saw the answer in flight and stood, as the JS target's stands for an
/// answer's promise, value or rejection (LLP 1027.000 D3): what the turn wrote
/// before that `await` stands too, unless the realm itself failed.
pub(crate) fn apply(store: &mut Store, turn: &Json) -> Result<(), DataError> {
    let writes = turn["writes"].as_array().map_or(&[][..], Vec::as_slice);
    let before = writes.iter().take_while(|write| write[3] == true).count();
    let (asking, after) = writes.split_at(before);
    if after.iter().any(|write| write[3] == true) {
        return Err(unavailable(
            "a write made before the answer's first await follows one made after it",
        ));
    }
    for write in asking {
        apply_one(store, write)?;
    }
    store.continue_answer();
    for write in after {
        apply_one(store, write)?;
    }
    if turn["error"].is_null() {
        store.stand_writes();
    }
    Ok(())
}

fn apply_one(store: &mut Store, write: &Json) -> Result<(), DataError> {
    let name = write[0]
        .as_str()
        .ok_or_else(|| unavailable("invalid store write"))?;
    let durable = write[2].as_bool() == Some(true);
    if let Some(value) = write[1].as_str() {
        if durable {
            store.set_durable(name, value)?;
        } else {
            store.set(name, value)?;
        }
    } else if write[1].is_null() {
        if durable {
            store.forget_durable(name)?;
        } else {
            store.forget(name)?;
        }
    } else {
        return Err(unavailable("invalid store value"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_js_value::json;

    fn turn(text: &str) -> Json {
        json::parse(text.as_bytes()).unwrap()
    }

    /// What a first turn wrote before its first `await` is the asking
    /// commit's, which stood: it stands unless the realm failed, and asks no
    /// failed reader again. What any turn wrote after an `await` stands
    /// whatever its commit does (made again after a refusal), and asks them.
    #[test]
    fn writes_before_the_first_await_are_the_asking_commit_s() {
        let grants = "secret.keep a\nsecret.keep b";
        let cases = [
            // a resumed turn: every write follows an `await`
            (r#"{"tag":2,"writes":[["a","1"],["b","2"]]}"#, true, 0),
            (r#"{"error":"lost","writes":[["a","1"]]}"#, false, 0),
            // a first turn that wrote on both sides of its first `await`
            (
                r#"{"tag":2,"writes":[["a","1",null,true],["b","2"]]}"#,
                true,
                1,
            ),
            (
                r#"{"tag":0,"writes":[["a","1",null,true],["b","2"]]}"#,
                true,
                1,
            ),
            (
                r#"{"error":"lost","writes":[["a","1",null,true],["b","2"]]}"#,
                false,
                1,
            ),
            // one that never went past an `await`
            (r#"{"tag":0,"writes":[["a","1",null,true]]}"#, true, 1),
        ];
        for (text, stands, continued) in cases {
            let mut store = Store::new(grants, []);
            apply(&mut store, &turn(text)).unwrap();
            assert_eq!(store.take_stand_writes(), stands, "{text}");
            let at = store.take_continued().map(|(_, at)| at);
            assert_eq!(at, Some(continued), "{text}");
            assert_eq!(store.get("a"), Some("1"), "{text}");
        }
        let mut store = Store::new(grants, []);
        let crossed = turn(r#"{"tag":2,"writes":[["a","1"],["b","2",null,true]]}"#);
        assert!(apply(&mut store, &crossed).is_err());
    }

    /// An answer outside its shape fails only its resource, so a first turn's
    /// writes stand on both sides of its first `await` (expo/exact#3771).
    #[test]
    fn a_first_turn_s_writes_stand_when_its_answer_is_outside_its_shape() {
        let mut module = crate::Module::new("test", "", "revision");
        module.ready = true;
        let number = (vec![], crate::Shape::Number);
        module.signatures.insert("source".into(), number);
        let mut store = Store::new("secret.keep a\nsecret.keep b", []);
        let text = r#"{"tag":0,"value":"one","writes":[["a","1",null,true],["b","2"]]}"#;
        let answer = module.step(&mut store, "source", String::new(), text.as_bytes());
        let code = exact_runner::failure::FailureCode::Shape;
        assert!(
            matches!(answer, Err(DataError::Failed(c, ..)) if c == code),
            "{answer:?}"
        );
        assert!(store.take_stand_writes());
        assert_eq!(store.take_continued().map(|(_, at)| at), Some(1));
        assert_eq!((store.get("a"), store.get("b")), (Some("1"), Some("2")));
    }
}
