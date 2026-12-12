//! Font declarations and authored test steps.

use super::*;

impl Parser {
    /// `font "Name" = "path.ttf"`, or a block of `weight [weight] [italic] =
    /// path`: one weight, or a variable face's range of them.
    pub(super) fn font_decl(&mut self) -> R<FontDecl> {
        let span = self.expect_word("font")?;
        let name_span = self.peek().span;
        let name = self.str_lit("a declared family name")?;
        self.names.names.insert(span, name_span);
        if self.eat_punct("=") {
            let source = self.str_lit("a TTF, OTF or WOFF2 source path")?;
            self.newline()?;
            return Ok(FontDecl {
                name,
                faces: vec![FontFaceDecl {
                    weight: None,
                    italic: false,
                    source,
                    span,
                }],
                span,
            });
        }
        self.newline()?;
        let faces = self.block(|p| {
            let token = p.next();
            let weight = |n: f64, span| {
                if n.fract() != 0.0 || !(1.0..=1000.0).contains(&n) {
                    return Err(SyntaxError {
                        id: "syntax-font-weight",
                        message: format!("font face weight `{n}` is not a whole number from 1 to 1000"),
                        span, related: Vec::new() });
                }
                Ok(n as u16)
            };
            let TokenKind::Number(n) = token.kind else {
                return Err(SyntaxError {
                    id: "syntax-font-weight",
                    message: "a font face starts with a whole CSS weight from 1 to 1000".into(),
                    span: token.span, related: Vec::new() });
            };
            let low = weight(n, token.span)?;
            let high = match p.peek_kind().clone() {
                TokenKind::Number(n) => {
                    let span = p.next().span;
                    let high = weight(n, span)?;
                    if high < low {
                        return Err(SyntaxError {
                            id: "syntax-font-weight",
                            message: format!("font face weight range `{low} {high}` runs backwards; write the lighter weight first"),
                            span, related: Vec::new() });
                    }
                    high
                }
                _ => low,
            };
            let italic = if p.at_ident("italic") {
                p.next();
                true
            } else {
                false
            };
            p.expect_punct("=")?;
            let source = p.str_lit("a TTF, OTF or WOFF2 source path")?;
            p.newline()?;
            Ok(FontFaceDecl {
                weight: Some([low, high]),
                italic,
                source,
                span: token.span,
            })
        })?;
        if faces.is_empty() {
            return Err(SyntaxError {
                id: "syntax-font-faces",
                message: format!("`font \"{name}\"` needs at least one face"),
                span,
                related: Vec::new(),
            });
        }
        Ok(FontDecl { name, faces, span })
    }

    pub(super) fn str_lit(&mut self, what: &str) -> R<String> {
        match self.peek_kind().clone() {
            TokenKind::Str(s) => {
                self.next();
                Ok(s)
            }
            other => self.err(
                "syntax-expected-string",
                format!("expected {what} in quotes, found {}", describe(&other)),
            ),
        }
    }

    /// `test "name"` with a block of steps (LLP 1017 P7): the agent API's
    /// operations by their names, and `expect` lines over their replies.
    pub(super) fn test_decl(&mut self) -> R<TestDecl> {
        let span = self.expect_word("test")?;
        let name = self.str_lit("the test's name")?;
        let hosts = self.test_hosts()?;
        self.newline()?;
        let steps = self.block(|p| p.step())?;
        // The viewport, the date, the zone, the locale and the seed are the
        // session's: it opens with them, before any other step.
        let leading = steps
            .iter()
            .take_while(|s| !launch_word(s).is_empty())
            .count();
        // Fetch faults and preferences may also change between steps.
        let late = steps[leading..].iter().find(|s| {
            !launch_word(s).is_empty()
                && !matches!(
                    s,
                    Step::FailFetch { .. }
                        | Step::FailSource { .. }
                        | Step::AnswerFetch { .. }
                        | Step::AnswerStream { .. }
                        | Step::AnswerSource { .. }
                        | Step::HoldFetch { .. }
                        | Step::HoldSource { .. }
                        | Step::Prefer { .. }
                        | Step::PreferExtension { .. }
                )
        });
        if let Some(late) = late {
            return Err(SyntaxError {
                id: "syntax-expected-step",
                message: format!(
                    "`{}` leads a test's steps: its session opens with it, before any other step",
                    launch_word(late)
                ),
                span: late.span(),
                related: Vec::new(),
            });
        }
        for (i, a) in steps[..leading].iter().enumerate() {
            if let Some(first) = steps[..i].iter().find(|b| same_launch(a, b)) {
                return duplicate("launch line", launch_word(a), a.span(), first.span());
            }
        }
        if let Some(Step::ExpectPerf { span, .. }) = steps
            .iter()
            .take_while(|s| !matches!(s, Step::Perf { .. }))
            .find(|s| matches!(s, Step::ExpectPerf { .. }))
        {
            return Err(SyntaxError {
                id: "syntax-expected-step",
                message: "`expect perf` reads the counts of a `perf` block before it, and this test has none yet".into(),
                span: *span, related: Vec::new() });
        }
        Ok(TestDecl {
            name,
            hosts,
            steps,
            span,
        })
    }

    /// `perf` and its indented steps (LLP 1146 D3). The counts repeat only on
    /// the agent's clock, so a step that waits on the wall clock is refused.
    fn perf_block(&mut self, span: Span) -> R<Step> {
        self.newline()?;
        let steps = self.required_block(span, "`perf`", |p| p.step())?;
        for step in &steps {
            let refused = match step {
                Step::Perf { .. } | Step::ExpectPerf { .. } => Some("a `perf` block measures steps; its `expect perf` lines follow it, and blocks do not nest".to_string()),
                Step::Rotate { .. } => Some("`rotate` waits for the scene on the wall clock, so it cannot run in a `perf` block".to_string()),
                Step::Fold { .. } => Some("`fold` waits for the simulator hinge on the wall clock, so it cannot run in a `perf` block".to_string()),
                Step::Background { .. } => Some("`background` waits on iOS and the wall clock, so it cannot run in a `perf` block".to_string()),
                Step::AwaitKeyboard { .. } => Some("`await keyboard` waits on the wall clock, so it cannot run in a `perf` block".to_string()),
                Step::Session { .. } => Some("a `perf` block measures one session's work: put `session` before the block".to_string()),
                // `clock +N real`, `clock held` and `clock until` let real
                // time pass while the agent's clock stands.
                Step::Clock { arg, .. }
                    if arg.ends_with(" real")
                        || arg == "held"
                        || arg.starts_with("held ")
                        || arg.starts_with("until ") =>
                {
                    Some(format!("`clock {arg}` lets the wall clock run, so the counts would depend on the machine's speed; step the agent's clock (`clock +N`, `clock data`, `clock settle`)"))
                }
                s if !launch_word(s).is_empty() => Some(format!("`{}` is a launch line and leads the test, not a `perf` block", launch_word(s))),
                _ => None,
            };
            if let Some(message) = refused {
                return Err(SyntaxError {
                    id: "syntax-expected-step",
                    message,
                    span: step.span(),
                    related: Vec::new(),
                });
            }
        }
        Ok(Step::Perf { steps, span })
    }

    /// `expect perf query <resource>|built "<name>"|evaluated "<name>" ==|<= n`.
    fn expect_perf(&mut self, span: Span) -> R<Step> {
        let subject = match self.peek_kind() {
            TokenKind::Ident(w) if ["query", "built", "evaluated"].contains(&w.as_str()) => w.clone(),
            other => {
                return self.err(
                    "syntax-expected-step",
                    format!("`expect perf` counts `query <resource>`, `built \"<testId or component>\"` or `evaluated \"<testId or component>\"`, found {}", describe(other)),
                )
            }
        };
        self.next();
        let target = if subject == "query" {
            self.ident()?.0
        } else {
            self.str_lit("a testId or a component's name")?
        };
        let at_most = if self.eat_punct("<=") {
            true
        } else {
            self.expect_punct("==")?;
            false
        };
        let value = match *self.peek_kind() {
            TokenKind::Number(n) if n >= 0.0 && n.fract() == 0.0 && n <= u32::MAX as f64 => {
                n as u32
            }
            ref other => {
                return self.err(
                    "syntax-expected-step",
                    format!(
                        "`expect perf` compares with a whole count, found {}",
                        describe(other)
                    ),
                )
            }
        };
        self.next();
        Ok(Step::ExpectPerf {
            subject,
            target,
            at_most,
            value,
            span,
        })
    }

    /// `on web, macos` after a test's name: the hosts the driver runs it on.
    fn test_hosts(&mut self) -> R<Vec<String>> {
        let mut hosts = Vec::new();
        if !self.at_ident("on") {
            return Ok(hosts);
        }
        self.next();
        loop {
            let host = match self.peek_kind() {
                TokenKind::Ident(w) if TEST_HOSTS.contains(&w.as_str()) => w.clone(),
                other => {
                    return self.err(
                        "syntax-expected",
                        format!(
                            "expected a host ({}), found {}",
                            TEST_HOSTS.join(", "),
                            describe(other)
                        ),
                    )
                }
            };
            let span = self.next().span;
            if hosts.contains(&host) {
                return Err(SyntaxError {
                    id: "syntax-expected",
                    message: format!("`{host}` is named twice"),
                    span,
                    related: Vec::new(),
                });
            }
            hosts.push(host);
            if !self.eat_punct(",") {
                return Ok(hosts);
            }
        }
    }

    /// A launch line's quoted value.
    pub(super) fn launch_str(&mut self, word: &str, what: &str) -> R<String> {
        match self.peek_kind().clone() {
            TokenKind::Str(s) if !s.is_empty() => {
                self.next();
                Ok(s)
            }
            other => self.err(
                "syntax-expected-step",
                format!(
                    "`{word}` takes {what} in quotes, found {}",
                    describe(&other)
                ),
            ),
        }
    }

    /// A viewport, `1200x800` (the lexer reads `1200` and then the word
    /// `x800`), in whole points.
    fn viewport(&mut self, word: &str) -> R<(f64, f64)> {
        let width = self.step_number("the viewport's width, as 1200x800")?;
        let height = match self.peek_kind().clone() {
            TokenKind::Ident(w) if w.starts_with('x') && w[1..].parse::<u32>().is_ok() => {
                self.next();
                w[1..].parse::<u32>().unwrap_or_default() as f64
            }
            other => {
                return self.err(
                    "syntax-expected-step",
                    format!(
                        "`{word}` takes a viewport as 1200x800, found {}",
                        describe(&other)
                    ),
                )
            }
        };
        if width.fract() != 0.0 || width < 1.0 || height < 1.0 {
            return self.err(
                "syntax-expected-step",
                format!("`{word}` takes whole points, as 1200x800"),
            );
        }
        Ok((width, height))
    }

    /// A step's number, a leading `-` included (a drag's offsets).
    pub(super) fn step_number(&mut self, what: &str) -> R<f64> {
        let negative = self.eat_punct("-");
        match self.peek_kind().clone() {
            TokenKind::Number(n) => {
                self.next();
                Ok(if negative { -n } else { n })
            }
            other => self.err(
                "syntax-expected-step",
                format!("expected {what}, found {}", describe(&other)),
            ),
        }
    }

    /// `request METHOD "/path" [json] [as persona]` (LLP 1116.006 D8): a
    /// write through the app's server as another person, by the driver.
    fn request_step(&mut self, span: Span) -> R<Step> {
        const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];
        let method = match self.peek_kind().clone() {
            TokenKind::Ident(m) if METHODS.contains(&m.as_str()) => {
                self.next();
                m
            }
            other => {
                return self.err(
                    "syntax-expected-step",
                    format!(
                        "`request` takes a method (GET, POST, PUT, PATCH or DELETE), then a path in quotes, as `request POST \"/items\" {{\"title\": \"Bread\"}} as grace`, then optionally `expect 409`; found {}",
                        describe(&other)
                    ),
                )
            }
        };
        let path = self.launch_str("request", "a path under the app's server, as \"/items\",")?;
        if !(path.starts_with('/') || path.starts_with("http://") || path.starts_with("https://")) {
            return Err(SyntaxError {
                id: "syntax-expected-step",
                message: format!("`request` takes a path under the app's server, starting with `/` (\"/items\"), or a whole URL, not {path:?}"),
                span, related: Vec::new() });
        }
        // Any JSON value; `as` and `expect`, the only other words after the
        // path, are not JSON.
        let body = match self.peek_kind() {
            TokenKind::Punct("{" | "[" | "-") | TokenKind::Str(_) | TokenKind::Number(_) => {
                Some(self.json_value()?)
            }
            TokenKind::Ident(w) if matches!(w.as_str(), "true" | "false" | "null") => {
                Some(self.json_value()?)
            }
            _ => None,
        };
        let persona = if self.at_ident("as") {
            self.next();
            match self.peek_kind().clone() {
                TokenKind::Ident(w) | TokenKind::Str(w) if !w.is_empty() => {
                    self.next();
                    Some(w)
                }
                other => {
                    return self.err(
                        "syntax-expected-step",
                        format!(
                            "`as` takes the persona whose token the request carries, as `as grace` (`as \"token-grace\"`), found {}",
                            describe(&other)
                        ),
                    )
                }
            }
        } else {
            None
        };
        // LLP 1116.010 D3: `expect 409`, the status a refusal answers.
        let status = if self.at_ident("expect") {
            self.next();
            match self.peek_kind().clone() {
                TokenKind::Number(n) if n.fract() == 0.0 && (100.0..=599.0).contains(&n) => {
                    self.next();
                    Some(n as u16)
                }
                other => {
                    return self.err(
                        "syntax-expected-step",
                        format!(
                            "`expect` takes the status the server must answer, as `expect 409`, found {}",
                            describe(&other)
                        ),
                    )
                }
            }
        } else {
            None
        };
        Ok(Step::Request {
            method,
            path,
            body,
            persona,
            status,
            span,
        })
    }

    /// `clock until state <path> == <literal> within <ms>` or
    /// `clock until state.<record> == <literal> within <ms>` (rules/DEFERRED.md,
    /// "Agent API", 2026-10-26), after `until`: the driver's own words, the
    /// literal as JSON text.
    fn clock_until(&mut self) -> R<String> {
        if !self.at_ident("state") {
            return self.err(
                "syntax-expected-step",
                "`clock until` takes `state <name> == <literal> within <ms>` or `state.<record> == <literal> within <ms>`",
            );
        }
        self.next();
        let dotted = self.eat_punct(".");
        let path = if dotted {
            self.state_record_path()?
        } else {
            self.state_path()?
        };
        let subject = if dotted {
            format!("state.{path}")
        } else {
            format!("state {path}")
        };
        self.expect_punct("==")?;
        let value = if self.eat_punct("[") {
            let mut items = Vec::new();
            while !self.eat_punct("]") {
                if !items.is_empty() {
                    self.expect_punct(",")?;
                }
                items.push(self.until_scalar(&subject)?);
            }
            format!("[{}]", items.join(","))
        } else {
            self.until_scalar(&subject)?
        };
        if !self.at_ident("within") {
            let found = describe(&self.peek_kind().clone());
            return self.err(
                "syntax-expected-step",
                format!("expected `within <ms>` after `clock until {subject} == {value}`, found {found}: the wall-clock bound"),
            );
        }
        self.next();
        let ms = self.step_number("the bound in milliseconds")?;
        if ms.fract() != 0.0 || !(1.0..=3_600_000.0).contains(&ms) {
            return self.err(
                "syntax-expected-step",
                format!("`within` takes whole milliseconds, up to an hour, not {ms}"),
            );
        }
        Ok(format!("until {subject} == {value} within {ms}"))
    }

    /// One scalar of `clock until state`'s literal, as JSON text.
    fn until_scalar(&mut self, subject: &str) -> R<String> {
        let token = self.next();
        Ok(match token.kind {
            TokenKind::Str(s) => json_string(&s),
            // A number too large for a double is no JSON the driver reads back.
            TokenKind::Number(n) if n.is_finite() => format!("{n}"),
            TokenKind::Punct("-") if matches!(self.peek_kind(), TokenKind::Number(n) if n.is_finite()) => {
                format!("-{}", self.step_number("a number")?)
            }
            TokenKind::Ident(w) if w == "true" || w == "false" || w == "null" => w,
            other => {
                return Err(SyntaxError {
                    id: "syntax-expected-step",
                    message: format!(
                        "`clock until {subject} ==` takes a string, a number, true, false, null or a list of them, not {}",
                        describe(&other)
                    ),
                    span: token.span, related: Vec::new() })
            }
        })
    }

    pub(super) fn step(&mut self) -> R<Step> {
        let (word, span) = match self.peek_kind().clone() {
            TokenKind::Ident(w) => (w, self.peek().span),
            other => {
                return self.err(
                    "syntax-expected-step",
                    format!(
                    "expected `tap`, `scroll`, `type`, `pick`, `authorize`, `presence`, `clock`, `fold`, `rotate`, `resize`, `reload`, `close`, `back`, `session`, `screenshot`, `fail fetch`, `answer fetch`, `answer source`, `pass fetch`, `prefer`, `request`, `expect`, or a launch line (`size`, `epoch`, `time-zone`, `locale`, `seed`, `signed-in`, `stored`, `fresh`, `before data`, `fail fetch`), found {}",
                    describe(&other)
                ),
                )
            }
        };
        self.next();
        let step = match word.as_str() {
            "prefer" if self.at_ident("midi") => return self.prefer_midi(span),
            "prefer" => {
                // A module's permission is dotted (`permission.notifications`).
                let (mut name, name_span) = self.ident()?;
                while self.eat_punct(".") {
                    name.push('.');
                    name.push_str(&self.ident()?.0);
                }
                if prefer_key(&name) == "extension" && name != "extension" {
                    return Err(SyntaxError { id: "syntax-expected-step", message: "write `prefer extension <extension>.<name>=<JSON>|clear`".into(), span: name_span, related: Vec::new() });
                }
                if name == "extension" {
                    let (key, _) = self.ident()?;
                    if !key.contains('.') {
                        return self.err("syntax-expected-step", "expected <extension>.<name>=<JSON>|clear");
                    }
                    self.expect_punct("=")?;
                    let value = if self.at_ident("clear") {
                        self.next();
                        None
                    } else {
                        Some(self.json_value()?)
                    };
                    self.newline()?;
                    return Ok(Step::PreferExtension { key, value, span });
                }
                if prefer_key(&name) == "platform" {
                    let token = self.next();
                    let platform = match token.kind {
                        TokenKind::Ident(value) | TokenKind::Str(value) => value,
                        _ => {
                            return Err(SyntaxError {
                                id: "syntax-expected-step",
                                message: format!(
                                    "`prefer platform` takes one of {}",
                                    PLATFORMS.join(", ")
                                ),
                                span: token.span, related: Vec::new() })
                        }
                    };
                    if !PLATFORMS.contains(&platform.as_str()) {
                        return Err(SyntaxError {
                            id: "syntax-expected-step",
                            message: format!(
                                "`prefer platform` takes one of {}; got `{platform}`",
                                PLATFORMS.join(", ")
                            ),
                            span: token.span, related: Vec::new() });
                    }
                    self.newline()?;
                    return Ok(Step::PreferPlatform { platform, span });
                }
                if prefer_key(&name) == "mode" && matches!(self.peek2(), TokenKind::Punct("=")) {
                    return Err(SyntaxError {
                        id: "syntax-drive-only-preference",
                        message: "`prefer mode` pins a mode in an agent drive. Use `prefer mode <axis>=<value>` there".into(),
                        span: name_span, related: Vec::new() });
                }
                let value = match self.next() {
                    Token { kind: TokenKind::Ident(value) | TokenKind::Str(value), .. } => value,
                    token => return Err(SyntaxError {
                        id: "syntax-expected-step",
                        message: "`prefer` takes a media feature, a page fact (including `root-font-size`) or a module permission and its value. Quote numbers and values with punctuation, as `prefer root-font-size \"24\"` or `prefer permission.notifications granted`. Use `prefer extension <extension>.<name>=<JSON>|clear` for a package substitute. Folds (`posture`, `segments`, `gap`) and mode pins require an agent drive".into(),
                        span: token.span, related: Vec::new() }),
                };
                Step::Prefer { name, value, span }
            }
            "scroll" => Step::Scroll {
                target: self.str_lit("a testId")?,
                span,
            },
            "tap" => self.tap_step(span)?,
            "type" => {
                let target = self.str_lit("a testId")?;
                if target.starts_with('@') {
                    self.ticket_step(&target, span, true)?
                } else if self.at_ident("key") {
                    self.next();
                    let key = self.str_lit("the key's name")?;
                    // `down` / `up` / `for <ms>`: one of them, on the virtual clock (platformer R7).
                    let (mut phase, mut duration) = (None, None);
                    if self.at_ident("down") || self.at_ident("up") {
                        phase = Some(if self.at_ident("down") { "down" } else { "up" }.to_string());
                        self.next();
                    } else if self.at_ident("for") {
                        self.next();
                        let ms = self.step_number("milliseconds the key stays down")?;
                        if !ms.is_finite() || ms < 0.0 {
                            return self.err(
                                "syntax-expected-step",
                                "`for` takes a nonnegative number of milliseconds",
                            );
                        }
                        duration = Some(ms);
                    }
                    if (phase.is_some() && self.at_ident("for"))
                        || (duration.is_some() && (self.at_ident("down") || self.at_ident("up")))
                    {
                        return self.err(
                            "syntax-expected-step",
                            "`key` takes `down`, `up`, or `for <ms>`, not both",
                        );
                    }
                    Step::Key {
                        target,
                        key,
                        phase,
                        duration,
                        span,
                    }
                } else if self.at_ident("copy") || self.at_ident("cut") || self.at_ident("paste") {
                    let edit = if self.at_ident("copy") { "copy" } else if self.at_ident("cut") { "cut" } else { "paste" };
                    self.next();
                    let text = if edit == "paste" { self.str_lit("the pasted text")? } else { String::new() };
                    Step::Clipboard { target, edit: edit.into(), text, span }
                } else {
                    let text = self.str_lit("the text")?;
                    let append = self.at_ident("append");
                    if append {
                        self.next();
                    }
                    Step::Type {
                        target,
                        text,
                        append,
                        span,
                    }
                }
            }
            // `pick "id" "path"…` or `pick "id" cancel` (files F11).
            "pick" => {
                let target = self.str_lit("the picker's node id, or its capability")?;
                let mut paths = Vec::new();
                if self.at_ident("cancel") {
                    self.next();
                } else {
                    paths.push(self.str_lit("a path to choose, or `cancel`")?);
                    while let TokenKind::Str(path) = self.peek_kind().clone() {
                        self.next();
                        paths.push(path);
                    }
                }
                Step::Pick {
                    target,
                    paths,
                    span,
                }
            }
            "presence" => {
                let expected = "`presence` takes one answer: `allow`, `cancel`, `fail`, `lockout` or `invalidated`";
                let answer = match self.peek_kind().clone() {
                    TokenKind::Ident(answer) => {
                        self.next();
                        answer
                    }
                    _ => return self.err("syntax-expected-step", expected),
                };
                if !matches!(answer.as_str(), "allow" | "cancel" | "fail" | "lockout" | "invalidated")
                    || !matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Eof)
                {
                    return self.err("syntax-expected-step", expected);
                }
                Step::Presence { answer, span }
            }
            // `authorize` or `authorize cancel` (LLP 1146 D4).
            "authorize" => {
                let cancel = self.at_ident("cancel");
                if cancel {
                    self.next();
                }
                if !matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Eof) {
                    return self.err(
                        "syntax-expected-step",
                        "`authorize` takes nothing or `cancel`: it completes the held sign-in against the app's fixture server, or cancels it",
                    );
                }
                Step::Authorize { cancel, span }
            }
            "rotate" => {
                let (orientation, _) = self.ident()?;
                if !matches!(orientation.as_str(), "portrait" | "portraitUpsideDown" | "landscapeLeft" | "landscapeRight") {
                    return self.err("syntax-expected-step", "rotate takes portrait, portraitUpsideDown, landscapeLeft or landscapeRight");
                }
                Step::Rotate { orientation, span }
            }
            "fold" => {
                let degrees = self.step_number("a fold angle from 0 through 180 degrees")?;
                if !(0.0..=180.0).contains(&degrees) {
                    return self.err("syntax-expected-step", "fold takes a hinge angle from 0 through 180 degrees");
                }
                Step::Fold { degrees, span }
            }
            "background" => {
                let ms = self.step_number("the time away in milliseconds")?;
                if ms.fract() != 0. || !(0.0..=i32::MAX as f64).contains(&ms) {
                    return self.err("syntax-expected-step", "background takes a whole number of milliseconds from 0 through 2147483647");
                }
                Step::Background { ms: ms as u32, span }
            }
            "keyboard" => self.keyboard_step(span)?,
            "await" => self.await_step(span)?,
            "clock" => {
                let arg = match self.peek_kind().clone() {
                    TokenKind::Ident(w) if w == "settle" || w == "data" => {
                        self.next();
                        w
                    }
                    // `clock held [<resource>…] [<n>s|<n>ms]`: real time passes, the
                    // clock frozen, until each held request (LLP 1016.000 D9), or
                    // each named, has had a reply, within the bound (the driver's
                    // `clock held`, 20 s unless given).
                    TokenKind::Ident(w) if w == "held" => {
                        self.next();
                        let mut arg = w;
                        while let TokenKind::Ident(name) = self.peek_kind().clone() {
                            self.next();
                            arg.push(' ');
                            arg.push_str(&name);
                        }
                        if let TokenKind::Number(n) = self.peek_kind().clone() {
                            self.next();
                            match self.peek_kind().clone() {
                                TokenKind::Ident(unit) if unit == "s" || unit == "ms" => {
                                    self.next();
                                    arg.push_str(&format!(" {n}{unit}"));
                                }
                                other => {
                                    return self.err(
                                        "syntax-expected-step",
                                        format!(
                                            "expected `s` or `ms` after `clock held`'s bound {n}, found {}",
                                            describe(&other)
                                        ),
                                    )
                                }
                            }
                        }
                        arg
                    }
                    // `clock until state <path> == <literal> within <ms>`: the wall
                    // clock passes, the clock frozen, until the state holds.
                    TokenKind::Ident(w) if w == "until" => {
                        self.next();
                        self.clock_until()?
                    }
                    TokenKind::Punct("+") => {
                        self.next();
                        match self.peek_kind().clone() {
                            TokenKind::Number(n) => {
                                self.next();
                                // `clock +ms real`: that much real time passes
                                // with the clock (media, the network: LLP 1042 §3).
                                match self.peek_kind() {
                                    TokenKind::Ident(w) if w == "real" => {
                                        self.next();
                                        format!("+{n} real")
                                    }
                                    _ => format!("+{n}"),
                                }
                            }
                            other => {
                                return self.err(
                                    "syntax-expected-step",
                                    format!(
                                        "expected milliseconds after `+`, found {}",
                                        describe(&other)
                                    ),
                                )
                            }
                        }
                    }
                    TokenKind::Number(n) => {
                        self.next();
                        format!("{n}")
                    }
                    other => {
                        return self.err(
                            "syntax-expected-step",
                            format!(
                                "`clock` takes `settle`, `data`, `held`, `until state`, `+ms`, `+ms real`, or `ms`, found {}",
                                describe(&other)
                            ),
                        )
                    }
                };
                Step::Clock { arg, span }
            }
            // `size 1200x800`, as the driver's `--size` (the lexer reads
            // `1200` and then the word `x800`).
            "size" => {
                let (width, height) = self.viewport("size")?;
                Step::Size {
                    width,
                    height,
                    span,
                }
            }
            // `resize 800x600`: the window, mid-test (reader: repagination;
            // the driver's `resize`, a desktop window's or the browser's).
            "resize" => {
                let (width, height) = self.viewport("resize")?;
                Step::Resize {
                    width,
                    height,
                    span,
                }
            }
            // `epoch "2026-09-21T12:00:00Z"`, `epoch 1790000000000` or
            // `epoch now` (the machine's clock, read once at launch, for a
            // test against a live backend): the driver's `--epoch`, which its
            // launch facts check again.
            "epoch" => {
                let value = match self.peek_kind().clone() {
                    TokenKind::Number(n) if n.fract() == 0.0 && n >= 0.0 => {
                        self.next();
                        format!("{n}")
                    }
                    TokenKind::Str(s) if iso_date(&s) => {
                        self.next();
                        s
                    }
                    TokenKind::Ident(w) if w == "now" => {
                        self.next();
                        w
                    }
                    other => {
                        return self.err(
                            "syntax-expected-step",
                            format!(
                                "`epoch` takes an ISO date in quotes, as \"2026-09-21T12:00:00Z\", whole Unix milliseconds, or `now` (the machine's clock at launch), found {}",
                                describe(&other)
                            ),
                        )
                    }
                };
                Step::Epoch { value, span }
            }
            "time-zone" => Step::TimeZone {
                zone: self.launch_str("time-zone", "an IANA zone, as \"America/New_York\",")?,
                span,
            },
            "locale" => Step::Locale {
                tag: self.launch_str("locale", "a BCP 47 tag, as \"fr-FR\",")?,
                span,
            },
            // @ref LLP 1153 D5 — `at "/item/7#moves"`: where the app opens.
            "at" => {
                let location = self.launch_str("at", "a location, as \"/item/7#moves\",")?;
                if !location.starts_with('/') {
                    return self.err(
                        "syntax-expected-step",
                        format!("`at` takes a path that starts with `/`, as \"/item/7#moves\", found {location:?}"),
                    );
                }
                Step::At { location, span }
            }
            "signed-in" => Step::SignedIn {
                key: self.launch_str("signed-in", "the provider's secret.keep name")?,
                account: self.json_value()?,
                span,
            },
            // @ref LLP 1018.000 D1 — `secret "<name>" "<value>"`: a plain secret.keep seed.
            "secret" => Step::Secret {
                name: self.launch_str("secret", "a plain secret.keep grant name")?,
                value: self.launch_str("secret", "the seeded secret text")?,
                span,
            },
            "stored" => Step::Stored {
                name: self.ident()?.0,
                window: false,
                value: self.json_value()?,
                span,
            },
            "seed" => {
                let seed = self.step_number("the seed, a whole number")?;
                // Below 2^32, as every host draws it (LLP 1116.005 D5).
                if seed.fract() != 0.0 || !(0.0..=4_294_967_295.0).contains(&seed) {
                    return self.err(
                        "syntax-expected-step",
                        "`seed` takes a whole number from 0 through 2^32 - 1 (4294967295), as every host's launch seed is",
                    );
                }
                Step::Seed { seed, span }
            }
            // @ref LLP 1086 D13 — `fresh ["seed.json"]`: the Snapback dev
            // server emptied (and seeded) before the test opens.
            "fresh" => {
                let seed = match self.peek_kind().clone() {
                    TokenKind::Str(_) => Some(self.launch_str("fresh", "a seed file's path ([{\"table\", \"row\"}, …])")?),
                    _ => None,
                };
                Step::Fresh { seed, span }
            }
            // `before data`: the first step does not wait for the app's data.
            "before" => {
                if !self.at_ident("data") {
                    return self.err(
                        "syntax-expected-step",
                        "`before` takes `data`: `before data`, the test's first step before the app's data lands",
                    );
                }
                self.next();
                Step::BeforeData { span }
            }
            // @ref LLP 1103 D3 — `fail fetch "<prefix>" [times N]`, `fail source <name> ["<message>"] [times N]`,
            // `pass fetch|stream "<prefix>"`, `pass source <name>`.
            "pass" => {
                if self.at_ident("fetch") {
                    self.next();
                    Step::PassFetch {
                        prefix: self.launch_str("pass fetch", "the URL prefix a fetch starts with")?,
                        span,
                    }
                } else if self.at_ident("stream") {
                    self.next();
                    Step::PassStream {
                        prefix: self.launch_str("pass stream", "the URL prefix a stream starts with")?,
                        span,
                    }
                } else if self.at_ident("source") {
                    self.next();
                    let source = self.source_fault_name("pass source")?;
                    Step::PassSource { source, span }
                } else {
                    return self.err(
                        "syntax-expected-step",
                        "`pass` takes `fetch`, `stream`, or `source`: `pass fetch \"https://api.example.com/\"`, `pass stream \"https://api.example.com/\"`, or `pass source loadItems`",
                    );
                }
            }
            "fail" => {
                if self.at_ident("source") {
                    self.next();
                    let source = self.source_fault_name("fail source")?;
                    let message = if matches!(self.peek_kind(), TokenKind::Str(_)) {
                        Some(self.str_lit("the error message")?)
                    } else {
                        None
                    };
                    let times = if self.at_ident("times") {
                        self.next();
                        let n = self.step_number("how many source calls fail, a positive whole number")?;
                        if n.fract() != 0.0 || !(1.0..=u32::MAX as f64).contains(&n) {
                            return self.err(
                                "syntax-expected-step",
                                "`fail source … times` takes a positive whole number",
                            );
                        }
                        Some(n as u32)
                    } else {
                        None
                    };
                    Step::FailSource {
                        source,
                        message,
                        times,
                        span,
                    }
                } else if self.at_ident("fetch") {
                    self.next();
                    let prefix = self.launch_str("fail fetch", "the URL prefix a fetch starts with")?;
                    let times = if self.at_ident("times") {
                        self.next();
                        let n = self.step_number("how many fetches fail, a positive whole number")?;
                        if n.fract() != 0.0 || !(1.0..=u32::MAX as f64).contains(&n) {
                            return self.err(
                                "syntax-expected-step",
                                "`fail fetch … times` takes a positive whole number",
                            );
                        }
                        Some(n as u32)
                    } else {
                        None
                    };
                    Step::FailFetch { prefix, times, span }
                } else {
                    return self.err(
                        "syntax-expected-step",
                        "`fail` takes `fetch` or `source`: `fail fetch \"https://api.example.com/\"` or `fail source loadItems` (to fail a stream, write `answer stream` with a `fail \"...\"` row or non-2xx status)",
                    );
                }
            }
            "drop" => {
                self.expect_word("stream")?;
                let prefix = self.launch_str("drop stream", "a URL prefix")?;
                Step::DropStream { prefix, span }
            }
            // @ref LLP 1103 D5a — `hold source <name>`, `release source <name>`.
            "hold" if self.at_ident("source") => {
                self.next();
                let source = self.source_fault_name("hold source")?;
                Step::HoldSource { source, span }
            }
            "release" if self.at_ident("source") => {
                self.next();
                let source = self.source_fault_name("release source")?;
                Step::ReleaseSource { source, span }
            }
            "hold" => self.hold_or_release_fetch(true, span)?,
            "release" => self.hold_or_release_fetch(false, span)?,
            "answer" if self.at_ident("source") => {
                self.next();
                let source = self.ident()?.0;
                self.expect_word("with")?;
                Step::AnswerSource {
                    source,
                    value: self.json_value()?,
                    span,
                }
            }
            "answer" if self.at_ident("stream") => return self.answer_stream(span),
            "answer" => {
                self.expect_word("fetch")?;
                let prefix = self.launch_str("answer fetch", "a URL prefix")?;
                let method = if self.at_ident("method") {
                    self.next();
                    let (name, _) = self.ident()?;
                    Some(name)
                } else {
                    None
                };
                self.expect_word("with")?;
                let status = self.step_number("an HTTP status from 200 through 599")?;
                if status.fract() != 0.0 || !(200.0..=599.0).contains(&status)
                    || [301.0, 302.0, 303.0, 307.0, 308.0].contains(&status) {
                    return self.err("syntax-expected-step", "answer fetch takes a status from 200 through 599, excluding redirects (301, 302, 303, 307, 308)");
                }
                let mut headers: Vec<(String, String)> = Vec::new();
                while self.at_ident("header") {
                    self.next();
                    let name = self.str_lit("a header name")?.to_ascii_lowercase();
                    let value = self.str_lit("a header value")?;
                    headers.push((name, value));
                }
                let (body, content_type) = match self.peek_kind() {
                    _ if self.at_ident("after") => (String::new(), "text/plain; charset=utf-8"),
                    TokenKind::Newline | TokenKind::Eof => (String::new(), "text/plain; charset=utf-8"),
                    TokenKind::Str(_) => (self.str_lit("a text body")?, "text/plain; charset=utf-8"),
                    _ => (self.json_value()?, "application/json"),
                };
                if !headers.iter().any(|(k, _)| k == "content-type") {
                    headers.push(("content-type".into(), content_type.into()));
                }
                let delay = if self.at_ident("after") {
                    self.next();
                    let ms = self.step_number("a delay in milliseconds")?;
                    if ms.fract() != 0.0 || !(0.0..=u32::MAX as f64).contains(&ms) {
                        return self.err("syntax-expected-step", "answer fetch: after takes a nonnegative whole number of milliseconds up to 4294967295");
                    }
                    if self.at_ident("ms") { self.next(); }
                    format!(",\"afterMs\":{ms}")
                } else { String::new() };
                let response = format!(
                    "{{\"status\":{status},\"headers\":{},\"body\":{}{delay}}}",
                    super::steps_stream::encode_fixture_headers(&headers),
                    json_string(&body)
                );
                if body.len() > 65536 || prefix.len() + response.len() + 20 > 65536 {
                    return self.err("syntax-expected-step", "answer fetch: encoded fixture exceeds 64 KiB");
                }
                Step::AnswerFetch { prefix, method, response, span }
            }
            // @ref LLP 1116.006 D8 — `request POST "/items" {"title": "Bread"} as grace`.
            "request" => self.request_step(span)?,
            "reload" => Step::Reload { span },
            "close" => Step::Close { span },
            // @ref LLP 1116.006 D4 — the platform's Back from what is on top: it names no target.
            "back" => {
                if !matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Eof) {
                    return self.err(
                        "syntax-expected-step",
                        "`back` takes nothing: it is the platform's Back from what is on top (a dialog, a sheet, a pushed route); `tap` the app's own control to press it",
                    );
                }
                Step::Back { span }
            }
            "session" => {
                let token = self.next();
                let label = match token.kind {
                    TokenKind::Ident(s) | TokenKind::Str(s) if !s.is_empty() => s,
                    other => {
                        return Err(SyntaxError {
                            id: "syntax-expected-step",
                            message: format!("`session` takes a session's label: `main`, a window's name (a link's `target`) or `window-<n>`, found {}", describe(&other)),
                            span: token.span, related: Vec::new() })
                    }
                };
                Step::Session { label, span }
            }
            "perf" => return self.perf_block(span),
            "screenshot" => Step::Screenshot {
                path: self.str_lit("a file name")?,
                span,
            },
            "expect" => {
                // `state` is a keyword elsewhere; here it names the reply.
                let what = match self.peek_kind().clone() {
                    TokenKind::Ident(w) => {
                        self.next();
                        w
                    }
                    other => {
                        return self.err(
                            "syntax-expected-step",
                            format!(
                                "`expect` reads `tree`, `text`, `state`, `sent`, `fetch`, `disabled`, `enabled`, `focused`, `layout`, `refusal`, `sound`, `midi`, `wakelock`, `mediasession`, `drag`, `perf`, or `no failures`, found {}",
                                describe(&other)
                            ),
                        )
                    }
                };
                match what.as_str() {
                    "refusal" => Step::ExpectRefusal { target: self.str_lit("a mutation or resource name")?, span },
                    "tree" => {
                        let present = if self.at_ident("has") {
                            self.next();
                            true
                        } else if self.at_ident("missing") {
                            self.next();
                            false
                        } else {
                            // `lacks`, `contains`, `not has` (app farm waves 1 and 2): the rewrite, not only the forms.
                            let found = match self.peek_kind() {
                                TokenKind::Ident(w) => w.clone(),
                                _ => String::new(),
                            };
                            let hint = match found.as_str() {
                                "lacks" | "not" | "absent" | "excludes" | "hasnt" | "without" => {
                                    "; for a node that is not there, write `expect tree missing \"<testId>\"`"
                                }
                                "contains" | "includes" | "shows" => {
                                    "; it matches a testId only: for a node's text, write `expect text \"<testId>\" == \"the whole text\"`"
                                }
                                _ => "",
                            };
                            let not = if found.is_empty() {
                                String::new()
                            } else {
                                format!(", not `{found}`")
                            };
                            return self.err(
                                "syntax-expected-step",
                                format!("`expect tree` takes `has \"testId\"` or `missing \"testId\"`{not}{hint}"),
                            );
                        };
                        let target = self.str_lit("a testId")?;
                        Step::ExpectTree {
                            target,
                            present,
                            span,
                        }
                    }
                    // LLP 1116.010 D3: a control's `disabled`, asserted rather than tapped.
                    "disabled" | "enabled" => {
                        let target = self.str_lit("a testId")?;
                        Step::ExpectDisabled {
                            target,
                            disabled: what == "disabled",
                            span,
                        }
                    }
                    "open" | "closed" => {
                        let target = self.str_lit("a testId")?;
                        Step::ExpectOpen {
                            target,
                            open: what == "open",
                            span,
                        }
                    }
                    "focused" => Step::ExpectFocused {
                        target: self.str_lit("a testId")?,
                        span,
                    },
                    "layout" => self.expect_layout(span)?,
                    "sample" => self.expect_sample(span)?,
                    "screenshot" => {
                        let target = self.str_lit("a testId")?;
                        self.expect_word("matches")?;
                        Step::ExpectScreenshot { target, reference: self.str_lit("a reference PNG path")?, span }
                    }
                    "text" => {
                        let target = self.str_lit("a testId")?;
                        let other = match self.peek_kind() {
                            TokenKind::Ident(w) if ["contains", "includes", "has", "matches", "startsWith"].contains(&w.as_str()) => Some(w.clone()),
                            TokenKind::Punct(p) if *p != "==" => Some(p.to_string()),
                            _ => None,
                        };
                        if let Some(other) = other {
                            return self.err(
                                "syntax-expected-step",
                                format!("`expect text` compares the whole text with `==`, not `{other}`: the node's text, else its descendants' joined (a row's buttons' labels included). Give the part you mean its own node and testId, and write `expect text \"<that testId>\" == \"its whole text\"`"),
                            );
                        }
                        self.expect_punct("==")?;
                        let value = self.str_lit("the text")?;
                        Step::ExpectText {
                            target,
                            value,
                            span,
                        }
                    }
                    "name" => {
                        let target = self.str_lit("a testId")?;
                        self.expect_punct("==")?;
                        let value_span = self.peek().span;
                        let value = self.str_lit("the accessible name")?;
                        // Match the driver's ECMAScript trim for observed names.
                        if value.chars().all(|c| {
                            c == '\u{feff}' || (c.is_whitespace() && c != '\u{0085}')
                        }) {
                            return Err(SyntaxError {
                                id: "syntax-expected-step",
                                message: "`expect name` takes a non-empty name: a node with an empty accessible name always fails this step".into(),
                                span: value_span, related: Vec::new() });
                        }
                        Step::ExpectName { target, value, span }
                    }
                    "wakelock" => {
                        let held = if self.at_ident("held") {
                            true
                        } else if self.at_ident("released") {
                            false
                        } else {
                            return self.err(
                                "syntax-expected-step",
                                "`expect wakelock` takes `held` or `released`",
                            );
                        };
                        self.next();
                        Step::ExpectWakelock { held, span }
                    }
                    "sound" => self.expect_sound(span)?,
                    "midi" => self.expect_midi(span)?,
                    "mediasession" => self.expect_media_session(span)?,
                    "drag" => self.expect_drag(span)?,
                    "perf" => self.expect_perf(span)?,
                    "no" => {
                        self.expect_word("failures")?;
                        Step::ExpectNoFailures { span }
                    }
                    "state" => self.expect_state(span)?,
                    "sent" => self.expect_sent(span)?,
                    "fetch" => self.expect_fetch(span)?,
                    other => {
                        // r32 t1 tried `expect value` for a field.
                        let hint = if other == "value" || other == "checked" {
                            "; `expect text` reads a control's value too (a checkbox with a `checked` binding reads `true` or `false`)"
                        } else if other == "focus" {
                            "; for the node that holds the focus, write `expect focused \"<testId>\"`"
                        } else if other == "close" {
                            "; for a closed popover or dialog, write `expect closed \"<testId>\"`"
                        } else {
                            ""
                        };
                        return self.err(
                            "syntax-expected-step",
                            format!("`expect` reads `tree`, `text`, `name`, `state`, `sent`, `fetch`, `disabled`, `enabled`, `open`, `closed`, `focused`, `layout`, `refusal`, `sound`, `midi`, `wakelock`, `mediasession`, `drag`, `perf`, or `no failures`, not `{other}`{hint}"),
                        );
                    }
                }
            }
            other => {
                return Err(SyntaxError {
                    id: "syntax-expected-step",
                    message: format!(
                    "expected `tap`, `scroll`, `type`, `pick`, `authorize`, `presence`, `clock`, `fold`, `rotate`, `keyboard`, `await`, `resize`, `reload`, `close`, `back`, `session`, `screenshot`, `prefer`, `request`, `expect`, or a launch line (`size`, `epoch`, `time-zone`, `locale`, `seed`, `signed-in`, `secret`, `stored`, `fresh`, `before data`), found `{other}`"
                ),
                    span, related: Vec::new() })
            }
        };
        self.newline()?;
        Ok(step)
    }

    pub(super) fn tap_listed(&mut self, span: Span) -> R<Step> {
        self.next(); // `listed`
        let (state, _) = self.ident()?;
        let key = self.str_lit("the listed entry's key")?;
        if key.is_empty() {
            return self.err(
                "syntax-expected-step",
                "`tap listed` takes a non-empty key string",
            );
        }
        let kind = if self.at_ident("kind") {
            self.next();
            let tok = self.next();
            match tok.kind {
                TokenKind::Ident(s) | TokenKind::Str(s) if !s.is_empty() => Some(s),
                other => {
                    return Err(SyntaxError {
                        id: "syntax-expected-step",
                        message: format!(
                            "`tap listed` `kind` takes a non-empty kind name, found {}",
                            describe(&other)
                        ),
                        span: tok.span,
                        related: Vec::new(),
                    });
                }
            }
        } else {
            None
        };
        let choice = if matches!(
            self.peek_kind(),
            TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
        ) || (self.at_ident("at")
            && matches!(self.peek2(), TokenKind::Number(_) | TokenKind::Punct("-")))
        {
            None
        } else {
            let tok = self.next();
            match tok.kind {
                TokenKind::Ident(s) | TokenKind::Str(s) if !s.is_empty() => Some(s),
                other => {
                    return Err(SyntaxError {
                        id: "syntax-expected-step",
                        message: format!(
                            "`tap listed` takes an optional choice word or string, found {}",
                            describe(&other)
                        ),
                        span: tok.span,
                        related: Vec::new(),
                    });
                }
            }
        };
        Ok(Step::TapListed {
            state,
            key,
            kind,
            choice,
            key_field: None,
            span,
        })
    }

    fn source_fault_name(&mut self, verb: &str) -> R<String> {
        let token = self.next();
        let name = match token.kind {
            TokenKind::Ident(s) | TokenKind::Str(s) => s,
            other => {
                return Err(SyntaxError {
                    id: "syntax-expected-step",
                    message: format!("`{verb}` takes a source name, found {}", describe(&other)),
                    span: token.span,
                    related: Vec::new(),
                })
            }
        };
        if name.is_empty() || name.contains(['\t', '\r', '\n']) {
            return Err(SyntaxError {
                id: "syntax-expected-step",
                message: format!("`{verb}` takes a non-empty source name without tabs or newlines"),
                span: token.span,
                related: Vec::new(),
            });
        }
        Ok(name)
    }
}

/// A string as JSON writes it.
pub(super) fn json_string(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A drag's `during` op is a read or the clock, not a second finger (drums R8).
/// A filmed screenshot (`over … every`) loops on the clock.
pub(super) fn during_read(op: &str) -> bool {
    let mut words = op.split_whitespace();
    let Some(head) = words.next() else {
        return false;
    };
    matches!(
        head,
        "tree" | "layout" | "state" | "logs" | "screenshot" | "clock"
    ) && !(head == "screenshot" && words.nth(1) == Some("over"))
}
