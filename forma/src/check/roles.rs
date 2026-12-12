//! The roles a design overrides (LLP 1095 D4): which role a token's key
//! names, and the one value an override has (LLP 1121 D5).

use super::*;

impl Checker<'_> {
    /// The role a token's key overrides: its schema name and its row
    /// spelling. `-exact-secondary-label`, LLP 1095 D4's bare
    /// `secondary-label`, or a CSS system colour's name.
    pub(super) fn role_key(&self, key: &str) -> Option<(String, String)> {
        let lower = key.to_ascii_lowercase();
        if let Some(r) = self.roles.get(&lower) {
            return Some(r.clone());
        }
        if role_spelling(key).is_some() {
            return None;
        }
        self.roles.get(&format!("-exact-{lower}")).cloned()
    }

    /// A role has one value (LLP 1121 D5): in a tuple where the hosts are
    /// given the first tuple's colour, an override's value is the first
    /// tuple's, so a fold naming the role reads what the kernel's one entry
    /// carries. The first tuple is folded on empty stacks: a token folding
    /// at this tuple may be one it names, and that is no cycle.
    pub(super) fn one_role_value(
        &mut self,
        i: usize,
        tuple: usize,
        folded: Option<Value>,
    ) -> Option<Value> {
        let Some(Value::Color(f)) = &folded else {
            return folded;
        };
        if tuple == 0 || self.role_key(&self.design.tokens[i].name.value).is_none() {
            return folded;
        }
        let outer = (
            std::mem::take(&mut self.stack),
            std::mem::take(&mut self.at),
        );
        let first = self.value(i, 0);
        (self.stack, self.at) = outer;
        match first {
            Some(Value::Color(d)) if d.given_same(f) => Some(Value::Color(d)),
            _ => folded,
        }
    }
}
