//! A password field's text in agent output (LLP 1156.001 D6): the mark its
//! own value is shown as, and `state`'s mask of every copy of that text.
use crate::json::after_key;
use crate::runner::{DataSource, Runner};
use exact_kernel::{control::bound_field_value, NodeType, PropId, PropList, ViewId};
use std::borrow::Cow;
use std::collections::HashSet;

/// What agent output shows for a non-empty password field's value:
/// a fixed mark, whatever its length, as no reply, log or transcript should
/// carry a secret. The app's own state still holds the value.
pub const MASKED: &str = "•••";

/// Whether `props` are an `input type="password"`'s. A `textarea` has no
/// password type in HTML, and shows its text.
fn is_password(props: &PropList) -> bool {
    props.str(PropId::Type) == Some("password")
        && props.str(PropId::SemanticTag) != Some("textarea")
}

/// The live password inputs: those under the roots and those under a `portal`
/// mover shown nowhere (`Runner::hidden_movers`), which a host keeps too.
pub fn password_fields<D: DataSource>(runner: &Runner<D>) -> Vec<ViewId> {
    let kernel = runner.kernel();
    if !kernel.has_type(NodeType::TextInput) {
        return Vec::new();
    }
    let mut roots = kernel.roots();
    roots.extend(runner.hidden_movers());
    kernel.preorder_where(&roots, |kind, props| {
        kind == NodeType::TextInput && is_password(props)
    })
}

/// The texts a host lists in the request's `passwords`: what its password
/// fields' editors hold. `None` when the field is there and is not an array
/// of strings, so `state` answers an error, never a reply it could not mask.
pub(super) fn editor_passwords(request: &str) -> Option<Vec<String>> {
    let Some(array) = after_key(request, "passwords") else {
        return Some(Vec::new());
    };
    // The slice includes the rest of the request. Read only the field's value.
    serde_json::Deserializer::from_str(array)
        .into_iter::<Vec<String>>()
        .next()?
        .ok()
}

/// A field's value as agent output shows it: a password field's, when not
/// empty, is [`MASKED`]; any other is itself. Every host's tree and `type`
/// reply passes its value through this.
pub fn shown_value<'a>(props: &PropList, value: &'a str) -> &'a str {
    if !value.is_empty() && is_password(props) {
        MASKED
    } else {
        value
    }
}

/// `state`'s reply (or a host-appended JSON section) with every string value
/// a live password field holds shown as [`MASKED`], as the tree shows the
/// field: the slot it writes, and a derive or answer that copies it, are the
/// same secret (LLP 1156.001 D6). A field holds its bound value, the value it
/// shows (the bound one without line breaks) and the text in its editor. The
/// editor is the host's, so the host supplies that text as `passwords`. A
/// value is matched whole: a longer string that contains it is left as it is.
pub fn mask<D: DataSource>(runner: &Runner<D>, passwords: Vec<String>, reply: String) -> String {
    let mut secrets = passwords
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(Cow::Owned)
        .collect::<HashSet<_>>();
    let kernel = runner.kernel();
    for id in password_fields(runner) {
        let Some(node) = kernel.node(id) else {
            continue;
        };
        if let Some(bound) = node.props.str(PropId::Value).filter(|s| !s.is_empty()) {
            secrets.insert(Cow::Borrowed(bound));
            let displayed = bound_field_value(node.props);
            if !displayed.is_empty() {
                secrets.insert(displayed);
            }
        }
    }
    mask_strings(reply, &secrets)
}

/// Whether a `state` request carries a host-appended JSON payload to mask
/// (`"mask": {...}`).
pub fn has_mask_payload(request: &str) -> bool {
    after_key(request, "mask").is_some()
}

/// Mask every JSON string value in a `state` request's `"mask"` payload equal
/// to any live password field's value or editor text (`"passwords"`), unless
/// the request asks `"reveal": true`.
pub fn mask_state_request<D: DataSource>(runner: &Runner<D>, request: &str) -> String {
    let Some(passwords) = editor_passwords(request) else {
        return crate::json::error("state: passwords must be an array of strings");
    };
    let Some(rest) = after_key(request, "mask") else {
        return crate::json::error("state: mask must be a JSON value");
    };
    let mut de = serde_json::Deserializer::from_str(rest).into_iter::<serde_json::Value>();
    let Some(Ok(_)) = de.next() else {
        return crate::json::error("state: mask must be valid JSON");
    };
    let value = rest[..de.byte_offset()].to_owned();
    if crate::json::field_bool(request, "reveal") {
        value
    } else {
        mask(runner, passwords, value)
    }
}

/// `reply` with each JSON string value that decodes to one of `secrets` as the
/// mark. Keys and every other byte stay: hosts append their sections to the
/// reply as text, and a reader takes its order as the runner wrote it.
fn mask_strings(reply: String, secrets: &HashSet<Cow<'_, str>>) -> String {
    if secrets.is_empty() {
        return reply;
    }
    let mut output = None;
    let mut copied = 0;
    let mut bytes = reply.bytes().enumerate();
    while let Some((start, _)) = bytes.find(|&(_, byte)| byte == b'"') {
        let mut escaped = false;
        let Some((end, _)) = bytes.find(|&(_, byte)| {
            if escaped {
                escaped = false;
                return false;
            }
            escaped = byte == b'\\';
            byte == b'"'
        }) else {
            break;
        };
        // The reply is already JSON. Only a key can be followed by a colon.
        if reply[end + 1..].trim_start().starts_with(':') {
            continue;
        }
        let body = &reply[start + 1..end];
        let secret = if body.contains('\\') {
            serde_json::from_str::<String>(&reply[start..=end])
                .is_ok_and(|value| !value.is_empty() && secrets.contains(value.as_str()))
        } else {
            !body.is_empty() && secrets.contains(body)
        };
        if secret {
            let output = output.get_or_insert_with(|| String::with_capacity(reply.len()));
            output.push_str(&reply[copied..start]);
            output.push_str("\"•••\"");
            copied = end + 1;
        }
    }
    let Some(mut output) = output else {
        return reply;
    };
    output.push_str(&reply[copied..]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(reply: &str, secrets: &[&str]) -> String {
        mask_strings(
            reply.into(),
            &secrets.iter().copied().map(Cow::Borrowed).collect(),
        )
    }

    #[test]
    fn masks_only_matching_string_values() {
        let reply = r#"{ "key" : "key", ":": [":", {"comma":",","escaped":"\"\u005c\n\u00e9\ud83d\udc31"}], "long":"a key", "empty":"", "n":1.20e+03 }"#;
        let expected = r#"{ "key" : "•••", ":": ["•••", {"comma":"•••","escaped":"•••"}], "long":"a key", "empty":"", "n":1.20e+03 }"#;
        assert_eq!(mask(reply, &["key", ":", ",", "\"\\\né🐱", ""]), expected);
    }

    #[test]
    fn preserves_an_unmasked_reply_byte_for_byte() {
        let reply = r#"{ "z":1.00e+02, "\u0061" : "x\/y", "b": -0, "c":"", "d":[null,true,{}] }"#;
        assert_eq!(mask(reply, &["", "a", "y", ",", ":"]), reply);
        assert_eq!(mask(reply, &[]), reply);
    }

    #[test]
    fn mask_state_request_masks_host_sections_and_respects_reveal() {
        let plan = contract::compile(
            r#"component App
  view
    column
      input type="password" value="pa\nss"
      input type="password" value="hunter2"
"#,
        )
        .unwrap();
        let runner = Runner::boot(
            plan,
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let req = r#"{"op":"state","passwords":["draft-only"],"mask":{"window":{"title":"hunter2"},"storage":{"store":"draft-only"},"displayed":"pass","raw":"pa\nss","other":"visible"}}"#;
        let masked = crate::agent::handle(&runner, req);
        assert_eq!(
            masked,
            r#"{"window":{"title":"•••"},"storage":{"store":"•••"},"displayed":"•••","raw":"•••","other":"visible"}"#
        );
        let revealed = crate::agent::handle(
            &runner,
            r#"{"op":"state","reveal":true,"passwords":["draft-only"],"mask":{"window":{"title":"hunter2"},"storage":{"store":"draft-only"}}}"#,
        );
        assert_eq!(
            revealed,
            r#"{"window":{"title":"hunter2"},"storage":{"store":"draft-only"}}"#
        );
    }
}
