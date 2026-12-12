//! State assertions read literals or two paths from one agent reply.
use super::*;

impl Parser {
    /// A `state` reply record's path (`state.badge`, `state.extensions.in`,
    /// `state.failed["fetch(\"a.b\")"]`): a record name, then `.field` (any
    /// identifier, reserved words included), `.index`, or `["key"]` segments.
    pub(super) fn state_record_path(&mut self) -> R<String> {
        let mut out = match self.peek_kind().clone() {
            TokenKind::Ident(w) => {
                self.next();
                w
            }
            other => {
                return self.err(
                    "syntax-expected-name",
                    format!("expected a name, found {}", describe(&other)),
                );
            }
        };
        loop {
            if self.eat_punct(".") {
                out.push('.');
                match self.peek_kind().clone() {
                    TokenKind::Number(n)
                        if n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&n) =>
                    {
                        self.next();
                        out.push_str(&format!("{}", n as u64));
                    }
                    TokenKind::Ident(w) => {
                        self.next();
                        out.push_str(&w);
                    }
                    other => {
                        return self.err(
                            "syntax-expected-name",
                            format!(
                                "expected a field or a list index after `.`, found {}",
                                describe(&other)
                            ),
                        );
                    }
                }
            } else if self.eat_punct("[") {
                let key = match self.peek_kind().clone() {
                    TokenKind::Str(s) => {
                        self.next();
                        s
                    }
                    other => {
                        return self.err(
                            "syntax-expected-name",
                            format!(
                                "expected a quoted key inside `[...]`, found {}",
                                describe(&other)
                            ),
                        );
                    }
                };
                self.expect_punct("]")?;
                out.push('[');
                out.push_str(&steps::json_string(&key));
                out.push(']');
            } else {
                break;
            }
        }
        Ok(out)
    }

    /// A state's name, then fields and list indexes at any depth, joined by
    /// `.` (`gateway.state`, `rows.0`: feed F10, drums R7).
    pub(super) fn state_path(&mut self) -> R<String> {
        let (mut name, _) = self.ident()?;
        self.dotted_segments(&mut name)?;
        Ok(name)
    }

    fn dotted_segments(&mut self, out: &mut String) -> R<()> {
        while self.eat_punct(".") {
            if !out.is_empty() {
                out.push('.');
            }
            match self.peek_kind().clone() {
                TokenKind::Number(n)
                    if n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&n) =>
                {
                    self.next();
                    out.push_str(&format!("{}", n as u64));
                }
                TokenKind::Ident(_) => out.push_str(&self.ident()?.0),
                other => {
                    return self.err(
                        "syntax-expected-name",
                        format!(
                            "expected a field or a list index after `.`, found {}",
                            describe(&other)
                        ),
                    );
                }
            }
        }
        Ok(())
    }

    fn comparison_op(&mut self, verb: &str) -> R<StateComparison> {
        if self.eat_punct("==") {
            Ok(StateComparison::Equal)
        } else if self.eat_punct("!=") {
            Ok(StateComparison::NotEqual)
        } else if self.eat_punct(">=") {
            Ok(StateComparison::AtLeast)
        } else if self.eat_punct("<=") {
            Ok(StateComparison::AtMost)
        } else if self.at_ident("in") {
            self.next();
            Ok(StateComparison::In)
        } else {
            self.err(
                "syntax-expected-step",
                format!("`{verb}` takes `==`, `!=`, `>=`, `<=`, or `in`"),
            )
        }
    }

    fn at_step_end(&self) -> bool {
        matches!(
            self.peek_kind(),
            TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
        )
    }

    fn state_comparison(&mut self, verb: &str, span: Span) -> R<(StateComparison, StateOperand)> {
        let comparison = self.comparison_op(verb)?;
        let value = if self.at_ident("state") && matches!(self.peek2(), TokenKind::Ident(_)) {
            self.next();
            StateOperand::State(self.state_path()?)
        } else {
            StateOperand::Literal(match comparison {
                StateComparison::AtLeast | StateComparison::AtMost => {
                    Expr::Number(self.step_number("a numeric bound")?, span)
                }
                StateComparison::In => {
                    let mut values = vec![self.state_literal()?];
                    while !self.at_step_end() {
                        values.push(self.state_literal()?);
                    }
                    Expr::List(values, span)
                }
                StateComparison::Equal | StateComparison::NotEqual => self.state_literal()?,
            })
        };
        if !self.at_step_end() {
            return self.err(
                "syntax-expected-step",
                format!("`{verb}` compares literals or `state <path>`, not expressions"),
            );
        }
        Ok((comparison, value))
    }

    pub(super) fn expect_state(&mut self, span: Span) -> R<Step> {
        let dotted = self.eat_punct(".");
        let path = if dotted {
            self.state_record_path()?
        } else {
            self.state_path()?
        };
        let name = if dotted { format!(".{path}") } else { path };
        let (comparison, value) = self.state_comparison("expect state", span)?;
        if let (true, StateOperand::State(other)) = (dotted, &value) {
            return Err(SyntaxError {
                id: "syntax-expected-step",
                message: format!(
                    "`expect state{name}`: `expect state.<record>` compares with a literal, not `state {other}`"
                ),
                span, related: Vec::new() });
        }
        Ok(Step::ExpectState {
            name,
            comparison,
            value,
            span,
        })
    }

    pub(super) fn expect_sent(&mut self, span: Span) -> R<Step> {
        let (mut source, quoted) =
            match self.peek_kind().clone() {
                TokenKind::Str(s) => {
                    let tok = self.next();
                    if s.is_empty() || s.contains(['\t', '\r', '\n']) {
                        return Err(SyntaxError {
                        id: "syntax-expected-step",
                        message:
                            "`expect sent` takes a non-empty source name without tabs or newlines"
                                .into(),
                        span: tok.span, related: Vec::new() });
                    }
                    (s, true)
                }
                TokenKind::Ident(_) => (self.ident()?.0, false),
                other => {
                    return self.err(
                        "syntax-expected-step",
                        format!(
                            "`expect sent` takes a source name, found {}",
                            describe(&other)
                        ),
                    );
                }
            };
        let mut path = String::new();
        while self.eat_punct(".") {
            match self.peek_kind().clone() {
                TokenKind::Number(n)
                    if n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&n) =>
                {
                    self.next();
                    if !path.is_empty() {
                        path.push('.');
                    }
                    path.push_str(&format!("{}", n as u64));
                }
                TokenKind::Ident(_) => {
                    let seg = self.ident()?.0;
                    if !quoted && path.is_empty() && !source.contains('.') {
                        source.push('.');
                        source.push_str(&seg);
                    } else {
                        if !path.is_empty() {
                            path.push('.');
                        }
                        path.push_str(&seg);
                    }
                }
                other => {
                    return self.err(
                        "syntax-expected-name",
                        format!(
                            "expected a field or a list index after `.`, found {}",
                            describe(&other)
                        ),
                    );
                }
            }
        }
        let times = if self.at_ident("times") {
            if !path.is_empty() {
                return self.err(
                    "syntax-expected-step",
                    "`expect sent` takes either an argument path (`.0`) or `times`, not both",
                );
            }
            self.next();
            true
        } else {
            false
        };
        let (comparison, value) = self.state_comparison("expect sent", span)?;
        Ok(Step::ExpectSent {
            source,
            path,
            times,
            comparison,
            value,
            span,
        })
    }

    pub(super) fn expect_fetch(&mut self, span: Span) -> R<Step> {
        let prefix = self.launch_str("expect fetch", "a URL prefix")?;
        if prefix.contains(['\t', '\r', '\n']) {
            return self.err(
                "syntax-expected-step",
                "expect fetch: URL prefix cannot contain tabs or newlines",
            );
        }
        // `method` names the fixture's method, unless a comparison follows it: `method == "POST"`, `method in "PUT" …`.
        let compared = match self.peek2() {
            TokenKind::Punct(op) => matches!(*op, "==" | "!=" | ">=" | "<="),
            TokenKind::Ident(word) => {
                let third = &self.tokens[(self.pos + 2).min(self.tokens.len() - 1)].kind;
                word == "in" && matches!(third, TokenKind::Str(_))
            }
            _ => false,
        };
        let method = if self.at_ident("method") && !compared {
            self.next();
            let (name, mspan) = self.ident()?;
            if !is_http_token(&name) {
                return Err(SyntaxError {
                    id: "syntax-expected-step",
                    message: "expect fetch: method must be an HTTP token".into(),
                    span: mspan,
                    related: Vec::new(),
                });
            }
            Some(name.to_ascii_uppercase())
        } else {
            None
        };
        let (clause, cspan) = self.ident()?;
        let check = match clause.as_str() {
            "times" => {
                let comparison = self.comparison_op("expect fetch … times")?;
                let uint = |p: &mut Self| -> R<u32> {
                    let n = p.step_number("a nonnegative whole number")?;
                    if n.fract() != 0.0 || !(0.0..=u32::MAX as f64).contains(&n) {
                        return p.err(
                            "syntax-expected-step",
                            "`expect fetch … times` takes a nonnegative whole number",
                        );
                    }
                    Ok(n as u32)
                };
                let mut values = vec![uint(self)?];
                if comparison == StateComparison::In {
                    while !self.at_step_end() {
                        values.push(uint(self)?);
                    }
                }
                FetchCheck::Times { comparison, values }
            }
            "method" => {
                let (comparison, values) = self.fetch_strings("method", "an HTTP method")?;
                if let Some(bad) = values.iter().find(|m| !is_http_token(m)) {
                    return self.err(
                        "syntax-expected-step",
                        format!("expect fetch: method {bad:?} is not an HTTP token"),
                    );
                }
                let values = values.iter().map(|m| m.to_ascii_uppercase()).collect();
                FetchCheck::Method { comparison, values }
            }
            "body" => {
                let mut path = String::new();
                self.dotted_segments(&mut path)?;
                let comparison = self.comparison_op("expect fetch … body")?;
                let json = match comparison {
                    StateComparison::AtLeast | StateComparison::AtMost => {
                        let n = self.step_number("a numeric bound")?;
                        if n == 0.0 {
                            "0".into()
                        } else {
                            format!("{n}")
                        }
                    }
                    StateComparison::In => {
                        let mut items = vec![self.json_value()?];
                        while !self.at_step_end() {
                            items.push(self.json_value()?);
                        }
                        format!("[{}]", items.join(","))
                    }
                    StateComparison::Equal | StateComparison::NotEqual => self.json_value()?,
                };
                FetchCheck::Body {
                    path,
                    comparison,
                    json,
                }
            }
            "has" | "missing" => {
                self.expect_word("header")?;
                FetchCheck::HeaderPresence {
                    name: self.header_name()?,
                    present: clause == "has",
                }
            }
            "header" => {
                let name = self.header_name()?;
                if matches!(
                    name.as_str(),
                    "authorization" | "proxy-authorization" | "cookie"
                ) {
                    return Err(SyntaxError {
                        id: "syntax-expected-step",
                        message: format!(
                            "`expect fetch … header \"{name}\"`: credential headers (`authorization`, `proxy-authorization`, `cookie`) allow presence checks only (`has header \"{name}\"` or `missing header \"{name}\"`)"
                        ),
                        span, related: Vec::new() });
                }
                let (comparison, values) = self.fetch_strings("header", "a header value")?;
                FetchCheck::HeaderValue {
                    name,
                    comparison,
                    values,
                }
            }
            _ => {
                return Err(SyntaxError {
                    id: "syntax-expected-step",
                    message: format!(
                        "`expect fetch` takes `times`, `method`, `body`, `has header`, `missing header`, or `header`, not `{clause}`"
                    ),
                    span: cspan, related: Vec::new() });
            }
        };
        if !self.at_step_end() {
            return self.err(
                "syntax-expected-step",
                format!(
                    "`expect fetch` has unexpected trailing {}",
                    describe(self.peek_kind())
                ),
            );
        }
        Ok(Step::ExpectFetch {
            prefix,
            method,
            check,
            span,
        })
    }

    fn header_name(&mut self) -> R<String> {
        let raw_name = self.str_lit("a header name")?;
        if !is_http_token(&raw_name) {
            return self.err(
                "syntax-expected-step",
                "expect fetch: header name must be an HTTP token",
            );
        }
        Ok(raw_name.to_ascii_lowercase())
    }

    /// `== "<string>"`, `!= "<string>"` or `in "<string>" …` after `expect fetch … <clause>`.
    fn fetch_strings(&mut self, clause: &str, what: &str) -> R<(StateComparison, Vec<String>)> {
        let comparison = self.comparison_op(&format!("expect fetch … {clause}"))?;
        if matches!(
            comparison,
            StateComparison::AtLeast | StateComparison::AtMost
        ) {
            return self.err(
                "syntax-expected-step",
                format!("`expect fetch … {clause}` takes `==`, `!=`, or `in` with string values"),
            );
        }
        let mut values = vec![self.str_lit(what)?];
        if comparison == StateComparison::In {
            while !self.at_step_end() {
                values.push(self.str_lit(what)?);
            }
        }
        Ok((comparison, values))
    }

    /// A JSON value from its tokens, as JSON text. Its brackets may span lines.
    pub(super) fn json_value(&mut self) -> R<String> {
        let mut out = String::new();
        self.json_value_into(&mut out, 0)?;
        Ok(out)
    }

    fn json_value_into(&mut self, out: &mut String, depth: usize) -> R<()> {
        const MAX_JSON_DEPTH: usize = 128;
        use std::fmt::Write;
        let token = self.next();
        match token.kind {
            TokenKind::Json(raw) => out.push_str(&raw),
            TokenKind::Punct(open @ ("{" | "[")) => {
                if depth >= MAX_JSON_DEPTH {
                    return Err(SyntaxError {
                        id: "syntax-json-depth",
                        message: format!("JSON values nest more than {MAX_JSON_DEPTH} levels deep"),
                        span: token.span,
                        related: Vec::new(),
                    });
                }
                let close = if open == "{" { "}" } else { "]" };
                out.push_str(open);
                let mut first = true;
                while !self.eat_punct(close) {
                    if !first {
                        self.expect_punct(",")?;
                        out.push(',');
                    }
                    first = false;
                    if open == "{" {
                        out.push_str(&steps::json_string(&self.str_lit("a key")?));
                        self.expect_punct(":")?;
                        out.push(':');
                    }
                    self.json_value_into(out, depth + 1)?;
                }
                out.push_str(close);
            }
            TokenKind::Str(s) => out.push_str(&steps::json_string(&s)),
            TokenKind::Number(n) => {
                let _ = write!(out, "{n}");
            }
            TokenKind::Punct("-") if matches!(self.peek_kind(), TokenKind::Number(_)) => {
                let n = self.step_number("a number")?;
                let _ = write!(out, "-{n}");
            }
            TokenKind::Ident(w) if w == "true" || w == "false" || w == "null" => out.push_str(&w),
            other => {
                return Err(SyntaxError {
                    id: "syntax-expected-step",
                    message: format!(
                        "expected a JSON object, list, string, number, true, false or null, found {}",
                        describe(&other)
                    ),
                    span: token.span, related: Vec::new() });
            }
        }
        Ok(())
    }
}

/// An HTTP token (RFC 9110 §5.6.2), as a method or a header name is.
fn is_http_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// Verify every `expect fetch` names an `answer fetch` fixture declared in the
/// test's effective steps after applying file-level launch defaults and overrides
/// (`hold fetch` / `fail fetch` are not recorded in this slice and are refused by name).
pub(super) fn check_expect_fetches(file: &File, errors: &mut Vec<SyntaxError>) {
    fn walk<'a>(steps: &'a [Step], f: &mut impl FnMut(&'a Step)) {
        for step in steps {
            if let Step::Perf { steps, .. } = step {
                walk(steps, f);
            } else {
                f(step);
            }
        }
    }
    type FetchKey<'a> = (&'a str, Option<&'a str>);
    fn same_key(a: FetchKey<'_>, b: FetchKey<'_>) -> bool {
        match (a.1, b.1) {
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => {}
            (None, None) => {}
            _ => return false,
        }
        exact_grants::same_fault_prefix(a.0, b.0)
    }
    fn fmt_key((prefix, method): FetchKey<'_>) -> String {
        match method {
            Some(m) => format!("{prefix:?} method {}", m.to_ascii_uppercase()),
            None => format!("{prefix:?}"),
        }
    }
    fn record<'a>(
        step: &'a Step,
        answers: &mut Vec<FetchKey<'a>>,
        others: &mut Vec<(FetchKey<'a>, &'static str)>,
    ) {
        match step {
            Step::AnswerFetch { prefix, method, .. } => {
                let key = (prefix.as_str(), method.as_deref());
                if !answers.iter().any(|other| same_key(key, *other)) {
                    answers.push(key);
                }
            }
            Step::HoldFetch { prefix, method, .. } => {
                others.push(((prefix, method.as_deref()), "hold fetch"));
            }
            Step::FailFetch { prefix, .. } => others.push(((prefix, None), "fail fetch")),
            _ => {}
        }
    }
    for test in &file.tests {
        let mut expects = Vec::new();
        walk(&test.steps, &mut |step| {
            if let Step::ExpectFetch {
                prefix,
                method,
                span,
                ..
            } = step
            {
                expects.push(((prefix.as_str(), method.as_deref()), *span));
            }
        });
        if expects.is_empty() {
            continue;
        }
        let (mut answers, mut others) = (Vec::new(), Vec::new());
        for step in inherited_launch(&file.launch, &test.steps) {
            record(step, &mut answers, &mut others);
        }
        walk(&test.steps, &mut |step| {
            record(step, &mut answers, &mut others)
        });
        for (target, span) in expects {
            if answers.iter().any(|answer| same_key(*answer, target)) {
                continue;
            }
            let other = others.iter().find(|(k, _)| same_key(*k, target));
            let target = fmt_key(target);
            let message = if let Some((_, kind)) = other {
                format!("`expect fetch {target}`: no `answer fetch` fixture at this prefix (only `{kind}` is declared; `expect fetch` inspects `answer fetch` fixtures only)")
            } else if answers.is_empty() {
                format!("`expect fetch {target}`: no `answer fetch` fixture at this prefix")
            } else {
                format!("`expect fetch {target}`: no `answer fetch` fixture at this prefix; declared `answer fetch` fixtures: {}", answers.iter().copied().map(fmt_key).collect::<Vec<_>>().join(", "))
            };
            errors.push(SyntaxError {
                id: "syntax-expected-step",
                message,
                span,
                related: Vec::new(),
            });
        }
    }
}
