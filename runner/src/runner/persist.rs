//! Persisted state (LLP 1116 D5): `state … persist` kept across launches.
//!
//! The value lives in the store (LLP 1018) under `exact.state.<name>`, a
//! runner-owned name beside the kept answers, as JSON text: a number as
//! JSON's (non-finite ones as `"NaN"`, `"Infinity"`, `"-Infinity"`), a
//! string, a bool, an option as `null` or its value, a list as an array.
//! At boot a stored value that decodes to the slot's type replaces the
//! initializer's; anything else keeps it and is journaled. A slot with nothing
//! stored rests (LLP 1018 D2) until a standing commit leaves it at another
//! storable value; from then on every standing value is kept, a return to
//! the initial value included. `forget <slot>` removes the stored value and
//! puts the slot back at rest at its initial value. An oversized value
//! leaves the store intact and is journaled only when it changes.

use super::*;
use exact_plan::{PersistScope, TypeKind, TypesId};

/// The most a persisted value's text may hold.
pub const PERSIST_LIMIT: usize = 16 * 1024;

/// Persisted slot `i`'s name in the store; `None` when it is not persisted.
fn persist_key(plan: &Plan, i: usize) -> Option<String> {
    let row = &plan.slots[i];
    let prefix = match row.persist {
        PersistScope::None => return None,
        PersistScope::App => Store::STATE,
        PersistScope::Window => Store::WINDOW_STATE,
    };
    Some(format!("{prefix}{}", plan.str(row.name)))
}

/// The persisted root slot `name`, as `forget <name>` (`@forget(name)`) names it.
pub(crate) fn persisted_slot(plan: &Plan, name: &str) -> Option<usize> {
    plan.slots
        .iter()
        .position(|row| row.owner.is_none() && row.is_persisted() && plan.str(row.name) == name)
}

/// Resolve `@forget`'s target slot during VM evaluation, holding it to the
/// action's write allowlist.
pub(crate) fn vm_forget(
    plan: &Plan,
    args: &[Value],
    may_write: impl Fn(u64) -> bool,
    pc: usize,
) -> Result<u32, crate::vm::Trap> {
    let slot = match args {
        [target] => target.as_str().and_then(|name| persisted_slot(plan, name)),
        _ => None,
    };
    let slot = (slot.and_then(|slot| u32::try_from(slot).ok()))
        .ok_or(crate::vm::Trap::Malformed { pc })?;
    (may_write(u64::from(slot)).then_some(slot))
        .ok_or(crate::vm::Trap::WriteNotDeclared { pc, slot })
}

impl<D: DataSource> Runner<D> {
    /// Refuse writes to phone-owned watch values before deferred data runs.
    pub fn read_only_store(&mut self, names: Vec<String>) {
        self.store.read_only(names);
    }

    /// Each `forget`'s write in `outcome` filled with the slot's initial value,
    /// and `outcome.forgets` the slots whose last write in the action is one.
    pub(super) fn resolve_forgets(&self, mut outcome: crate::vm::Outcome) -> crate::vm::Outcome {
        let mut forgotten = Vec::new();
        for &idx in &outcome.forgets {
            let (slot, value) = &mut outcome.writes[idx as usize];
            let slot = *slot;
            *value = self.persist_initial[&(slot as usize)].clone();
            if outcome.writes.iter().rposition(|(s, _)| *s == slot) == Some(idx as usize) {
                forgotten.push(slot);
            }
        }
        outcome.forgets = forgotten;
        outcome
    }

    /// What the store holds for persisted slot `i`: `None` when nothing,
    /// `Some(None)` when bytes that do not fit its type.
    fn stored(&self, i: usize) -> Option<Option<Value>> {
        let ty = self.plan.slots[i].ty;
        let text = self.store.kept(&persist_key(&self.plan, i)?)?;
        let decoded = (text.len() <= PERSIST_LIMIT).then(|| decode(&self.plan, ty, text));
        Some(decoded.flatten().filter(|v| v.conforms(&self.plan, ty)))
    }

    /// Persisted slot `i`'s value from the store: the stored one where it
    /// fits its type; with nothing stored, `initial`, at rest. Bytes that do
    /// not fit, which a release with another type wrote, leave `initial` at
    /// `boot`, to replace them; after a peer's change, the slot as it is, at
    /// rest, so two such releases never answer each other's writes.
    fn restore_persisted(&mut self, i: usize, initial: Value, boot: bool) -> Value {
        let (value, rests) = match self.stored(i) {
            None => (initial, true),
            Some(Some(stored)) => (stored, false),
            Some(None) => {
                let row = &self.plan.slots[i];
                let stands = if boot { "the initial" } else { "this window's" };
                let line = format!(
                    "persisted state {}: the stored value does not fit {}: {stands} value stands",
                    self.plan.str(row.name),
                    type_name(&self.plan, row.ty)
                );
                self.log(line);
                (if boot { initial } else { self.slots[i].clone() }, !boot)
            }
        };
        match rests {
            true => self.persist_rest.insert(i, value.clone()),
            false => self.persist_rest.remove(&i),
        };
        value
    }

    /// Persisted slot `i`'s first value: `kept`, a replacement's, else the
    /// store's or `initial`. With nothing readable stored, the slot rests
    /// where it rested before the replacement, else at `kept`.
    pub(super) fn init_persisted(
        &mut self,
        i: usize,
        initial: Value,
        kept: Option<Value>,
        carried: Option<&Carried>,
    ) -> Value {
        self.persist_initial.insert(i, initial.clone());
        let Some(v) = kept else {
            return self.restore_persisted(i, initial, true);
        };
        if self.stored(i).flatten().is_none() {
            let rest = carried.and_then(|c| self.carried_value(i, &c.persist_rest));
            self.persist_rest
                .insert(i, rest.unwrap_or_else(|| v.clone()));
        }
        v
    }

    /// Persisted slot `i`'s among a replacement's `values`, while it fits.
    pub(super) fn carried_value(
        &self,
        i: usize,
        values: &[(PersistScope, String, Value)],
    ) -> Option<Value> {
        let row = &self.plan.slots[i];
        let name = self.plan.str(row.name);
        let fits = |v: &Value| v.conforms(&self.plan, row.ty);
        (values.iter())
            .find(|(scope, n, v)| *scope == row.persist && n == name && fits(v))
            .map(|(.., v)| v.clone())
    }

    /// The key and bytes in `snapshot` of each persisted slot of `scope` that
    /// a peer's notification `named`, whose bytes differ from the store's, or
    /// whose bytes a commit refused before, even when they match the store's.
    pub(super) fn persisted_changes(
        &self,
        snapshot: &[(String, Vec<u8>)],
        scope: PersistScope,
        named: Option<&str>,
    ) -> Vec<(String, Option<Vec<u8>>)> {
        debug_assert!(scope != PersistScope::None);
        (0..self.plan.slots.len())
            .filter(|&i| self.plan.slots[i].persist == scope)
            .filter_map(|i| {
                let key = persist_key(&self.plan, i)?;
                let theirs = snapshot.iter().find(|(name, _)| *name == key);
                let change = (key, theirs.map(|(_, bytes)| bytes.clone()));
                let changed = named == Some(&change.0)
                    || change.1.as_deref() != self.store.kept(&change.0)
                    || self.peer_refused.contains(&change);
                changed.then_some(change)
            })
            .collect()
    }

    /// After a peer changed the store, each slot `changed` names takes what
    /// it holds now; every other keeps its value, so a draft too large to
    /// store stays on screen. Whether any slot's value changed.
    pub(super) fn refresh_persisted(&mut self, changed: &[(String, Option<Vec<u8>>)]) -> bool {
        let mut any = false;
        for i in 0..self.slots.len() {
            let key = persist_key(&self.plan, i);
            if key.is_some_and(|key| changed.iter().any(|(k, _)| *k == key)) {
                let value = self.restore_persisted(i, self.persist_initial[&i].clone(), false);
                any |= !crate::compare::equivalent(&value, &self.slots[i]);
                self.slots[i] = value;
                self.replace_settled(None);
            }
        }
        any
    }

    /// After a commit stands, remove what it forgot, keep changed values that
    /// have left rest, and report oversized ones once until they change. A
    /// new oversized value supersedes a peer's value refused for its slot.
    pub(super) fn persist_slots(&mut self, forgotten: &[u32]) {
        for &slot in forgotten {
            let i = slot as usize;
            let key = persist_key(&self.plan, i).expect("`forget` names a persisted slot");
            self.store.forget_state(&key);
            if self.store.kept(&key).is_none() {
                self.persist_rest.insert(i, self.slots[i].clone());
            }
        }
        for i in 0..self.plan.slots.len() {
            let Some(key) = persist_key(&self.plan, i) else {
                continue;
            };
            let name = self.plan.str(self.plan.slots[i].name);
            let mut text = String::new();
            encode(&self.slots[i], &mut text);
            if text.len() > PERSIST_LIMIT {
                if self.persist_oversized.get(&i) == Some(&text) {
                    continue;
                }
                let line = format!(
                    "persisted state {name}: {} bytes is over the {PERSIST_LIMIT} a persisted \
                     value may hold: not kept (the store keeps its last value)",
                    text.len()
                );
                self.persist_oversized.insert(i, text);
                self.peer_refused.retain(|(name, _)| *name != key);
                self.log(line);
                continue;
            }
            self.persist_oversized.remove(&i);
            let rest = self.persist_rest.get(&i);
            debug_assert!(rest.is_none() || self.stored(i).flatten().is_none());
            if rest.is_some_and(|rest| crate::compare::equivalent(rest, &self.slots[i])) {
                continue;
            }
            self.persist_rest.remove(&i);
            if self.store.kept(&key) == Some(text.as_bytes()) {
                continue;
            }
            self.store.keep(&key, text.into_bytes());
        }
    }

    /// `value` of each persisted slot that has one, as a replacement carries it.
    pub(super) fn carried_persisted<'a>(
        &'a self,
        value: impl Fn(usize) -> Option<&'a Value>,
    ) -> Vec<(PersistScope, String, Value)> {
        (self.plan.slots.iter().enumerate())
            .filter_map(|(i, row)| {
                let v = value(i)?.clone();
                Some((row.persist, self.plan.str(row.name).to_string(), v))
            })
            .collect()
    }

    /// [`Runner::persist_slots`] at boot, journaled.
    pub(super) fn persist_boot(&mut self) {
        let since = self.store.writes().len();
        self.persist_slots(&[]);
        self.log_store_writes(since);
    }

    /// The archive a host may give the window system. A removed declaration
    /// may still have a store entry, but no longer belongs in the archive.
    pub fn window_state(&self) -> std::collections::BTreeMap<&str, &str> {
        (0..self.plan.slots.len())
            .filter(|&i| self.plan.slots[i].persist == PersistScope::Window)
            .filter_map(|i| {
                let text = std::str::from_utf8(self.store.kept(&persist_key(&self.plan, i)?)?);
                Some((self.plan.str(self.plan.slots[i].name), text.ok()?))
            })
            .collect()
    }

    /// What the store keeps for persisted state `name`, decoded: `None` when
    /// `name` is not a persisted root slot, or nothing decodable is kept.
    pub fn persisted(&self, name: &str) -> Option<Value> {
        let i = persisted_slot(&self.plan, name)?;
        self.persisted_at(i)
    }

    /// What the store keeps for the plan's `i`th slot, decoded: `None` when
    /// slot `i` is not a persisted root slot or nothing decodable is kept.
    pub fn persisted_at(&self, i: usize) -> Option<Value> {
        let row = self.plan.slots.get(i)?;
        if row.owner.is_some() || !row.is_persisted() {
            return None;
        }
        let text = self.store.kept(&persist_key(&self.plan, i)?)?;
        decode(&self.plan, row.ty, text)
    }
}

/// A persisted value as the store keeps it.
pub fn encode(v: &Value, out: &mut String) {
    match v {
        Value::Number(n) if n.is_nan() => out.push_str("\"NaN\""),
        Value::Number(n) if n.is_infinite() => out.push_str(if *n > 0.0 {
            "\"Infinity\""
        } else {
            "\"-Infinity\""
        }),
        Value::Number(n) => exact_num::push_text!(out, "{}", exact_num::Shortest(*n)),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        v @ exact_plan::str_value!() => crate::json::quote(v.text(), out),
        Value::Option(None) | Value::Unit => out.push_str("null"),
        Value::Option(Some(v)) => encode(v, out),
        Value::List(items) | Value::Record(items) => {
            out.push('[');
            for (i, v) in items.iter().enumerate() {
                if i != 0 {
                    out.push(',');
                }
                encode(v, out);
            }
            out.push(']');
        }
    }
}

/// `text` as a value of type `ty`: `None` when it is not one.
pub fn decode(plan: &Plan, ty: TypesId, text: &[u8]) -> Option<Value> {
    let mut r = Reader { b: text, at: 0 };
    let v = r.value(plan, ty, 0)?;
    r.space();
    (r.at == r.b.len()).then_some(v)
}

/// `text` as a JSON string, its escapes decoded: `None` when it is not one.
pub(crate) fn decode_string(text: &[u8]) -> Option<String> {
    let mut r = Reader { b: text, at: 0 };
    let s = r.string()?;
    r.space();
    (r.at == r.b.len()).then_some(s)
}

/// A type as the journal names it.
fn type_name(plan: &Plan, ty: TypesId) -> String {
    let t = plan.type_(ty);
    let elem = || t.elem.map(|e| type_name(plan, e)).unwrap_or_default();
    match t.kind {
        TypeKind::Number => "number".into(),
        TypeKind::String if t.fields.is_empty() => "string".into(),
        // An enum's members are its string type's fields.
        TypeKind::String => {
            let members: Vec<String> = (t.fields.iter())
                .map(|f| format!("{:?}", plan.str(plan.field(f).name)))
                .collect();
            format!("enum<{}>", members.join(", "))
        }
        TypeKind::Bool => "bool".into(),
        TypeKind::Option => format!("option<{}>", elem()),
        TypeKind::List => format!("{}[]", elem()),
        _ => "value of its type".into(),
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while self.b.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, word: &str) -> bool {
        self.space();
        let hit = self.b[self.at..].starts_with(word.as_bytes());
        if hit {
            self.at += word.len();
        }
        hit
    }

    fn value(&mut self, plan: &Plan, ty: TypesId, depth: usize) -> Option<Value> {
        if depth > 2 {
            return None;
        }
        let t = plan.type_(ty);
        match t.kind {
            TypeKind::Number => match self.string() {
                Some(s) => match s.as_str() {
                    "NaN" => Some(Value::Number(f64::NAN)),
                    "Infinity" => Some(Value::Number(f64::INFINITY)),
                    "-Infinity" => Some(Value::Number(f64::NEG_INFINITY)),
                    _ => None,
                },
                None => self.number().map(Value::Number),
            },
            TypeKind::String => self.string().map(|s| Value::str(&s)),
            TypeKind::Bool if self.eat("true") => Some(Value::Bool(true)),
            TypeKind::Bool if self.eat("false") => Some(Value::Bool(false)),
            TypeKind::Option if self.eat("null") => Some(Value::Option(None)),
            TypeKind::Option => {
                let v = self.value(plan, t.elem?, depth + 1)?;
                Some(Value::Option(Some(std::rc::Rc::new(v))))
            }
            TypeKind::List => {
                let elem = t.elem?;
                if !self.eat("[") {
                    return None;
                }
                let mut items = Vec::new();
                if !self.eat("]") {
                    loop {
                        items.push(self.value(plan, elem, depth + 1)?);
                        if self.eat("]") {
                            break;
                        }
                        if !self.eat(",") {
                            return None;
                        }
                    }
                }
                Some(Value::list(items))
            }
            _ => None,
        }
    }

    fn number(&mut self) -> Option<f64> {
        self.space();
        let start = self.at;
        while self
            .b
            .get(self.at)
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.' | b'e' | b'E'))
        {
            self.at += 1;
        }
        let text = std::str::from_utf8(&self.b[start..self.at]).ok()?;
        let n = exact_num::parse_f64(text).ok()?;
        // JSON's numbers only: no `inf` or `nan` spellings, no bare `.5`.
        (n.is_finite()
            && text
                .trim_start_matches('-')
                .starts_with(|c: char| c.is_ascii_digit()))
        .then_some(n)
    }

    /// A JSON string, its escapes decoded; the cursor stays put when the
    /// next token is not one.
    fn string(&mut self) -> Option<String> {
        self.space();
        if self.b.get(self.at) != Some(&b'"') {
            return None;
        }
        let rest = std::str::from_utf8(&self.b[self.at + 1..]).ok()?;
        let mut out = String::new();
        let mut chars = rest.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => {
                    self.at += 1 + i + 1;
                    return Some(out);
                }
                '\\' => match chars.next()?.1 {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'b' => out.push('\u{8}'),
                    'f' => out.push('\u{c}'),
                    'u' => {
                        let mut unit = hex4(&mut chars)?;
                        if (0xD800..0xDC00).contains(&unit) {
                            if chars.next()?.1 != '\\' || chars.next()?.1 != 'u' {
                                return None;
                            }
                            let low = hex4(&mut chars)?;
                            if !(0xDC00..0xE000).contains(&low) {
                                return None;
                            }
                            unit = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                        }
                        out.push(char::from_u32(unit)?);
                    }
                    c @ ('"' | '\\' | '/') => out.push(c),
                    _ => return None,
                },
                c if (c as u32) < 0x20 => return None,
                c => out.push(c),
            }
        }
        None
    }
}

/// Four hex digits of a `\u` escape.
fn hex4(chars: &mut std::str::CharIndices<'_>) -> Option<u32> {
    let h: String = chars.by_ref().take(4).map(|(_, c)| c).collect();
    (h.len() == 4).then(|| u32::from_str_radix(&h, 16).ok())?
}
