//! A test's drag, `tap "id" drag …`, read as the driver's `tap … drag` is
//! (`scripts/agent-drag.mjs` `parseDrag`), and `expect drag` (LLP 1094.000
//! D10): what a node's drag carries, as its admitted props declare it, so a
//! test reads the same on every host.

use super::steps::during_read;
use super::*;
use crate::VisitSpans;

/// The most `then` legs a drag takes, as the driver's `dragArguments` bounds them.
const MOST_LEGS: usize = 7;

/// The most `during "expect …"` assertions one drag leg takes (plain reads stay uncapped).
const MOST_DURING_EXPECTS: usize = 32;

/// The most distinct `expect layout` targets across one drag (matches host `MAX_LAYOUT_TARGETS`).
const MOST_LAYOUT_TARGETS: usize = 64;

/// Name a non-admitted `expect` step so a `during` refusal names what it rejected.
fn refused_during_expect_name(step: &Step) -> &'static str {
    match step {
        Step::ExpectName { .. } => "expect name",
        Step::ExpectSample { .. } => "expect sample",
        Step::ExpectScreenshot { .. } => "expect screenshot",
        Step::ExpectDisabled { disabled: true, .. } => "expect disabled",
        Step::ExpectDisabled {
            disabled: false, ..
        } => "expect enabled",
        Step::ExpectOpen { open: true, .. } => "expect open",
        Step::ExpectOpen { open: false, .. } => "expect closed",
        Step::ExpectFocused { .. } => "expect focused",
        Step::ExpectRefusal { .. } => "expect refusal",
        Step::ExpectSent { .. } => "expect sent",
        Step::ExpectFetch { .. } => "expect fetch",
        Step::ExpectSound { .. } => "expect sound",
        Step::ExpectMediaSession { .. } | Step::ExpectMediaSessionAction { .. } => {
            "expect mediasession"
        }
        Step::ExpectWakelock { .. } => "expect wakelock",
        Step::ExpectDrag { .. } => "expect drag",
        Step::ExpectPerf { .. } => "expect perf",
        Step::ExpectNoFailures { .. } => "expect no failures",
        Step::Midi { .. } => "expect midi",
        _ => "expect",
    }
}

/// Parse one quoted `during` entry: an admitted checkpoint expectation
/// (`expect state`, `expect tree`, `expect text`, `expect layout`) or a plain read/clock op.
fn parse_during_op(op: String, span: Span) -> R<DuringOp> {
    let trimmed = op.trim();
    if trimmed.split_whitespace().next() == Some("expect") {
        if op.contains(['\n', '\r']) {
            return Err(SyntaxError {
                id: "syntax-expected-step",
                message: format!("`during` {op:?} must be a single line"),
                span,
                related: Vec::new(),
            });
        }
        let tokens = Lexer::tokenize_at(trimmed, span).map_err(|e| SyntaxError {
            id: e.id,
            message: format!("`during` {op:?}: {}", e.message),
            span,
            related: Vec::new(),
        })?;
        let mut sub = Parser::new(tokens);
        let mut step = sub.step().map_err(|e| SyntaxError {
            id: e.id,
            message: format!("`during` {op:?}: {}", e.message),
            span,
            related: Vec::new(),
        })?;
        if !matches!(sub.peek_kind(), TokenKind::Eof) {
            return Err(SyntaxError {
                id: "syntax-expected-step",
                message: format!(
                    "`during` {op:?} must hold one expectation, found trailing {}",
                    describe(sub.peek_kind())
                ),
                span,
                related: Vec::new(),
            });
        }
        step.visit_spans(&mut |s| *s = span);
        return if step.admitted_during_expect() {
            Ok(DuringOp::Expect(Box::new(step)))
        } else if matches!(step, Step::ExpectLayout { .. }) {
            Err(SyntaxError {
                id: "syntax-expected-step",
                message: "`during` does not admit `expect layout` `baseline`: baseline comparisons are refused at a drag waypoint".to_string(),
                span, related: Vec::new() })
        } else {
            Err(SyntaxError {
                id: "syntax-expected-step",
                message: format!(
                    "`during` does not admit `{}`: only single-reply `expect state`, `expect tree` and `expect text` run at a drag waypoint",
                    refused_during_expect_name(&step)
                ),
                span, related: Vec::new() })
        };
    }
    if during_read(&op) {
        return Ok(DuringOp::Read(op));
    }
    Err(SyntaxError {
        id: "syntax-expected-step",
        message: format!(
            "`during` {op:?} is not a read, the clock, or an expectation (`tree`, `layout`, `state`, `logs`, `screenshot`, `clock`, `expect state`, `expect tree`, `expect text`)"
        ),
        span, related: Vec::new() })
}

impl Parser {
    /// After `tap "id" drag`: `to "B" [at x y]` or `dx dy`, then the options
    /// in any order. `from`, `mouse`, `modifiers` and `press` are the first
    /// leg's; each `then dx dy` starts a leg whose `over`, `hold` and `during`
    /// follow it.
    pub(super) fn drag_step(&mut self, target: String, span: Span) -> R<Step> {
        // `drag to "B" [at x y]` (LLP 1094 D12) or `drag dx dy`.
        let (dx, dy, to) = if self.at_ident("to") {
            self.next();
            let to = self.str_lit("the testId the drag ends on")?;
            let at = if self.at_ident("at") {
                self.next();
                let x = self.step_number("the end's x in the node's box")?;
                let y = self.step_number("the end's y in the node's box")?;
                Some((x, y))
            } else {
                None
            };
            (0.0, 0.0, Some((to, at)))
        } else {
            let dx = self.step_number("the drag's dx in points")?;
            let dy = self.step_number("the drag's dy in points")?;
            (dx, dy, None)
        };
        let (mut press, mut from, mut mouse, mut into, mut modifiers) =
            (None, None, false, None, None);
        let mut first = DragLeg {
            dx,
            dy,
            over: None,
            hold: None,
            during: Vec::new(),
        };
        let mut path: Vec<DragLeg> = Vec::new();
        while let TokenKind::Ident(w) = self.peek_kind().clone() {
            let in_leg = !path.is_empty();
            let leg = path.last_mut().unwrap_or(&mut first);
            let twice = match w.as_str() {
                "from" => from.is_some(),
                "mouse" => mouse,
                "into" => into.is_some(),
                "modifiers" => modifiers.is_some(),
                "press" => press.is_some(),
                "over" => leg.over.is_some(),
                "hold" => leg.hold.is_some(),
                "during" => !leg.during.is_empty(),
                "then" => false,
                _ => break,
            };
            if twice {
                let whose = if !in_leg
                    || ["from", "mouse", "into", "modifiers", "press"].contains(&w.as_str())
                {
                    "one drag"
                } else {
                    "one leg"
                };
                return self.err(
                    "syntax-expected-step",
                    format!("`{w}` is given twice in {whose}"),
                );
            }
            if in_leg && ["from", "mouse", "modifiers", "press"].contains(&w.as_str()) {
                return self.err(
                    "syntax-expected-step",
                    format!("`{w}` is the drag's, written before its first `then`; a `then` leg takes `over`, `hold` and `during`"),
                );
            }
            self.next();
            match w.as_str() {
                "then" => {
                    if to.is_some() {
                        return self.err("syntax-expected-step", "`drag to` takes no `then`: write the legs as `drag dx dy … then dx dy …`");
                    }
                    if path.len() == MOST_LEGS {
                        return self.err(
                            "syntax-expected-step",
                            format!("a drag takes at most {MOST_LEGS} `then` legs"),
                        );
                    }
                    let dx = self.step_number("the leg's dx in points")?;
                    let dy = self.step_number("the leg's dy in points")?;
                    path.push(DragLeg {
                        dx,
                        dy,
                        over: None,
                        hold: None,
                        during: Vec::new(),
                    });
                }
                "mouse" => mouse = true,
                "into" => {
                    self.expect_word("keyboard")?;
                    into = Some("keyboard".to_string());
                }
                "from" => {
                    let x = self.step_number("the start's x in the node's box")?;
                    let y = self.step_number("the start's y in the node's box")?;
                    from = Some((x, y));
                }
                "modifiers" => {
                    modifiers = Some(self.str_lit("the modifiers held, as \"Shift+Meta\"")?)
                }
                "press" => press = Some(self.step_number("milliseconds")?),
                "over" => leg.over = Some(self.step_number("milliseconds")?),
                "hold" => leg.hold = Some(self.step_number("milliseconds")?),
                "during" => {
                    let mut expects = 0usize;
                    while let TokenKind::Str(op) = self.peek_kind().clone() {
                        let op_span = self.peek().span;
                        self.next();
                        let parsed = parse_during_op(op, op_span)?;
                        if matches!(parsed, DuringOp::Expect(_)) {
                            if expects == MOST_DURING_EXPECTS {
                                return Err(SyntaxError {
                                    id: "syntax-expected-step",
                                    message: format!(
                                        "a drag leg takes at most {MOST_DURING_EXPECTS} `during` expectations"
                                    ),
                                    span: op_span, related: Vec::new() });
                            }
                            expects += 1;
                        }
                        leg.during.push(parsed);
                    }
                    if leg.during.is_empty() {
                        return self.err(
                            "syntax-expected-step",
                            "`during` takes quoted ops, as during \"clock +500\"",
                        );
                    }
                }
                _ => unreachable!("the words above"),
            }
        }
        // Checkpoint expectations require a moving leg or a stationary leg with `hold > 0`
        // (LLP 1080.000 §11 AR6). `drag to` resolves its delta from layout at run time and
        // stays refused when that travel is zero.
        let allows =
            |leg: &DragLeg| leg.dx != 0.0 || leg.dy != 0.0 || leg.hold.is_some_and(|h| h > 0.0);
        for (i, (check_motion, leg)) in std::iter::once((to.is_none(), &first))
            .chain(path.iter().map(|leg| (true, leg)))
            .enumerate()
        {
            if check_motion && !allows(leg) {
                if let Some(expect_span) = leg.during.iter().find_map(DuringOp::expect_span) {
                    let at_leg = if i == 0 {
                        String::new()
                    } else {
                        format!(" on leg {}", i + 1)
                    };
                    return Err(SyntaxError {
                        id: "syntax-expected-step",
                        message: format!(
                            "`during \"expect …\"`{at_leg} requires a leg that moves (non-zero dx or dy); stationary legs are refused"
                        ),
                        span: expect_span, related: Vec::new() });
                }
            }
        }
        let mut layout_targets = std::collections::HashSet::new();
        for leg in std::iter::once(&first).chain(path.iter()) {
            for op in &leg.during {
                if let DuringOp::Expect(step) = op {
                    if let Step::ExpectLayout {
                        target,
                        value,
                        span,
                        ..
                    } = step.as_ref()
                    {
                        layout_targets.insert(target.as_str());
                        if let LayoutOperand::BoxMeasure { target: rhs, .. } = value {
                            layout_targets.insert(rhs.as_str());
                        }
                        if layout_targets.len() > MOST_LAYOUT_TARGETS {
                            return Err(SyntaxError {
                                id: "syntax-expected-step",
                                message: format!(
                                    "a drag takes at most {MOST_LAYOUT_TARGETS} distinct `expect layout` targets"
                                ),
                                span: *span, related: Vec::new() });
                        }
                    }
                }
            }
        }
        debug_assert!(layout_targets.len() <= MOST_LAYOUT_TARGETS);
        debug_assert!(std::iter::once((to.is_none(), &first))
            .chain(path.iter().map(|leg| (true, leg)))
            .all(|(check_motion, leg)| {
                let mut expects = 0usize;
                for op in &leg.during {
                    if let DuringOp::Expect(step) = op {
                        expects += 1;
                        assert!(step.admitted_during_expect());
                    }
                }
                expects <= MOST_DURING_EXPECTS && (expects == 0 || !check_motion || allows(leg))
            }));
        Ok(Step::Drag {
            target,
            dx,
            dy,
            to,
            from,
            mouse,
            into,
            press,
            over: first.over,
            hold: first.hold,
            during: first.during,
            modifiers: modifiers.unwrap_or_default(),
            path,
            span,
        })
    }

    /// After `expect drag`: the node's `testId`, then `none`, `missing
    /// "<type>"`, or `has "<type>"` with an optional `== "<value>"` for a
    /// string and `name "<name>"` for a file.
    pub(super) fn expect_drag(&mut self, span: Span) -> R<Step> {
        const USAGE: &str = "`expect drag \"card-1016\" has \"image/jpeg\" name \"1016-thumb.jpg\"`, `has \"text/plain\" == \"Mount Fuji\"`, `missing \"text/plain\"` or `none`";
        let target = self.str_lit("a testId")?;
        let (kind, present) = if self.at_ident("none") {
            self.next();
            (None, false)
        } else if self.at_ident("has") || self.at_ident("missing") {
            let present = self.at_ident("has");
            self.next();
            (Some(self.str_lit("a type, as \"text/plain\"")?), present)
        } else {
            return self.err("syntax-expected-step", USAGE);
        };
        let (mut value, mut name) = (None, None);
        if present && self.at_punct("==") {
            self.next();
            value = Some(self.str_lit("the string the drag carries")?);
        }
        if present && self.at_ident("name") {
            self.next();
            name = Some(self.str_lit("the file's own name, as \"1016-thumb.jpg\"")?);
        }
        Ok(Step::ExpectDrag {
            target,
            kind,
            present,
            value,
            name,
            span,
        })
    }
}
