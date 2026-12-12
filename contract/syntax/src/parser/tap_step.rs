use super::*;

impl Parser {
    pub(super) fn tap_step(&mut self, span: Span) -> R<Step> {
        let (step, form) = if self.at_ident("midi") {
            (self.tap_midi(span)?, "midi")
        } else if self.at_ident("listed") {
            (self.tap_listed(span)?, "listed")
        } else {
            let target = self.str_lit("a testId")?;
            if target.starts_with('@') {
                (self.ticket_step(&target, span, false)?, "held ticket")
            } else if self.at_ident("drag") {
                self.next();
                (self.drag_step(target, span)?, "drag")
            } else {
                return self.tap_view(target, span);
            }
        };
        self.refuse_tap_point(form)?;
        Ok(step)
    }

    fn tap_view(&mut self, target: String, span: Span) -> R<Step> {
        let word = match self.peek_kind() {
            TokenKind::Ident(word) => word.clone(),
            _ => String::new(),
        };
        let form = match self.peek_kind().clone() {
            TokenKind::Ident(w)
                if w == "hover"
                    || w == "dblclick"
                    || w == "contextmenu"
                    || w == "into"
                    || w == "pinch"
                    || w == "swipe"
                    || w == "wheel" =>
            {
                self.next();
                match w.as_str() {
                    "hover" => TapForm::Hover,
                    "dblclick" if self.at_ident("touch") => {
                        self.next();
                        TapForm::DoubleTap
                    }
                    "dblclick" => TapForm::Dblclick,
                    "contextmenu" => TapForm::Contextmenu,
                    "pinch" => {
                        let scale =
                            self.step_number("the pinch's scale, a number greater than 0")?;
                        if !scale.is_finite() || scale <= 0.0 {
                            return self.err(
                                "syntax-expected-step",
                                "`pinch` takes a scale greater than 0",
                            );
                        }
                        let at = if self.at_ident("at") {
                            self.next();
                            Some((
                                self.step_number("the pinch's x in the node's box")?,
                                self.step_number("the pinch's y in the node's box")?,
                            ))
                        } else {
                            None
                        };
                        TapForm::Pinch { scale, at }
                    }
                    // `tap "id" swipe <direction> [at x y]`: the platform's discrete swipe (LLP 1057.001 §8.3).
                    "swipe" => {
                        let direction = match self.peek_kind().clone() {
                            TokenKind::Ident(d)
                                if ["left", "right", "up", "down"].contains(&d.as_str()) =>
                            {
                                self.next();
                                d
                            }
                            _ => {
                                return self.err(
                                    "syntax-expected-step",
                                    "`swipe` takes a direction: left, right, up or down",
                                )
                            }
                        };
                        let at = if self.at_ident("at") {
                            self.next();
                            Some((
                                self.step_number("the swipe's x in the node's box")?,
                                self.step_number("the swipe's y in the node's box")?,
                            ))
                        } else {
                            None
                        };
                        TapForm::Swipe { direction, at }
                    }
                    // `tap "id" wheel <dx> <dy>`: the agent's wheel, so a Mac's scroll can be tested.
                    "wheel" => {
                        let dx = self.step_number("the wheel's dx, in points")?;
                        let dy = self.step_number("the wheel's dy, in points")?;
                        if !dx.is_finite() || !dy.is_finite() {
                            return self
                                .err("syntax-expected-step", "`wheel` takes two finite deltas");
                        }
                        TapForm::Wheel { dx, dy }
                    }
                    _ => TapForm::Into(self.str_lit("the row's key")?),
                }
            }
            TokenKind::Ident(w) if w == "mediasession" => self.tap_media_session()?,
            TokenKind::Ident(w) if w == "drop" => {
                self.next();
                let (files, items, text, url) = self.drag_offer("drop")?;
                let refused = self.at_ident("refused");
                if refused {
                    self.next();
                }
                TapForm::Drop {
                    files,
                    items,
                    text,
                    url,
                    refused,
                }
            }
            TokenKind::Ident(w) if w == "dragenter" => {
                self.next();
                let (files, items, text, url) = self.drag_offer("dragenter")?;
                TapForm::DragEnter {
                    files,
                    items,
                    text,
                    url,
                }
            }
            TokenKind::Ident(w) if w == "history" => {
                self.next();
                let delta = self.step_number("the history delta, a nonzero integer")?;
                if delta == 0.0
                    || delta.fract() != 0.0
                    || !(i32::MIN as f64..=i32::MAX as f64).contains(&delta)
                {
                    return self.err(
                        "syntax-expected-step",
                        "`history` takes a nonzero 32-bit integer",
                    );
                }
                TapForm::History(delta as i32)
            }
            _ => TapForm::Press,
        };
        let has_modifiers = form == TapForm::Press && self.at_ident("modifiers");
        let modifiers = if has_modifiers {
            self.next();
            self.str_lit("the modifiers held, as \"Shift+Meta\"")?
        } else {
            String::new()
        };
        let at = if self.at_ident("at")
            && !has_modifiers
            && matches!(
                form,
                TapForm::Press | TapForm::Contextmenu | TapForm::Dblclick
            ) {
            self.next();
            Some((
                self.step_number("the tap's x in the target box")?,
                self.step_number("the tap's y in the target box")?,
            ))
        } else {
            let name = if has_modifiers {
                "modifiers"
            } else if form == TapForm::DoubleTap {
                "dblclick touch"
            } else if form == TapForm::Press {
                ""
            } else {
                &word
            };
            self.refuse_tap_point(name)?;
            None
        };
        Ok(Step::Tap {
            target,
            form,
            modifiers,
            at,
            span,
        })
    }

    /// What a `drop` or `dragenter` carries: `file "path"` (repeated), `item "type" "value"` (repeated), `text "…"`
    /// and `url "…"` (once each), at least one of them (LLP 1094.002 D6)
    #[allow(clippy::type_complexity)]
    fn drag_offer(
        &mut self,
        verb: &str,
    ) -> R<(
        Vec<String>,
        Vec<(String, String)>,
        Option<String>,
        Option<String>,
    )> {
        let (mut files, mut items, mut text, mut url) = (Vec::new(), Vec::new(), None, None);
        loop {
            if self.at_ident("file") {
                self.next();
                let path = self.str_lit("the dragged file's path")?;
                // An empty path would name the test file's folder; `"."` does that on purpose
                if path.is_empty() {
                    return self.err(
                        "syntax-expected-step",
                        format!("`{verb} file` takes a path, not an empty string: write `\".\"` for the test file's folder"),
                    );
                }
                files.push(path);
            } else if self.at_ident("item") {
                self.next();
                let ty = self.str_lit("the custom item's type, as \"x-exact/landmark\"")?;
                items.push((ty, self.str_lit("the custom item's value")?));
            } else if self.at_ident("text") && text.is_none() {
                self.next();
                text = Some(self.str_lit("the dragged text")?);
            } else if self.at_ident("url") && url.is_none() {
                self.next();
                url = Some(self.str_lit("the dragged link")?);
            } else {
                break;
            }
        }
        if files.is_empty() && items.is_empty() && text.is_none() && url.is_none() {
            return self.err("syntax-expected-step", format!("`{verb}` takes what the drag carries: `file \"path\"` (from the test file's folder), `item \"x-exact/<name>\" \"value\"`, `text \"…\"` or `url \"…\"`, as `tap \"zone\" {verb} text \"Mount Fuji\"`"));
        }
        Ok((files, items, text, url))
    }

    fn refuse_tap_point(&self, form: &str) -> R<()> {
        // Leftover words may be an agent-only variant, such as `wheel … hold`.
        let tail = &self.tokens[self.pos..];
        for (i, token) in tail.iter().enumerate() {
            match &token.kind {
                TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof => break,
                TokenKind::Ident(word) if word == "at" => {
                    let name = std::iter::once(form)
                        .filter(|name| !name.is_empty())
                        .chain(tail[..i].iter().filter_map(|token| match &token.kind {
                            TokenKind::Ident(word) => Some(word.as_str()),
                            _ => None,
                        }))
                        .collect::<Vec<_>>()
                        .join(" ");
                    if name.is_empty() {
                        break;
                    }
                    return Err(SyntaxError {
                        id: "syntax-tap-point-unsupported",
                        message: format!(
                            "the `{name}` tap form does not support a point in a test"
                        ),
                        span: token.span,
                        related: Vec::new(),
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }
}
