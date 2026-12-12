//! Plan decode and validation errors.

use crate::RegionKind;

/// Why a plan (or a value) was refused. Nothing was adopted.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    Truncated {
        needed: usize,
        available: usize,
    },
    BadMagic,
    /// An executable derive references itself or a later executable row.
    DeriveOrder {
        row: u32,
        dependency: u32,
    },
    /// A `fns` row's `value` flag is false (void/action rows are refused; LLP 1089 §6).
    FnValue {
        row: u32,
    },
    /// The sum of expanded root code lengths crosses `u32::MAX` at this root.
    FnExpandedSize {
        table: &'static str,
        row: u32,
        field: &'static str,
    },
    /// A `fns` row is not reached from any root through callees.
    FnUnreached {
        row: u32,
    },
    /// A running host received a snapshot, or the snapshot reader received another entry.
    WrongEntry,
    /// A plan compiled for another surface than the host's (LLP 1101.003
    /// D9): a terminal plan on a GUI host, or a GUI plan on the terminal.
    WrongSurface {
        plan: String,
        host: &'static str,
    },
    UnsupportedVersion(u32),
    /// The version word's event-record flag disagrees with the decoded types.
    EventRecordFieldsVersion,
    FormatDigestMismatch {
        expected: u64,
        actual: u64,
    },
    /// A pool, table, or wire count exceeds [`crate::bytes::MAX_COUNT`] or
    /// exceeds the bytes remaining in the input.
    BadCount {
        table: &'static str,
        count: usize,
    },
    BadUtf8,
    TrailingBytes(usize),
    UnknownEnum {
        table: &'static str,
        field: &'static str,
        value: u8,
    },
    BadReference {
        table: &'static str,
        row: u32,
        field: &'static str,
    },
    BadCode {
        table: &'static str,
        row: u32,
        field: &'static str,
        error: CodeError,
    },
    UnknownValueTag(u8),
    NonFiniteValue,
    ValueTooDeep,
    /// A region's arm count does not match its kind (`if`/`match` 2, `for` 1).
    RegionArms {
        region: u32,
        kind: RegionKind,
        arms: u32,
    },
    /// An arm's back-reference names a region that does not own it.
    ArmOwner {
        arm: u32,
    },
    /// A timer carries invalid wait or tolerance options (LLP 1147).
    TimerWait {
        /// The invalid timer row.
        timer: u32,
    },
    /// A timer with a zero interval would never make progress.
    ZeroInterval {
        timer: u32,
    },
    /// A frame timer (LLP 1073) carries no interval and repeats.
    FrameTimer {
        timer: u32,
    },
    /// A computed delay (LLP 1092 D8) is admitted only on a gated or keyed
    /// one-shot millisecond timer with `interval_ms == 0`.
    TimerDelay {
        timer: u32,
    },
    /// A mutation's result slot is owned otherwise than the mutation: a
    /// root mutation's is a root slot, a child's its arm's (LLP
    /// 1035.005.004 D6).
    MutationSlotOwned {
        mutation: u32,
        slot: u32,
    },
    /// A mutation's result slot is not `option<T>` for the mutation's `T`.
    MutationSlotType {
        mutation: u32,
        slot: u32,
    },
    /// A face's weight range leaves CSS Fonts' 1–1000 domain or runs
    /// backwards.
    FaceWeight {
        face: u32,
        weight: u16,
    },
    /// A face's stretch range is empty or runs backwards.
    FaceStretch {
        face: u32,
    },
    /// A face source is not a portable local relative path.
    FaceSource {
        face: u32,
    },
    /// A family repeats one `(weight range, stretch range, italic)` face.
    DuplicateFace {
        family: u32,
        face: u32,
        weight: u16,
        italic: bool,
    },
    /// A CSS fallback stack requires one to 64 members.
    StackMembers {
        stack: u32,
        members: u32,
    },
    /// A stack member is either a family reference or one generic, not both.
    StackMember {
        member: u32,
    },
    /// The eight generic stacks at ids 0–7 are missing or out of order.
    GenericStacks,
    /// The plan's stacks reach the reserved host font stack id.
    TooManyStacks(usize),
    /// A node or region nests deeper than [`crate::MAX_SITE_DEPTH`], or its parents
    /// form a cycle; realization recurses once per level.
    SiteTooDeep {
        table: &'static str,
        row: u32,
        /// The measured nesting depth when acyclic and over [`crate::MAX_SITE_DEPTH`],
        /// or `None` when parent/arm links form a cycle.
        depth: Option<usize>,
    },
    /// A type contains itself; every type-directed walk must end.
    TypeCycle {
        ty: u32,
    },
}

/// Why a code range was refused.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeError {
    Empty,
    Truncated {
        pc: usize,
    },
    UnknownOpcode {
        pc: usize,
        byte: u8,
    },
    NonFinite {
        pc: usize,
    },
    BadIndex {
        pc: usize,
        table: &'static str,
        index: u32,
    },
    BadEnum {
        pc: usize,
        name: &'static str,
        value: u8,
    },
    NoReturn,
    /// A `Return` before the final instruction of a `fns` body.
    EarlyReturn {
        pc: usize,
    },
    /// A jump that is backward, past a `fns` row's final `Return`, or not on an instruction boundary.
    BadJump {
        pc: usize,
        target: u32,
    },
    /// A `CallFn` targets the caller's own row or a later `fns` row.
    FnOrder {
        pc: usize,
        callee: u32,
    },
    /// A `CallFn` enters more than [`crate::MAX_FN_ENTRIES`] rows in one execution.
    FnEntries {
        pc: usize,
    },
    /// A `CallFn` nests deeper than [`crate::MAX_FN_DEPTH`].
    FnDepth {
        pc: usize,
    },
    /// A `CallFn` composes a local index past `u16::MAX`.
    LocalOverflow {
        pc: usize,
    },
    /// Expanding this instruction overflows the expanded bytecode length bound.
    ExpandedOverflow {
        pc: usize,
    },
}

impl CodeError {
    /// Attach the row this code belongs to.
    pub fn at(self, table: &'static str, row: u32, field: &'static str) -> PlanError {
        PlanError::BadCode {
            table,
            row,
            field,
            error: self,
        }
    }
}

fn write_grouped(f: &mut std::fmt::Formatter<'_>, mut n: u64) -> std::fmt::Result {
    // At most 20 decimal digits plus 6 commas for u64::MAX.
    let mut buf = [0u8; 27];
    let mut i = buf.len();
    let mut digits = 0usize;
    loop {
        if digits > 0 && digits.is_multiple_of(3) {
            i -= 1;
            buf[i] = b',';
        }
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        digits += 1;
        if n == 0 {
            break;
        }
    }
    debug_assert!(i < buf.len());
    let text = std::str::from_utf8(&buf[i..]).expect("ASCII decimal digits and commas");
    f.write_str(text)
}

fn fmt_bad_count(
    f: &mut std::fmt::Formatter<'_>,
    table: &'static str,
    count: usize,
) -> std::fmt::Result {
    let limit = crate::bytes::MAX_COUNT;
    let over = count > limit;
    if table == "count" {
        f.write_str("count ")?;
        write_grouped(f, count as u64)?;
        return if over {
            f.write_str(" is over the plan format's limit of ")?;
            write_grouped(f, limit as u64)?;
            f.write_str(" (MAX_COUNT)")
        } else {
            f.write_str(" exceeds the remaining input bytes")
        };
    }
    let (verb_over, verb_short, unit) = match table {
        "member_names" => {
            f.write_str("the plan's expanded member names")?;
            ("come to", "announce", "bytes")
        }
        "member_name" => {
            f.write_str("a generated member name in the plan's string pool")?;
            ("comes to", "announces", "bytes")
        }
        "declaration_name" => {
            f.write_str("a declaration name in the plan's string pool")?;
            ("comes to", "announces", "bytes")
        }
        "code" => {
            f.write_str("the plan's code pool")?;
            ("comes to", "announces", "bytes")
        }
        "data" => {
            f.write_str("the plan's data pool")?;
            ("comes to", "announces", "bytes")
        }
        "strings" => {
            f.write_str("the plan's string pool")?;
            ("comes to", "announces", "entries")
        }
        "string" => {
            f.write_str("a string in the plan's string pool")?;
            ("comes to", "announces", "bytes")
        }
        "value_string" => {
            f.write_str("a value string")?;
            ("comes to", "announces", "bytes")
        }
        "value_items" => {
            f.write_str("a value list or record")?;
            ("comes to", "announces", "items")
        }
        _ => {
            if let Some(field) = table.strip_prefix("header.") {
                write!(f, "the plan header's `{field}` field")?;
                ("comes to", "announces", "bytes")
            } else {
                write!(f, "the plan's `{table}` table")?;
                ("comes to", "announces", "rows")
            }
        }
    };
    if over {
        write!(f, " {verb_over} ")?;
        write_grouped(f, count as u64)?;
        write!(f, " {unit}, over the plan format's limit of ")?;
        write_grouped(f, limit as u64)?;
        write!(f, " {unit} (MAX_COUNT)")
    } else {
        write!(f, " {verb_short} ")?;
        write_grouped(f, count as u64)?;
        write!(f, " {unit}, exceeding the remaining input bytes")
    }
}

fn fmt_site_too_deep(
    f: &mut std::fmt::Formatter<'_>,
    table: &'static str,
    row: u32,
    depth: Option<usize>,
) -> std::fmt::Result {
    match depth {
        Some(depth) => {
            f.write_str("view sites nest ")?;
            write_grouped(f, depth as u64)?;
            write!(
                f,
                " levels deep (at `{table}` row {row}), over the limit of "
            )?;
            write_grouped(f, crate::MAX_SITE_DEPTH as u64)?;
            f.write_str(" (MAX_SITE_DEPTH)")
        }
        None => write!(f, "site parent links form a cycle at `{table}` row {row}"),
    }
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadCount { table, count } => fmt_bad_count(f, table, *count),
            Self::SiteTooDeep { table, row, depth } => fmt_site_too_deep(f, table, *row, *depth),
            _ => write!(f, "{self:?}"),
        }
    }
}

impl std::error::Error for PlanError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::MAX_COUNT;

    struct Grouped(u64);
    impl std::fmt::Display for Grouped {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write_grouped(f, self.0)
        }
    }

    #[test]
    fn grouped_decimal_formats_boundaries() {
        assert_eq!(Grouped(0).to_string(), "0");
        assert_eq!(Grouped(999).to_string(), "999");
        assert_eq!(Grouped(1_000).to_string(), "1,000");
        assert_eq!(Grouped(67_108_864).to_string(), "67,108,864");
        assert_eq!(Grouped(u64::MAX).to_string(), "18,446,744,073,709,551,615");
    }

    #[test]
    fn bad_count_display_names_table_and_reason() {
        assert_eq!(
            PlanError::BadCount {
                table: "member_names",
                count: MAX_COUNT + 37,
            }
            .to_string(),
            "the plan's expanded member names come to 67,108,901 bytes, over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "code",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "the plan's code pool comes to 67,108,865 bytes, over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "data",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "the plan's data pool comes to 67,108,865 bytes, over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "strings",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "the plan's string pool comes to 67,108,865 entries, over the plan format's limit of 67,108,864 entries (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "member_name",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "a generated member name in the plan's string pool comes to 67,108,865 bytes, over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "declaration_name",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "a declaration name in the plan's string pool comes to 67,108,865 bytes, over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "string",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "a string in the plan's string pool comes to 67,108,865 bytes, over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "header.app_id",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "the plan header's `app_id` field comes to 67,108,865 bytes, over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "nodes",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "the plan's `nodes` table comes to 67,108,865 rows, over the plan format's limit of 67,108,864 rows (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "value_string",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "a value string comes to 67,108,865 bytes, over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "value_items",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "a value list or record comes to 67,108,865 items, over the plan format's limit of 67,108,864 items (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "count",
                count: MAX_COUNT + 1,
            }
            .to_string(),
            "count 67,108,865 is over the plan format's limit of 67,108,864 (MAX_COUNT)"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "strings",
                count: 1 << 24,
            }
            .to_string(),
            "the plan's string pool announces 16,777,216 entries, exceeding the remaining input bytes"
        );
        assert_eq!(
            PlanError::BadCount {
                table: "count",
                count: 500,
            }
            .to_string(),
            "count 500 exceeds the remaining input bytes"
        );
        assert_eq!(
            PlanError::SiteTooDeep {
                table: "nodes",
                row: 256,
                depth: Some(257),
            }
            .to_string(),
            "view sites nest 257 levels deep (at `nodes` row 256), over the limit of 256 (MAX_SITE_DEPTH)"
        );
        assert_eq!(
            PlanError::SiteTooDeep {
                table: "regions",
                row: 4,
                depth: None,
            }
            .to_string(),
            "site parent links form a cycle at `regions` row 4"
        );
        // Other variants keep their Debug display (host CLIs and tests match variant names).
        assert!(PlanError::WrongSurface {
            plan: "gui".into(),
            host: "terminal",
        }
        .to_string()
        .contains("WrongSurface"));
    }
}
