//! Generates the plan format from `tables/format.json`: row structs, the
//! `Plan` container, the canonical encoder, the validating decoder, the opcode
//! and stdlib enums, the enum vocabularies, and `FORMAT_DIGEST`.
//!
//! The generator fails closed: a table or codec it cannot validate is a build
//! error. Output goes to `OUT_DIR/format.rs` and is never committed.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

const SCHEMA_PATH: &str = "tables/format.json";
const LENT_TABLES: &[&str] = &["bindings", "nodes"];

include!("build/schema.rs");

fn rows(w: &mut String) {
    w.push_str(
        r#"
mod rows {
    pub trait Row: Copy {
        const WIDTH: usize;
        fn read(bytes: &[u8]) -> Self;
    }

    #[derive(Clone)]
    enum Storage<R> {
        Owned(Vec<R>),
        Lent(&'static [u8]),
    }

    /// Fixed-width rows, owned or read from validated static plan bytes.
    #[derive(Clone)]
    pub struct Rows<R> {
        storage: Storage<R>,
    }

    impl<R> Default for Rows<R> {
        fn default() -> Self {
            Self { storage: Storage::Owned(Vec::new()) }
        }
    }

    impl<R: Row> Rows<R> {
        // Only the validating decoder may lend bytes to a table.
        pub(super) fn lent(bytes: &'static [u8]) -> Self {
            Self { storage: Storage::Lent(bytes) }
        }

        /// Number of rows.
        #[inline]
        pub fn len(&self) -> usize {
            match &self.storage {
                Storage::Owned(rows) => rows.len(),
                Storage::Lent(bytes) => bytes.len() / R::WIDTH,
            }
        }

        /// Whether the table has no rows.
        #[inline]
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }

        /// Read one row by index.
        #[inline]
        pub fn get(&self, i: usize) -> Option<R> {
            match &self.storage {
                Storage::Owned(rows) => rows.get(i).copied(),
                Storage::Lent(bytes) => {
                    let start = i.checked_mul(R::WIDTH)?;
                    bytes.get(start..start.checked_add(R::WIDTH)?).map(R::read)
                }
            }
        }

        /// Read rows in table order.
        #[inline]
        pub fn iter(&self) -> RowsIter<'_, R> {
            match &self.storage {
                Storage::Owned(rows) => RowsIter::Owned(rows.iter()),
                Storage::Lent(bytes) => RowsIter::Lent(bytes.chunks_exact(R::WIDTH)),
            }
        }

        /// Copy lent rows on first mutation and return the owned vector.
        pub fn to_mut(&mut self) -> &mut Vec<R> {
            if matches!(self.storage, Storage::Lent(_)) {
                self.storage = Storage::Owned(self.iter().collect());
            }
            match &mut self.storage {
                Storage::Owned(rows) => rows,
                Storage::Lent(_) => unreachable!(),
            }
        }

        #[doc(hidden)]
        pub fn is_lent(&self) -> bool {
            matches!(self.storage, Storage::Lent(_))
        }
    }

    /// [`Rows::iter`]: rows by value, a lent table's read from its bytes in turn.
    pub enum RowsIter<'a, R> {
        Owned(std::slice::Iter<'a, R>),
        Lent(std::slice::ChunksExact<'a, u8>),
    }

    impl<R: Row> Iterator for RowsIter<'_, R> {
        type Item = R;
        #[inline]
        fn next(&mut self) -> Option<R> {
            match self {
                RowsIter::Owned(rows) => rows.next().copied(),
                RowsIter::Lent(rows) => rows.next().map(R::read),
            }
        }
        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            match self {
                RowsIter::Owned(rows) => rows.size_hint(),
                RowsIter::Lent(rows) => rows.size_hint(),
            }
        }
    }

    impl<R: Row> DoubleEndedIterator for RowsIter<'_, R> {
        #[inline]
        fn next_back(&mut self) -> Option<R> {
            match self {
                RowsIter::Owned(rows) => rows.next_back().copied(),
                RowsIter::Lent(rows) => rows.next_back().map(R::read),
            }
        }
    }

    impl<R: Row> ExactSizeIterator for RowsIter<'_, R> {}

    impl<R: Row + std::fmt::Debug> std::fmt::Debug for Rows<R> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_list().entries(self.iter()).finish()
        }
    }

    impl<R: Row + PartialEq> PartialEq for Rows<R> {
        fn eq(&self, other: &Self) -> bool {
            self.len() == other.len() && self.iter().eq(other.iter())
        }
    }
}
pub use rows::{Rows, RowsIter};
"#,
    );
}

fn validate(schema: &Schema) {
    assert_eq!(
        schema.format_version, 6,
        "format: unsupported formatVersion"
    );
    let tables: BTreeSet<&str> = schema.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(tables.len(), schema.tables.len(), "format: duplicate table");
    for name in LENT_TABLES {
        let table = schema
            .tables
            .iter()
            .find(|t| &t.name == name)
            .expect("format: lent table exists");
        assert!(
            row_width(table) > 0,
            "format: lent rows must have a nonzero width"
        );
    }
    for f in &schema.header {
        // @ref LLP 1038 D2 — optional table references in the header.
        if f.codec != "string" {
            match parse_codec(&f.codec) {
                Codec::Opt(t) => assert!(tables.contains(t.as_str()), "format: header table `{t}`"),
                _ => panic!("format: unsupported header codec `{}`", f.codec),
            }
        }
    }
    for t in &schema.tables {
        let mut names = BTreeSet::new();
        for f in &t.fields {
            assert!(
                names.insert(&f.name),
                "format: duplicate field `{}` in `{}`",
                f.name,
                t.name
            );
            match parse_codec(&f.codec) {
                Codec::Idx(r) | Codec::Opt(r) | Codec::Range(r) => {
                    assert!(
                        tables.contains(r.as_str()),
                        "format: `{}` refers to unknown table `{r}`",
                        t.name
                    )
                }
                Codec::Enum(e) => {
                    assert!(schema.enums.contains_key(&e), "format: unknown enum `{e}`")
                }
                _ => {}
            }
        }
    }
    for (name, values) in &schema.enums {
        assert!(
            !values.is_empty() && values.len() <= 255,
            "format: enum `{name}` size"
        );
        let set: BTreeSet<_> = values.iter().collect();
        assert_eq!(set.len(), values.len(), "format: enum `{name}` duplicates");
    }
    let mut ops = BTreeSet::new();
    for op in &schema.opcodes {
        assert!(
            ops.insert(&op.name),
            "format: duplicate opcode `{}`",
            op.name
        );
        for o in &op.operands {
            match parse_codec(o) {
                Codec::Idx(r) => assert!(
                    tables.contains(r.as_str()),
                    "format: opcode `{}` operand table `{r}`",
                    op.name
                ),
                Codec::Enum(e) => assert!(
                    e == "Stdlib" || schema.enums.contains_key(&e),
                    "format: opcode `{}` enum `{e}`",
                    op.name
                ),
                Codec::U8 | Codec::U16 | Codec::U32 | Codec::F64 | Codec::Str => {}
                _ => panic!(
                    "format: opcode `{}` has an operand codec with no VM meaning",
                    op.name
                ),
            }
        }
    }
    assert!(schema.opcodes.len() <= 255, "format: opcodes exceed u8");
    // @ref LLP 1038 D3 — reserved shapes and typed lists in the roster.
    let mut fns = BTreeSet::new();
    for f in &schema.stdlib {
        assert!(fns.insert(&f.name), "format: duplicate stdlib `{}`", f.name);
        let returns = std::iter::once((&f.returns, false));
        for (t, param) in f.params.iter().map(|p| (p, true)).chain(returns) {
            // A parameter spelled as string literals, `"a" | "b"` (LLP
            // 1054.000.003 D9): a style the compiler requires written as a
            // literal, or `formatNumber`'s currency codes (checked as literals
            // when written as one, or any `string` at run time).
            let literal = |l: &str| {
                l.len() > 2
                    && l.starts_with('"')
                    && l.ends_with('"')
                    && !l[1..l.len() - 1].contains('"')
            };
            // A whole-number range, `0..=100` (LLP 1102 §3.2, LLP 1054.000.003
            // D9): `formatDecimal` requires a literal in the range; `toFixed`
            // and `formatNumber` (where it closes the currency-code choices)
            // check a literal at compile time and accept any `number` at run
            // time, printing `""` outside the range.
            let range = |l: &str| {
                l.split_once("..=").is_some_and(|(a, b)| {
                    a.parse::<u32>()
                        .is_ok_and(|a| b.parse::<u32>().is_ok_and(|b| a <= b))
                })
            };
            let choices: Vec<&str> = t.split(" | ").collect();
            let (last, first) = choices.split_last().expect("a type");
            let literals =
                param && first.iter().all(|l| literal(l)) && (literal(last) || range(last));
            let range = param && range(t);
            assert!(
                literals
                    || range
                    || (param && t == "number | string")
                    || matches!(
                        t.as_str(),
                        "number"
                            | "string"
                            | "bool"
                            | "any"
                            | "Router"
                            | "Entry"
                            | "Geometry"
                            | "SharedFiles"
                            | "list<Router>"
                            | "list<Entry>"
                            | "list<string>"
                            | "list<number>"
                            | "option<string>"
                            | "option<number>"
                            | "option<ScrollMetrics>"
                    ),
                "format: stdlib `{}` type `{t}`",
                f.name
            );
        }
    }
    for f in &schema.stdlib {
        assert!(
            f.optional.len() <= f.params.len()
                && f.params[f.params.len() - f.optional.len()..]
                    .iter()
                    .zip(&f.optional)
                    .all(|(p, d)| match d.as_str() {
                        "Number.MAX_VALUE" => p == "number",
                        "\"\"" => p.starts_with('"'),
                        _ => false,
                    }),
            "format: stdlib `{}` optional defaults must be trailing: `Number.MAX_VALUE` for a number, `\"\"` for a literal choice",
            f.name
        );
    }
    assert!(schema.stdlib.len() <= 255, "format: stdlib exceeds u8");
}

fn digest(canonical: &str) -> u64 {
    let mut h = Sha256::new();
    h.update(b"EXACT.PLAN.FORMAT.SHA256.V1\0");
    h.update(canonical.as_bytes());
    let out = h.finalize();
    u64::from_le_bytes(out[..8].try_into().unwrap())
}

fn main() {
    println!("cargo:rerun-if-changed={SCHEMA_PATH}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build/schema.rs");
    let text = std::fs::read_to_string(SCHEMA_PATH).expect("read tables/format.json");
    let mut value: serde_json::Value = serde_json::from_str(&text).expect("format.json parses");
    // A host can enable serde_json's preserve_order feature through another build dependency.
    value.sort_all_objects();
    let schema: Schema = serde_json::from_value(value.clone()).expect("format.json shape");
    validate(&schema);
    let canonical = serde_json::to_string(&value).unwrap();
    let digest = digest(&canonical);

    let mut w = String::new();
    let _ = writeln!(
        w,
        "// Generated by build.rs from {SCHEMA_PATH}. Do not edit."
    );
    let _ = writeln!(w, "use crate::bytes::{{Reader, Writer}};");
    let _ = writeln!(
        w,
        "use crate::{{Bytes, Code, CodeError, IconPathId, PlanError, StrId}};"
    );
    let _ = writeln!(w);
    let _ = writeln!(w, "/// Domain-separated SHA-256 (first 8 bytes, little-endian) of the canonical format table.");
    let _ = writeln!(w, "pub const FORMAT_DIGEST: u64 = {digest:#018x};");
    let _ = writeln!(w, "/// The format version the digest was computed under.");
    let _ = writeln!(
        w,
        "pub const FORMAT_VERSION: u32 = {};",
        schema.format_version
    );
    let _ = writeln!(w);

    // ---- enums ------------------------------------------------------------
    let mut enums: Vec<(&String, &Vec<String>)> = schema.enums.iter().collect();
    enums.sort();
    let stdlib_names: Vec<String> = schema.stdlib.iter().map(|f| f.name.clone()).collect();
    let mut all_enums: Vec<(String, Vec<String>)> = enums
        .iter()
        .map(|(n, v)| ((*n).clone(), (*v).clone()))
        .collect();
    all_enums.push(("Stdlib".into(), stdlib_names));
    for (name, values) in &all_enums {
        let _ = writeln!(w, "/// `{name}` vocabulary; the wire ordinal is the index.");
        let _ = writeln!(w, "#[repr(u8)]");
        let _ = writeln!(
            w,
            "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]"
        );
        let _ = writeln!(w, "pub enum {name} {{");
        for (i, v) in values.iter().enumerate() {
            let _ = writeln!(w, "    /// `{v}`");
            let _ = writeln!(w, "    {} = {i},", pascal(v));
        }
        let _ = writeln!(w, "}}");
        let _ = writeln!(w, "impl {name} {{");
        let _ = writeln!(w, "    /// Every value, in wire order.");
        let _ = writeln!(
            w,
            "    pub const ALL: [{name}; {}] = [{}];",
            values.len(),
            values
                .iter()
                .map(|v| format!("{name}::{}", pascal(v)))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let _ = writeln!(w, "    /// From the wire ordinal.");
        let _ = writeln!(
            w,
            "    pub fn from_wire(v: u8) -> Option<Self> {{ Self::ALL.get(v as usize).copied() }}"
        );
        let _ = writeln!(w, "    /// The declared name.");
        let _ = writeln!(w, "    pub fn name(self) -> &'static str {{ match self {{");
        for v in values {
            let _ = writeln!(w, "        {name}::{} => \"{v}\",", pascal(v));
        }
        let _ = writeln!(w, "    }} }}");
        let _ = writeln!(w, "    /// From the declared name.");
        let _ = writeln!(w, "    pub fn from_name(s: &str) -> Option<Self> {{ Self::ALL.into_iter().find(|v| v.name() == s) }}");
        if name == "Stdlib" {
            let _ = writeln!(
                w,
                "    /// The plan's argument count: the declared parameters, then the\n    /// format locale of a [`Stdlib::localized`] entry."
            );
            let _ = writeln!(
                w,
                "    pub fn arity(self) -> usize {{ self.params().len() + usize::from(self.localized()) }}"
            );
            let _ = writeln!(
                w,
                "    /// Whether a call carries the format locale as its last argument, which\n    /// the compiler fills and no call writes (LLP 1054.000.003 D6)."
            );
            let _ = writeln!(w, "    pub fn localized(self) -> bool {{ {} }}", {
                let names: Vec<String> = schema
                    .stdlib
                    .iter()
                    .filter(|f| f.locale)
                    .map(|f| format!("Stdlib::{}", pascal(&f.name)))
                    .collect();
                if names.is_empty() {
                    "false".to_string()
                } else {
                    format!("matches!(self, {})", names.join(" | "))
                }
            });
            let _ = writeln!(
                w,
                "    /// Declared parameter types, as the table spells them."
            );
            let _ = writeln!(
                w,
                "    pub fn params(self) -> &'static [&'static str] {{ match self {{"
            );
            for f in &schema.stdlib {
                let ps: Vec<String> = f.params.iter().map(|p| format!("{p:?}")).collect();
                let _ = writeln!(
                    w,
                    "        Stdlib::{} => &[{}],",
                    pascal(&f.name),
                    ps.join(", ")
                );
            }
            let _ = writeln!(w, "    }} }}");
            let _ = writeln!(
                w,
                "    /// The fewest arguments a call may write: the trailing optional\n    /// ones are filled with [`Stdlib::defaults`] (LLP 1088 D2)."
            );
            let _ = writeln!(
                w,
                "    pub fn min_arity(self) -> usize {{ self.params().len() - self.defaults().len() }}"
            );
            let _ = writeln!(
                w,
                "    /// The values the trailing optional parameters take when a call omits them."
            );
            let _ = writeln!(
                w,
                "    pub fn defaults(self) -> &'static [StdlibDefault] {{ match self {{"
            );
            for f in schema.stdlib.iter().filter(|f| !f.optional.is_empty()) {
                let ds: Vec<&str> = f
                    .optional
                    .iter()
                    .map(|d| match d.as_str() {
                        "Number.MAX_VALUE" => "StdlibDefault::Number(f64::MAX)",
                        _ => "StdlibDefault::Str(\"\")",
                    })
                    .collect();
                let _ = writeln!(
                    w,
                    "        Stdlib::{} => &[{}],",
                    pascal(&f.name),
                    ds.join(", ")
                );
            }
            let _ = writeln!(w, "        _ => &[],");
            let _ = writeln!(w, "    }} }}");
            let _ = writeln!(
                w,
                "    /// The defaults a call of `given` arguments leaves for the parameters it omits."
            );
            let _ = writeln!(
                w,
                "    pub fn omitted(self, given: usize) -> &'static [StdlibDefault] {{ let d = self.defaults(); &d[(given + d.len()).saturating_sub(self.params().len()).min(d.len())..] }}"
            );
            let _ = writeln!(w, "    /// Declared return type, as the table spells it.");
            let _ = writeln!(
                w,
                "    pub fn returns(self) -> &'static str {{ match self {{"
            );
            for f in &schema.stdlib {
                let _ = writeln!(
                    w,
                    "        Stdlib::{} => \"{}\",",
                    pascal(&f.name),
                    f.returns
                );
            }
            let _ = writeln!(w, "    }} }}");
        }
        let _ = writeln!(w, "}}");
        let _ = writeln!(w);
        if name == "Stdlib" {
            let _ = writeln!(
                w,
                "/// The constant a trailing optional parameter takes when a call omits it\n/// (LLP 1088 D2): a number, or the empty string no call can write for a\n/// literal choice (LLP 1116 D8).\n#[derive(Debug, Clone, Copy, PartialEq)]\npub enum StdlibDefault {{\n    /// A number constant.\n    Number(f64),\n    /// A string constant.\n    Str(&'static str),\n}}\n"
            );
        }
    }

    // ---- opcodes ----------------------------------------------------------
    let _ = writeln!(
        w,
        "/// The expression VM's opcodes; the wire byte is the index."
    );
    let _ = writeln!(w, "#[repr(u8)]");
    let _ = writeln!(w, "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]");
    let _ = writeln!(w, "pub enum Opcode {{");
    for (i, op) in schema.opcodes.iter().enumerate() {
        let _ = writeln!(w, "    /// `{}` {:?}", op.name, op.operands);
        let _ = writeln!(w, "    {} = {i},", op.name);
    }
    let _ = writeln!(w, "}}");
    let _ = writeln!(w, "/// One operand's layout.");
    let _ = writeln!(w, "#[derive(Debug, Clone, Copy, PartialEq, Eq)]");
    let _ = writeln!(
        w,
        "pub enum Operand {{ U8, U16, U32, F64, Str, Enum(&'static str), Idx(&'static str) }}"
    );
    let _ = writeln!(w, "impl Opcode {{");
    let _ = writeln!(w, "    /// Every opcode, in wire order.");
    let _ = writeln!(
        w,
        "    pub const ALL: [Opcode; {}] = [{}];",
        schema.opcodes.len(),
        schema
            .opcodes
            .iter()
            .map(|o| format!("Opcode::{}", o.name))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(w, "    /// From the wire byte.");
    let _ = writeln!(
        w,
        "    pub fn from_wire(v: u8) -> Option<Self> {{ Self::ALL.get(v as usize).copied() }}"
    );
    let _ = writeln!(w, "    /// The operand layout.");
    let _ = writeln!(
        w,
        "    pub fn operands(self) -> &'static [Operand] {{ match self {{"
    );
    for op in &schema.opcodes {
        let ops: Vec<String> = op
            .operands
            .iter()
            .map(|o| match parse_codec(o) {
                Codec::U8 => "Operand::U8".into(),
                Codec::U16 => "Operand::U16".into(),
                Codec::U32 => "Operand::U32".into(),
                Codec::F64 => "Operand::F64".into(),
                Codec::Str => "Operand::Str".into(),
                Codec::Enum(e) => format!("Operand::Enum(\"{e}\")"),
                Codec::Idx(t) => format!("Operand::Idx(\"{t}\")"),
                _ => unreachable!(),
            })
            .collect();
        let _ = writeln!(w, "        Opcode::{} => &[{}],", op.name, ops.join(", "));
    }
    let _ = writeln!(w, "    }} }}");
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);

    rows(&mut w);

    // ---- ids, ranges, rows ------------------------------------------------
    for t in &schema.tables {
        let p = pascal(&t.name);
        let _ = writeln!(w, "/// Validated row index into `{}`.", t.name);
        let _ = writeln!(
            w,
            "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]"
        );
        let _ = writeln!(w, "pub struct {p}Id(pub u32);");
        let _ = writeln!(w, "/// Validated contiguous run of `{}` rows.", t.name);
        let _ = writeln!(
            w,
            "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]"
        );
        let _ = writeln!(w, "pub struct {p}Range {{ pub start: u32, pub len: u32 }}");
        let _ = writeln!(w, "impl {p}Range {{");
        let _ = writeln!(w, "    /// The row ids in the run.");
        let _ = writeln!(w, "    pub fn iter(self) -> impl Iterator<Item = {p}Id> {{ (self.start..self.start + self.len).map({p}Id) }}");
        let _ = writeln!(w, "    /// Whether the run is empty.");
        let _ = writeln!(w, "    pub fn is_empty(self) -> bool {{ self.len == 0 }}");
        let _ = writeln!(w, "}}");
        let _ = writeln!(w, "/// One `{}` row.", t.name);
        let copy = if LENT_TABLES.contains(&t.name.as_str()) {
            ", Copy"
        } else {
            ""
        };
        let _ = writeln!(w, "#[derive(Debug, Clone{copy}, PartialEq)]");
        let _ = writeln!(w, "pub struct {p}Row {{");
        for f in &t.fields {
            let _ = writeln!(w, "    /// `{}`", f.name);
            let _ = writeln!(w, "    pub {}: {},", f.name, field_type(&t.name, f));
        }
        let _ = writeln!(w, "}}");
        if LENT_TABLES.contains(&t.name.as_str()) {
            let width = row_width(t);
            let _ = writeln!(
                w,
                "impl rows::Row for {p}Row {{ const WIDTH: usize = {width};"
            );
            let _ = writeln!(w, "    #[inline] fn read(bytes: &[u8]) -> Self {{ Self {{");
            let mut offset = 0;
            for f in &t.fields {
                let codec = parse_codec(&f.codec);
                let read = match icon_path(&t.name, &f.name) {
                    true => read_at(&codec, offset).replacen("StrId(", "IconPathId(", 1),
                    false => read_at(&codec, offset),
                };
                let _ = writeln!(w, "        {}: {read},", f.name);
                offset += codec_width(&codec);
            }
            let _ = writeln!(w, "    }} }} }}");
        }
        let _ = writeln!(w);
    }

    // ---- Plan -------------------------------------------------------------
    let _ = writeln!(w, "/// A plan: pools plus tables. Constructed by a compiler or decoded from bytes; a decoded plan is validated whole before any row is readable.");
    let _ = writeln!(w, "#[derive(Debug, Clone, PartialEq, Default)]");
    let _ = writeln!(w, "pub struct Plan {{");
    let _ = writeln!(
        w,
        "    /// The kernel schema digest the plan's ordinals were emitted against."
    );
    let _ = writeln!(w, "    pub kernel_schema_digest: u64,");
    let _ = writeln!(
        w,
        "    /// The compiler identity (crate version plus configuration digest)."
    );
    let _ = writeln!(w, "    pub compiler_identity: u64,");
    for f in &schema.header {
        let _ = writeln!(
            w,
            "    /// Header field `{}` (declared in format.json's `header`).",
            f.name
        );
        let ty = if f.codec == "string" {
            "String".into()
        } else {
            rust_type(&parse_codec(&f.codec))
        };
        // `lang` stays crate-private so external readers go through `Plan::manifest_lang()`
        // and never miss its `"en"` default (LLP 1069.000 D2).
        let vis = if f.name == "lang" {
            "pub(crate)"
        } else {
            "pub"
        };
        let _ = writeln!(w, "    {vis} {}: {ty},", f.name);
    }
    let _ = writeln!(w, "    /// Interned strings.");
    let _ = writeln!(w, "    pub strings: crate::pool::Strings,");
    let _ = writeln!(
        w,
        "    /// Bytecode pool: borrowed from a static plan's bytes, else owned."
    );
    let _ = writeln!(w, "    pub(crate) code: std::borrow::Cow<'static, [u8]>,");
    let _ = writeln!(
        w,
        "    /// Data pool (compiled values): borrowed from a static plan's bytes, else owned."
    );
    let _ = writeln!(w, "    pub data: std::borrow::Cow<'static, [u8]>,");
    for t in &schema.tables {
        let _ = writeln!(w, "    /// `{}` rows.", t.name);
        let container = if LENT_TABLES.contains(&t.name.as_str()) {
            "Rows"
        } else {
            "Vec"
        };
        let vis = if t.name == "fns" { "pub(crate)" } else { "pub" };
        let _ = writeln!(
            w,
            "    {vis} {}: {container}<{}Row>,",
            t.name,
            pascal(&t.name)
        );
    }
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);
    let _ = writeln!(w, "/// Magic at byte 0 of an encoded plan.");
    let _ = writeln!(w, "pub const MAGIC: &[u8; 4] = b\"EXPL\";");
    let _ = writeln!(w);
    let _ = writeln!(w, "impl Plan {{");
    for t in &schema.tables {
        let p = pascal(&t.name);
        let _ = writeln!(w, "    /// One `{}` row by validated id.", t.name);
        let singular = t.name.trim_end_matches('s');
        let accessor = if t.name == "fns" {
            "fn_row".to_string()
        } else if matches!(singular, "type" | "match" | "ref" | "fn" | "mod") {
            format!("{singular}_")
        } else {
            singular.to_string()
        };
        if LENT_TABLES.contains(&t.name.as_str()) {
            let _ = writeln!(w, "    #[inline] pub fn {accessor}(&self, id: {p}Id) -> {p}Row {{ self.{}.get(id.0 as usize).expect(\"validated row id\") }}", t.name);
        } else {
            let _ = writeln!(
                w,
                "    pub fn {accessor}(&self, id: {p}Id) -> &{p}Row {{ &self.{}[id.0 as usize] }}",
                t.name
            );
        }
    }
    let _ = writeln!(w, "    /// One interned string.");
    let _ = writeln!(
        w,
        "    pub fn str(&self, id: StrId) -> &str {{ &self.strings[id.0 as usize] }}"
    );
    let _ = writeln!(w, "    /// The bytes of one code range.");
    let _ = writeln!(w, "    pub fn code(&self, c: Code) -> &[u8] {{ &self.code[c.offset as usize..(c.offset + c.len) as usize] }}");
    let _ = writeln!(
        w,
        "    /// The encoded bytecode pool for wire-size accounting and the runner's decode cache."
    );
    let _ = writeln!(
        w,
        "    #[inline] pub fn wire_code_pool(&self) -> &[u8] {{ &self.code }}"
    );
    let _ = writeln!(w, "    /// The bytes of one data range.");
    let _ = writeln!(w, "    pub fn bytes(&self, b: Bytes) -> &[u8] {{ &self.data[b.offset as usize..(b.offset + b.len) as usize] }}");
    // Every code range a row names: what a scan of the plan's calls walks,
    // one validated body at a time (LLP 1054.000.003 D8). Plain loops and a
    // `dyn` callback: this is in every web core, and an iterator chain or a
    // generic callback is compiled once per table.
    let _ = writeln!(w, "    /// Call `f` with every root code range a table row names, skipping `fns`: each one a validated body, so a walk of each is a walk of every instruction a run can reach.");
    let _ = writeln!(
        w,
        "    pub fn each_code(&self, f: &mut dyn FnMut(Code)) {{ self.each_root_code(&mut |_, _, _, c| f(c)); }}"
    );
    let _ = write!(
        w,
        "    pub(crate) fn each_root_code(&self, f: &mut dyn FnMut(&'static str, u32, &'static str, Code)) {{"
    );
    for t in schema.tables.iter().filter(|t| t.name != "fns") {
        for fl in t
            .fields
            .iter()
            .filter(|fl| matches!(parse_codec(&fl.codec), Codec::Code))
        {
            let _ = write!(
                w,
                " for (i, r) in self.{}.iter().enumerate() {{ f(\"{}\", i as u32, \"{}\", r.{}); }}",
                t.name, t.name, fl.name, fl.name
            );
        }
    }
    let _ = writeln!(w, " }}");
    // Every data range a row names: the data pool's only references (no
    // opcode operand addresses it), so a rewrite of the pool remaps these.
    let _ = writeln!(w, "    /// Call `f` with every data range a table row names, table by table: the data pool's only references.");
    let _ = write!(
        w,
        "    pub fn each_bytes_mut(&mut self, f: &mut dyn FnMut(&mut Bytes)) {{"
    );
    for t in &schema.tables {
        for fl in t
            .fields
            .iter()
            .filter(|fl| matches!(parse_codec(&fl.codec), Codec::Bytes))
        {
            let mutable = if LENT_TABLES.contains(&t.name.as_str()) {
                ".to_mut()"
            } else {
                ""
            };
            let _ = write!(
                w,
                " for r in self.{}{mutable}.iter_mut() {{ f(&mut r.{}); }}",
                t.name, fl.name
            );
        }
    }
    let _ = writeln!(w, " }}");

    // encode
    let _ = writeln!(w, "    /// Canonical encoding: header, pools, then every table in declaration order with fixed-width fields. Deterministic for equal plans.");
    let _ = writeln!(w, "    pub fn encode(&self) -> Vec<u8> {{");
    let _ = writeln!(w, "        let mut w = Writer::default();");
    let _ = writeln!(w, "        w.bytes(MAGIC); w.u32(self.wire_version()); w.u64(FORMAT_DIGEST); w.u64(self.kernel_schema_digest); w.u64(self.compiler_identity);");
    for f in &schema.header {
        if f.codec == "string" {
            let _ = writeln!(w, "        w.string(&self.{});", f.name);
        } else {
            let _ = writeln!(
                w,
                "        w.u32(self.{}.map_or(u32::MAX, |v| v.0));",
                f.name
            );
        }
    }
    let _ = writeln!(w, "        self.strings.encode(&mut w);");
    let _ = writeln!(
        w,
        "        w.u32(self.code.len() as u32); w.bytes(&self.code);"
    );
    let _ = writeln!(
        w,
        "        w.u32(self.data.len() as u32); w.bytes(&self.data);"
    );
    for t in &schema.tables {
        let _ = writeln!(w, "        w.u32(self.{}.len() as u32);", t.name);
        let _ = writeln!(w, "        for r in self.{}.iter() {{", t.name);
        for f in &t.fields {
            let stmt = match parse_codec(&f.codec) {
                Codec::U8 => format!("w.u8(r.{});", f.name),
                Codec::U16 => format!("w.u16(r.{});", f.name),
                Codec::U32 => format!("w.u32(r.{});", f.name),
                Codec::I32 => format!("w.i32(r.{});", f.name),
                Codec::F64 => format!("w.f64(r.{});", f.name),
                Codec::Bool => format!("w.u8(r.{} as u8);", f.name),
                Codec::Str => format!("w.u32(r.{}.0);", f.name),
                Codec::Enum(_) => format!("w.u8(r.{} as u8);", f.name),
                Codec::Idx(_) => format!("w.u32(r.{}.0);", f.name),
                Codec::Opt(_) => format!("w.u32(r.{}.map_or(u32::MAX, |v| v.0));", f.name),
                Codec::Range(_) => format!("w.u32(r.{f}.start); w.u32(r.{f}.len);", f = f.name),
                Codec::Code | Codec::Bytes => {
                    format!("w.u32(r.{f}.offset); w.u32(r.{f}.len);", f = f.name)
                }
            };
            let _ = writeln!(w, "            {stmt}");
        }
        let _ = writeln!(w, "        }}");
    }
    let _ = writeln!(w, "        w.into_vec()");
    let _ = writeln!(w, "    }}");

    // structure: the canonical bytes without the design's values
    let _ = writeln!(
        w,
        "    /// The plan's structure (LLP 1121 stage 4): its canonical bytes without"
    );
    let _ = writeln!(
        w,
        "    /// token and role-override values; profile colours stay because hosts"
    );
    let _ = writeln!(
        w,
        "    /// take them at boot. Strings are sorted and references remapped, so"
    );
    let _ = writeln!(
        w,
        "    /// values cannot reorder strings the app pass interns after them."
    );
    let _ = writeln!(
        w,
        "    /// A dev loop compares structures to send value-only edits as batches."
    );
    let _ = writeln!(w, "    pub fn structure(&self) -> Vec<u8> {{");
    let _ = writeln!(w, "        #[cfg(test)]");
    let _ = writeln!(w, "        let mut visits = 0usize;");
    let _ = writeln!(w, "        self.structure_inner(#[cfg(test)] &mut visits)");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(w, "    #[cfg(test)]");
    let _ = writeln!(
        w,
        "    pub(crate) fn structure_with_visits(&self) -> (Vec<u8>, usize) {{"
    );
    let _ = writeln!(w, "        let mut visits = 0usize;");
    let _ = writeln!(w, "        let bytes = self.structure_inner(&mut visits);");
    let _ = writeln!(w, "        (bytes, visits)");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(
        w,
        "    fn structure_inner(&self, #[cfg(test)] visits: &mut usize) -> Vec<u8> {{"
    );
    let _ = writeln!(
        w,
        "        let design = |r: &ThemeRow| !self.str(r.value).contains(\"(--\");"
    );
    let _ = writeln!(
        w,
        "        let mut values = vec![false; self.strings.len()];"
    );
    let _ = writeln!(
        w,
        "        for r in &self.theme {{ if design(r) {{ values[r.value.0 as usize] = true; }} }}"
    );
    let _ = writeln!(
        w,
        "        for r in &self.theme_slices {{ if !self.str(r.value).contains(\"(--\") {{ values[r.value.0 as usize] = true; }} }}"
    );
    for t in &schema.tables {
        for f in &t.fields {
            if !matches!(parse_codec(&f.codec), Codec::Str)
                || (f.name == "value" && (t.name == "theme" || t.name == "theme_slices"))
            {
                continue;
            }
            let _ = writeln!(
                w,
                "        for r in self.{}.iter() {{ values[r.{}.0 as usize] = false; }}",
                t.name, f.name
            );
        }
    }
    let _ = writeln!(
        w,
        "        for r in &self.theme {{ if !design(r) {{ values[r.value.0 as usize] = false; }} }}"
    );
    // And every string the bytecode names: code that pushes a design value's
    // text keeps it. Incomplete code keeps every string and its original id.
    w.push_str(
        r#"        let mut visited = vec![false; self.code.len() + 1];
        let mut r = Reader::new(&self.code);
        let mut whole = true;
        let mut code_strings = Vec::new();
        'code: while !r.is_empty() {
            visited[r.position()] = true;
            #[cfg(test)]
            {
                *visits += 1;
            }
            let Some(op) = r.u8().ok().and_then(Opcode::from_wire) else {
                whole = false;
                break;
            };
            for operand in op.operands() {
                let at = r.position();
                let ok = match operand {
                    Operand::U8 | Operand::Enum(_) => r.u8().is_ok(),
                    Operand::U16 => r.u16().is_ok(),
                    Operand::Idx("fns") => r.u32().is_ok_and(|v| (v as usize) < self.fns.len()),
                    Operand::U32 | Operand::Idx(_) => r.u32().is_ok(),
                    Operand::F64 => r.f64().is_ok(),
                    Operand::Str => match r.u32() {
                        Ok(v) => match values.get_mut(v as usize) {
                            Some(value) => {
                                *value = false;
                                code_strings.push((at, v as usize));
                                true
                            }
                            None => false,
                        },
                        Err(_) => false,
                    },
                };
                if !ok {
                    whole = false;
                    break 'code;
                }
            }
        }
        let mut misaligned_strings = Vec::new();
        if whole {
            visited[self.code.len()] = true;
            // Reachable Code ranges starting or ending off the linear pass's
            // instruction boundaries (e.g. a hand-patched overlapping slice
            // inside another instruction's literal operand) still contribute
            // their Str operands. Aligned ranges skip in O(1).
            let mut misaligned = Vec::new();
            let mut check_range = |c: Code| {
                if c.len == 0 {
                    return;
                }
                let start = c.offset as usize;
                let Some(end) = start.checked_add(c.len as usize) else {
                    whole = false;
                    return;
                };
                if end > self.code.len() {
                    whole = false;
                    return;
                }
                if !(visited[start] && visited[end]) {
                    misaligned.push((start, end));
                }
            };
            self.each_code(&mut check_range);
            for f in self.fns.iter() {
                check_range(f.body);
            }
            if whole && !misaligned.is_empty() {
                const LINEAR_CHAIN: u32 = u32::MAX;
                misaligned.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                misaligned.dedup();
                let mut extra_chain = vec![0u32; self.code.len() + 1];
                let mut chain_join: Vec<Option<(usize, u32)>> = vec![None];
                'ranges: for (start, end) in misaligned {
                    let chain_id = chain_join.len() as u32;
                    chain_join.push(None);
                    let mut pos = start;
                    while pos < end {
                        if visited[pos] {
                            if visited[end] {
                                chain_join[chain_id as usize] = Some((pos, LINEAR_CHAIN));
                                break;
                            }
                            whole = false;
                            break 'ranges;
                        }
                        let existing = extra_chain[pos];
                        if existing != 0 {
                            let mut cur = existing;
                            let mut reaches_end = false;
                            while cur != 0 {
                                if cur == LINEAR_CHAIN {
                                    reaches_end = visited[end];
                                    break;
                                }
                                if extra_chain[end] == cur {
                                    reaches_end = true;
                                    break;
                                }
                                let Some((join_at, next)) = chain_join[cur as usize] else {
                                    break;
                                };
                                if end < join_at {
                                    break;
                                }
                                cur = next;
                            }
                            if reaches_end {
                                chain_join[chain_id as usize] = Some((pos, existing));
                                break;
                            }
                            whole = false;
                            break 'ranges;
                        }
                        extra_chain[pos] = chain_id;
                        #[cfg(test)]
                        {
                            *visits += 1;
                        }
                        let mut sr = Reader::new(&self.code[pos..end]);
                        let Some(op) = sr.u8().ok().and_then(Opcode::from_wire) else {
                            whole = false;
                            break 'ranges;
                        };
                        for operand in op.operands() {
                            let at = pos + sr.position();
                            let ok = match operand {
                                Operand::U8 | Operand::Enum(_) => sr.u8().is_ok(),
                                Operand::U16 => sr.u16().is_ok(),
                                Operand::Idx("fns") => {
                                    sr.u32().is_ok_and(|v| (v as usize) < self.fns.len())
                                }
                                Operand::U32 | Operand::Idx(_) => sr.u32().is_ok(),
                                Operand::F64 => sr.f64().is_ok(),
                                Operand::Str => match sr.u32() {
                                    Ok(v) => match values.get_mut(v as usize) {
                                        Some(value) => {
                                            *value = false;
                                            misaligned_strings.push((at, v as usize));
                                            true
                                        }
                                        None => false,
                                    },
                                    Err(_) => false,
                                },
                            };
                            if !ok {
                                whole = false;
                                break 'ranges;
                            }
                        }
                        pos += sr.position();
                    }
                    if pos == end {
                        if extra_chain[end] == 0 {
                            extra_chain[end] = chain_id;
                        } else if extra_chain[end] != chain_id {
                            chain_join[chain_id as usize] = Some((end, extra_chain[end]));
                        }
                    }
                }
            }
        }
"#,
    );
    let _ = writeln!(
        w,
        "        if !whole {{ values.iter_mut().for_each(|v| *v = false); }}"
    );
    let _ = writeln!(w, "        let mut w = Writer::default();");
    let _ = writeln!(w, "        w.bytes(MAGIC); w.u32(self.wire_version()); w.u64(FORMAT_DIGEST); w.u64(self.kernel_schema_digest); w.u64(self.compiler_identity);");
    for f in &schema.header {
        if f.codec == "string" {
            let _ = writeln!(w, "        w.string(&self.{});", f.name);
        } else {
            let _ = writeln!(
                w,
                "        w.u32(self.{}.map_or(u32::MAX, |v| v.0));",
                f.name
            );
        }
    }
    let _ = writeln!(w, "        let mut ids = vec![0u32; self.strings.len()];");
    w.push_str(
        r#"        let mut strings: Vec<_> = self.strings.iter().enumerate()
            .filter(|(i, _)| !values[*i]).collect();
        if whole {
            strings.sort_unstable_by(|(_, a), (_, b)| a.cmp(b));
        }
        for (rank, (id, text)) in strings.into_iter().enumerate() {
            ids[id] = rank as u32;
            w.string(text);
        }
        let mut code = self.code.to_vec();
        if whole {
            for (at, id) in code_strings {
                debug_assert!(!values[id]);
                code[at..at + 4].copy_from_slice(&ids[id].to_le_bytes());
            }
        }
        w.u32(code.len() as u32);
        w.bytes(&code);
"#,
    );
    let _ = writeln!(
        w,
        "        w.u32(self.data.len() as u32); w.bytes(&self.data);"
    );
    for t in &schema.tables {
        let _ = writeln!(w, "        w.u32(self.{}.len() as u32);", t.name);
        let _ = writeln!(w, "        for r in self.{}.iter() {{", t.name);
        for f in &t.fields {
            // A token's value is the design's, a role override's too (LLP
            // 1121 stage 5), unless it names a profile's colour.
            if f.name == "value" && t.name == "theme" {
                let _ = writeln!(w, "            if self.str(r.value).contains(\"(--\") {{ w.string(self.str(r.value)); }}");
                continue;
            }
            if f.name == "value" && t.name == "theme_slices" {
                let _ = writeln!(
                    w,
                    "            if self.str(r.value).contains(\"(--\") {{ w.string(self.str(r.value)); }}"
                );
                continue;
            }
            let stmt = match parse_codec(&f.codec) {
                Codec::U8 => format!("w.u8(r.{});", f.name),
                Codec::U16 => format!("w.u16(r.{});", f.name),
                Codec::U32 => format!("w.u32(r.{});", f.name),
                Codec::I32 => format!("w.i32(r.{});", f.name),
                Codec::F64 => format!("w.f64(r.{});", f.name),
                Codec::Bool => format!("w.u8(r.{} as u8);", f.name),
                Codec::Str => format!("w.u32(ids[r.{}.0 as usize]);", f.name),
                Codec::Enum(_) => format!("w.u8(r.{} as u8);", f.name),
                Codec::Idx(_) => format!("w.u32(r.{}.0);", f.name),
                Codec::Opt(_) => format!("w.u32(r.{}.map_or(u32::MAX, |v| v.0));", f.name),
                Codec::Range(_) => format!("w.u32(r.{f}.start); w.u32(r.{f}.len);", f = f.name),
                Codec::Code | Codec::Bytes => {
                    format!("w.u32(r.{f}.offset); w.u32(r.{f}.len);", f = f.name)
                }
            };
            let _ = writeln!(w, "            {stmt}");
        }
        let _ = writeln!(w, "        }}");
    }
    let _ = writeln!(
        w,
        "        if whole && !misaligned_strings.is_empty() {{ for (at, id) in misaligned_strings {{ w.u32(at as u32); w.string(&self.strings[id]); }} }}"
    );
    let _ = writeln!(w, "        w.into_vec()");
    let _ = writeln!(w, "    }}");

    // decode
    let _ = writeln!(w, "    /// Decode only the named snapshot entry (LLP 1126 D2); running app plans are refused.");
    let _ = writeln!(w, "    pub fn decode_snapshot(bytes: &[u8], kind: &str) -> Result<Plan, PlanError> {{ if kind.is_empty() {{ return Err(PlanError::WrongEntry); }} Self::decode_from(bytes, None, Some(kind), false) }}");
    let _ = writeln!(w, "    /// Decode a terminal entry's plan (LLP 1101.003 D9): a plan for another surface is refused by name before its tables are read.");
    let _ = writeln!(w, "    pub fn decode_terminal(bytes: &[u8]) -> Result<Plan, PlanError> {{ Self::decode_from(bytes, None, None, true) }}");
    let _ = writeln!(w, "    /// Decode and validate whole. Every index, range, code, and data reference is checked before the plan is returned; a failure names the row.");
    let _ = writeln!(
        w,
        "    pub fn decode(bytes: &[u8]) -> Result<Plan, PlanError> {{ Self::decode_from(bytes, None, None, false) }}"
    );
    let _ = writeln!(w, "    /// [`Plan::decode`] of bytes that live as long as the program (a plan linked into it): the data pool, a baked app's largest part, stays in those bytes instead of a copy.");
    let _ = writeln!(
        w,
        "    pub fn decode_static(bytes: &'static [u8]) -> Result<Plan, PlanError> {{ Self::decode_from(bytes, Some(bytes), None, false) }}"
    );
    let _ = writeln!(
        w,
        "    fn decode_from(bytes: &[u8], lent: Option<&'static [u8]>, snapshot: Option<&str>, terminal: bool) -> Result<Plan, PlanError> {{"
    );
    let _ = writeln!(w, "        let mut r = Reader::new(bytes);");
    let _ = writeln!(
        w,
        "        if r.bytes(4)? != MAGIC {{ return Err(PlanError::BadMagic); }}"
    );
    let _ = writeln!(w, "        let version = r.u32()?; if version & !crate::EVENT_RECORD_FIELDS_FLAG != FORMAT_VERSION {{ return Err(PlanError::UnsupportedVersion(version)); }}");
    let _ = writeln!(w, "        let digest = r.u64()?; if digest != FORMAT_DIGEST {{ return Err(PlanError::FormatDigestMismatch {{ expected: FORMAT_DIGEST, actual: digest }}); }}");
    let _ = writeln!(
        w,
        "        let kernel_schema_digest = r.u64()?; let compiler_identity = r.u64()?;"
    );
    for f in &schema.header {
        let expr = if f.codec == "string" {
            format!("r.string_for(\"header.{}\")?", f.name)
        } else {
            let Codec::Opt(t) = parse_codec(&f.codec) else {
                unreachable!()
            };
            format!(
                "{{ let v = r.u32()?; if v == u32::MAX {{ None }} else {{ Some({}Id(v)) }} }}",
                pascal(&t)
            )
        };
        let _ = writeln!(w, "        let {} = {expr};", f.name);
    }
    let _ = writeln!(w, "        if snapshot_entry != snapshot.unwrap_or(\"\") {{ return Err(PlanError::WrongEntry); }}");
    let _ = writeln!(w, "        if (surface == \"terminal\") != terminal {{ return Err(PlanError::WrongSurface {{ plan: if surface.is_empty() {{ \"gui\".into() }} else {{ surface }}, host: if terminal {{ \"terminal\" }} else {{ \"gui\" }} }}); }}");
    // The string pool owns the literal and qualified records.
    let _ = writeln!(
        w,
        "        let strings = crate::pool::Strings::decode(&mut r, bytes, lent)?;"
    );
    // The bytecode and data pools stay in a static plan's bytes.
    let _ = writeln!(
        w,
        "        let lend = |r: &mut Reader, table: &'static str| -> Result<std::borrow::Cow<'static, [u8]>, PlanError> {{ let n = r.count_for(table)?; let at = bytes.len() - r.remaining(); let pool = r.bytes(n)?; Ok(match lent {{ Some(lent) => std::borrow::Cow::Borrowed(&lent[at..at + n]), None => std::borrow::Cow::Owned(pool.to_vec()) }}) }};"
    );
    let _ = writeln!(w, "        let code = lend(&mut r, \"code\")?;");
    let _ = writeln!(w, "        let data = lend(&mut r, \"data\")?;");
    // The rows read through a sticky reader: no branch per field, and the
    // first failing read's error, as an early return would give it.
    let _ = writeln!(w, "        let mut s = crate::bytes::Sticky::new(r);");
    for t in &schema.tables {
        let p = pascal(&t.name);
        // A row's encoded size, every field fixed-width: the rows the bytes
        // left can hold bound the reservation.
        let row = row_width(t);
        let lent = LENT_TABLES.contains(&t.name.as_str());
        if lent {
            let _ = writeln!(
                w,
                "        let n = s.count_for(\"{name}\"); let at = s.position(); let mut {name} = Rows::default();",
                name = t.name
            );
            let _ = writeln!(
                w,
                "        if lent.is_none() {{ {}.to_mut().reserve(s.reserve(n, {row})); }}",
                t.name
            );
        } else {
            let _ = writeln!(
                w,
                "        let n = s.count_for(\"{name}\"); let mut {name} = Vec::with_capacity(s.reserve(n, {row}));",
                name = t.name
            );
        }
        let _ = writeln!(w, "        for _ in 0..n {{ if s.failed() {{ break; }}");
        let _ = writeln!(w, "            let row = {p}Row {{");
        for f in &t.fields {
            let expr = match parse_codec(&f.codec) {
                Codec::U8 => "s.u8()".to_string(),
                Codec::U16 => "s.u16()".to_string(),
                Codec::U32 => "s.u32()".to_string(),
                Codec::I32 => "s.i32()".to_string(),
                Codec::F64 => "s.f64()".to_string(),
                // 0 or 1, nothing else: a corrupted byte is not a `true`
                // (a binding's `written` is a claim about its author).
                Codec::Bool => format!("{{ let v = s.u8(); match v {{ 0 => false, 1 => true, _ => s.fail(PlanError::UnknownEnum {{ table: \"{}\", field: \"{}\", value: v }}, false) }} }}", t.name, f.name),
                Codec::Str if icon_path(&t.name, &f.name) => "IconPathId(s.u32())".to_string(),
                Codec::Str => "StrId(s.u32())".to_string(),
                Codec::Enum(e) => format!("{{ let v = s.u8(); match {e}::from_wire(v) {{ Some(e) => e, None => s.fail(PlanError::UnknownEnum {{ table: \"{}\", field: \"{}\", value: v }}, {e}::ALL[0]) }} }}", t.name, f.name),
                Codec::Idx(tt) => format!("{}Id(s.u32())", pascal(&tt)),
                Codec::Opt(tt) => format!("{{ let v = s.u32(); if v == u32::MAX {{ None }} else {{ Some({}Id(v)) }} }}", pascal(&tt)),
                Codec::Range(tt) => format!("{}Range {{ start: s.u32(), len: s.u32() }}", pascal(&tt)),
                Codec::Code => "Code { offset: s.u32(), len: s.u32() }".to_string(),
                Codec::Bytes => "Bytes { offset: s.u32(), len: s.u32() }".to_string(),
            };
            let _ = writeln!(w, "                {}: {expr},", f.name);
        }
        let _ = writeln!(w, "            }};");
        if lent {
            let _ = writeln!(
                w,
                "            if lent.is_none() {{ {}.to_mut().push(row); }}",
                t.name
            );
        } else {
            let _ = writeln!(w, "            {}.push(row);", t.name);
        }
        let _ = writeln!(w, "        }}");
        if lent {
            let _ = writeln!(w, "        if let Some(bytes) = lent {{ if !s.failed() {{ {} = Rows::lent(&bytes[at..s.position()]); }} }}", t.name);
        }
    }
    let _ = writeln!(w, "        let r = s.finish()?;");
    let _ = writeln!(
        w,
        "        if !r.is_empty() {{ return Err(PlanError::TrailingBytes(r.remaining())); }}"
    );
    let _ = write!(
        w,
        "        let plan = Plan {{ kernel_schema_digest, compiler_identity, strings, code, data"
    );
    for f in &schema.header {
        let _ = write!(w, ", {}", f.name);
    }
    for t in &schema.tables {
        let _ = write!(w, ", {}", t.name);
    }
    let _ = writeln!(w, " }};");
    let _ = writeln!(w, "        plan.validate()?;");
    let _ = writeln!(w, "        if plan.wire_version() != version {{ return Err(PlanError::EventRecordFieldsVersion); }}");
    let _ = writeln!(w, "        Ok(plan)");
    let _ = writeln!(w, "    }}");

    // validate
    let _ = writeln!(w, "    /// Check every cross-reference. A compiler-built plan must pass this before it is encoded; a decoded plan has passed it.");
    let _ = writeln!(w, "    pub fn validate(&self) -> Result<(), PlanError> {{");
    for f in &schema.header {
        if f.codec == "string" {
            let _ = writeln!(
                w,
                "        if self.{f}.len() > crate::bytes::MAX_COUNT {{ return Err(PlanError::BadCount {{ table: \"header.{f}\", count: self.{f}.len() }}); }}",
                f = f.name
            );
        }
    }
    let _ = writeln!(w, "        self.validate_strings()?;");
    let _ = writeln!(
        w,
        "        if self.code.len() > crate::bytes::MAX_COUNT {{ return Err(PlanError::BadCount {{ table: \"code\", count: self.code.len() }}); }}"
    );
    let _ = writeln!(
        w,
        "        if self.data.len() > crate::bytes::MAX_COUNT {{ return Err(PlanError::BadCount {{ table: \"data\", count: self.data.len() }}); }}"
    );
    for t in &schema.tables {
        let _ = writeln!(
            w,
            "        if self.{t}.len() > crate::bytes::MAX_COUNT {{ return Err(PlanError::BadCount {{ table: \"{t}\", count: self.{t}.len() }}); }}",
            t = t.name
        );
    }
    let _ = writeln!(w, "        let strings = self.strings.len() as u64; let code_len = self.code.len() as u64; let data_len = self.data.len() as u64;");
    let _ = writeln!(w, "        let _ = (strings, code_len, data_len);");
    let _ = writeln!(
        w,
        "        let mut checked_code = std::collections::HashSet::new();"
    );
    for f in &schema.header {
        if f.codec != "string" {
            let Codec::Opt(t) = parse_codec(&f.codec) else {
                unreachable!()
            };
            let _ = writeln!(w, "        if let Some(v) = self.{f} {{ if v.0 as usize >= self.{t}.len() {{ return Err(PlanError::BadReference {{ table: \"header\", row: 0, field: \"{f}\" }}); }} }}", f = f.name);
        }
    }
    for t in &schema.tables {
        let _ = writeln!(
            w,
            "        for (i, r) in self.{}.iter().enumerate() {{",
            t.name
        );
        let _ = writeln!(w, "            let at = |field: &'static str| PlanError::BadReference {{ table: \"{}\", row: i as u32, field }};", t.name);
        for f in &t.fields {
            let check = match parse_codec(&f.codec) {
                Codec::Str => format!("if r.{f}.0 as u64 >= strings {{ return Err(at(\"{f}\")); }}", f = f.name),
                Codec::Idx(tt) => format!("if r.{f}.0 as usize >= self.{tt}.len() {{ return Err(at(\"{f}\")); }}", f = f.name),
                Codec::Opt(tt) => format!("if let Some(v) = r.{f} {{ if v.0 as usize >= self.{tt}.len() {{ return Err(at(\"{f}\")); }} }}", f = f.name),
                Codec::Range(tt) => format!("if r.{f}.start as u64 + r.{f}.len as u64 > self.{tt}.len() as u64 {{ return Err(at(\"{f}\")); }}", f = f.name),
                Codec::Code => format!("if r.{f}.offset as u64 + r.{f}.len as u64 > code_len {{ return Err(at(\"{f}\")); }} if checked_code.insert(r.{f}) {{ self.check_code(r.{f}).map_err(|e| e.at(\"{}\", i as u32, \"{f}\"))?; }}", t.name, f = f.name),
                Codec::Bytes => format!("if r.{f}.offset as u64 + r.{f}.len as u64 > data_len {{ return Err(at(\"{f}\")); }}", f = f.name),
                Codec::F64 => format!("if !r.{f}.is_finite() {{ return Err(at(\"{f}\")); }}", f = f.name),
                _ => String::new(),
            };
            if !check.is_empty() {
                let _ = writeln!(w, "            {check}");
            }
        }
        let _ = writeln!(w, "            let _ = &at;");
        let _ = writeln!(w, "        }}");
    }
    let _ = writeln!(w, "        self.validate_semantics()");
    let _ = writeln!(w, "    }}");

    // check_code: framing + index operands
    let _ = writeln!(w, "    /// Walk one code range: every byte is an opcode with well-framed operands, every index operand resolves, and the range ends with `Return`.");
    let _ = writeln!(
        w,
        "    pub fn check_code(&self, c: Code) -> Result<(), CodeError> {{"
    );
    let _ = writeln!(
        w,
        "        let bytes = &self.code[c.offset as usize..(c.offset + c.len) as usize];"
    );
    let _ = writeln!(
        w,
        "        if bytes.is_empty() {{ return Err(CodeError::Empty); }}"
    );
    let _ = writeln!(
        w,
        "        let mut r = Reader::new(bytes); let mut last = None;"
    );
    let _ = writeln!(w, "        let mut boundaries: Vec<usize> = Vec::new(); let mut jumps: Vec<(usize, u32)> = Vec::new(); let mut bodies: Vec<(usize, usize)> = Vec::new();");
    let _ = writeln!(w, "        while !r.is_empty() {{");
    let _ = writeln!(w, "            let pc = r.position(); boundaries.push(pc); let b = r.u8().map_err(|_| CodeError::Truncated {{ pc }})?;");
    let _ = writeln!(w, "            let op = Opcode::from_wire(b).ok_or(CodeError::UnknownOpcode {{ pc, byte: b }})?;");
    let _ = writeln!(
        w,
        "            for operand in op.operands() {{ match operand {{"
    );
    let _ = writeln!(
        w,
        "                Operand::U8 => {{ r.u8().map_err(|_| CodeError::Truncated {{ pc }})?; }}"
    );
    let _ = writeln!(w, "                Operand::U16 => {{ r.u16().map_err(|_| CodeError::Truncated {{ pc }})?; }}");
    let _ = writeln!(w, "                Operand::U32 => {{ let v = r.u32().map_err(|_| CodeError::Truncated {{ pc }})?; if matches!(op, Opcode::Jump | Opcode::JumpIfFalse | Opcode::JumpIfNone | Opcode::Map | Opcode::Filter) {{ jumps.push((pc, v)); }} if matches!(op, Opcode::Map | Opcode::Filter) {{ bodies.push((pc, v as usize)); }} }}");
    let _ = writeln!(w, "                Operand::F64 => {{ let v = r.f64().map_err(|_| CodeError::Truncated {{ pc }})?; if !v.is_finite() {{ return Err(CodeError::NonFinite {{ pc }}); }} }}");
    let _ = writeln!(w, "                Operand::Str => {{ let v = r.u32().map_err(|_| CodeError::Truncated {{ pc }})?; if v as usize >= self.strings.len() {{ return Err(CodeError::BadIndex {{ pc, table: \"strings\", index: v }}); }} }}");
    let _ = writeln!(w, "                Operand::Enum(name) => {{ let v = r.u8().map_err(|_| CodeError::Truncated {{ pc }})?; let ok = match *name {{");
    for (name, _) in &all_enums {
        let _ = writeln!(
            w,
            "                    \"{name}\" => {name}::from_wire(v).is_some(),"
        );
    }
    let _ = writeln!(w, "                    _ => false }}; if !ok {{ return Err(CodeError::BadEnum {{ pc, name, value: v }}); }} }}");
    let _ = writeln!(w, "                Operand::Idx(table) => {{ let v = r.u32().map_err(|_| CodeError::Truncated {{ pc }})?; let len = match *table {{");
    for t in &schema.tables {
        let _ = writeln!(
            w,
            "                    \"{}\" => self.{}.len(),",
            t.name, t.name
        );
    }
    let _ = writeln!(w, "                    _ => 0 }}; if v as usize >= len {{ return Err(CodeError::BadIndex {{ pc, table, index: v }}); }} }}");
    let _ = writeln!(w, "            }} }}");
    let _ = writeln!(w, "            last = Some(op);");
    let _ = writeln!(w, "        }}");
    let _ = writeln!(
        w,
        "        if last != Some(Opcode::Return) {{ return Err(CodeError::NoReturn); }}"
    );
    let _ = writeln!(w, "        // Control flow is forward-only and instruction-aligned, so a body always terminates; a callback body repeats once per item of a list (LLP 1017.003 D5).");
    let _ = writeln!(w, "        boundaries.push(bytes.len());");
    let _ = writeln!(w, "        for &(pc, target) in &jumps {{ let t = target as usize; if t <= pc || boundaries.binary_search(&t).is_err() {{ return Err(CodeError::BadJump {{ pc, target }}); }} }}");
    // @ref LLP 1017.003 D5: a `Map`/`Filter` callback body runs from its
    // opcode to its end once per item. No jump leaves a body, none lands
    // inside one from outside (its end is fine: a branch around it), and
    // bodies nest, so each run ends at its end.
    let _ = writeln!(w, "        for &(b, end) in &bodies {{ for &(pc, target) in &jumps {{ let t = target as usize; let inside = b < pc && pc < end; if (inside && t > end) || (!inside && b < t && t < end) {{ return Err(CodeError::BadJump {{ pc, target }}); }} }} }}");
    let _ = writeln!(w, "        Ok(())");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(w, "}}");

    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("format.rs");
    std::fs::write(out, w).unwrap();
}
