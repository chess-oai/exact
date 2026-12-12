//! Reading and completing a module's answer: an error answer's code
//! (`error_code`); a field it left out, by its declaration (`fill`; by its
//! shape, the core's `absent_is_none`); a permission's state written into a
//! status at its path (`set_path`).

use exact_plan::{ModulesRow, Plan, Value};
use serde_json::{json, Map, Value as Json};

/// Whether `value` contains any non-finite `Value::Number` (`NaN`, `±Infinity`).
pub(super) fn has_non_finite_number(value: &Value) -> bool {
    let mut stack = vec![value];
    while let Some(v) = stack.pop() {
        match v {
            Value::Number(n) if !n.is_finite() => return true,
            Value::Option(Some(inner)) => stack.push(inner),
            Value::List(items) | Value::Record(items) => stack.extend(items.iter()),
            _ => {}
        }
    }
    false
}

/// A Contract module call's options record as JSON, plus the top-level option
/// names that carried a non-finite number (so a single non-finite field does
/// not drop the rest of the record to `{}` and checks still see it was given).
pub(super) fn encode_args(plan: &Plan, row: &ModulesRow, args: &[Value]) -> (Json, Vec<String>) {
    let source = &plan.sources[row.source.0 as usize];
    let (Some(arg), Some(param)) = (
        args.first(),
        plan.source_params.get(source.params.start as usize),
    ) else {
        return (json!({}), Vec::new());
    };
    let Ok(shape) = exact_js_value::Shape::from_plan(plan, param.ty) else {
        return (json!({}), Vec::new());
    };
    if let (Value::Record(values), exact_js_value::Shape::Record(fields)) = (arg, &shape) {
        if values.len() == fields.len() {
            let mut map = Map::with_capacity(fields.len());
            let mut non_finite = Vec::new();
            for ((name, field_shape), value) in fields.iter().zip(values.iter()) {
                match exact_js_value::to_json(value, field_shape) {
                    Ok(v) => {
                        map.insert(name.clone(), v);
                    }
                    Err(_) => {
                        if has_non_finite_number(value) {
                            non_finite.push(name.clone());
                        }
                        map.insert(name.clone(), Json::Null);
                    }
                }
            }
            return (Json::Object(map), non_finite);
        }
    }
    let json = exact_js_value::to_json(arg, &shape).unwrap_or(json!({}));
    (json, Vec::new())
}

/// Top-level option names marked non-finite by a generated data-code binding
/// before `JSON.stringify` turned them into `null`.
pub(super) fn wire_non_finite(body: &Json) -> Vec<String> {
    body["exact:nonFinite"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .map(str::to_owned)
        .collect()
}

/// The code of an error answer, `{"error": "POSITION_UNAVAILABLE"}`, which
/// may say more in a `message`.
/// Each platform's own code may travel beside it (`apple`, `android`; LLP
/// 1133.011 D1). An answer with any other key is a value.
pub(super) fn error_code(json: &Json) -> Option<&str> {
    let object = json.as_object()?;
    let only =
        (object.keys()).all(|k| matches!(k.as_str(), "error" | "message" | "apple" | "android"));
    only.then(|| object.get("error")?.as_str())?
}

/// Set `path` (`coords.accuracy`) in `value` to `filler` where it is absent.
pub(super) fn fill(value: &mut Json, path: &str, filler: Json) {
    fill_with(value, path, &|_| Some(filler.clone()));
}

/// [`fill`] with what `made` makes of the object the path ends in; a part
/// `list[]` fills each entry of that list.
pub(super) fn fill_with(
    value: &mut Json,
    path: &str,
    made: &dyn Fn(&Map<String, Json>) -> Option<Json>,
) {
    let (part, rest) = path
        .split_once('.')
        .map_or((path, None), |(p, r)| (p, Some(r)));
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if let Some(list) = part.strip_suffix("[]") {
        let entries = object.get_mut(list).and_then(Json::as_array_mut);
        for entry in entries.into_iter().flatten() {
            fill_with(entry, rest.unwrap_or_default(), made);
        }
        return;
    }
    match rest {
        None if !object.contains_key(part) => {
            if let Some(filler) = made(object) {
                object.insert(part.to_owned(), filler);
            }
        }
        None => {}
        Some(rest) => {
            let next = (object.entry(part)).or_insert_with(|| Json::Object(Map::new()));
            fill_with(next, rest, made);
        }
    }
}

/// Set `path` in `value` to `to` where every record before its last part
/// exists: a path into a record this target's status leaves out sets nothing.
pub(super) fn set_path(value: &mut Json, path: &str, to: Json) {
    let (parents, last) = path.rsplit_once('.').unwrap_or(("", path));
    let parent = parents
        .split('.')
        .filter(|p| !p.is_empty())
        .try_fold(value, |at, part| at.get_mut(part));
    if let Some(object) = parent.and_then(Json::as_object_mut) {
        object.insert(last.into(), to);
    }
}

#[cfg(test)]
mod tests {
    use super::error_code;
    use serde_json::{json, Value as Json};

    /// Android's language model refuses a prompt made in the background
    /// with the first text (`BackgroundTest`, packages/language-model/test).
    /// The second is the same refusal with its reason beside the name: a
    /// value, so the call would fail on its shape, not with the name.
    #[test]
    fn an_error_answer_is_its_name_and_another_key_makes_it_a_value() {
        let code = |text: &str| {
            let json: Json = serde_json::from_str(text).unwrap();
            error_code(&json).map(str::to_owned)
        };
        assert_eq!(
            code(r#"{"error":"NotAllowedError"}"#).as_deref(),
            Some("NotAllowedError")
        );
        assert_eq!(
            code(r#"{"error":"NotAllowedError","reason":"background"}"#),
            None
        );

        let every = json!({ "error": "E", "message": "why", "apple": {}, "android": null });
        assert_eq!(error_code(&every), Some("E"));
        for value in [
            json!({ "message": "why" }),
            json!({ "error": 7 }),
            json!("E"),
            json!(null),
        ] {
            assert_eq!(error_code(&value), None, "{value}");
        }
    }
}
