//! `theme`: the app's own colours, one `name="colour"` line an entry
//! (LLP 1095 D4). The values are checked where they lower.

use super::*;

impl Parser {
    /// The file's one `theme` block.
    pub(super) fn theme(&mut self, file: &mut File) -> R<()> {
        let span = self.expect_word("theme")?;
        self.newline()?;
        let entries = self.required_block(span, "theme", |p| {
            let (name, at) = match (p.peek_kind().clone(), p.peek2().clone()) {
                (TokenKind::Ident(n), TokenKind::Punct("=")) => (n, p.next().span),
                // `accent-22` lexes as `accent`, `-`, `22`.
                (TokenKind::Ident(n), TokenKind::Punct("-"))
                    if p.peek().span.end_col == p.tokens[p.pos + 1].span.col =>
                {
                    let at = |i: usize| &p.tokens[(p.pos + i).min(p.tokens.len() - 1)];
                    // The digits as written, when they end the name: a whole
                    // number whose text is as wide as the token.
                    let digits = match (&at(2).kind, &at(3).kind) {
                        (TokenKind::Number(d), TokenKind::Punct("="))
                            if d.fract() == 0.0 && *d < 1e15
                                && at(1).span.end_col == at(2).span.col
                                && format!("{d}").len() == (at(2).span.end_col - at(2).span.col) as usize =>
                        {
                            Some(format!("{d}"))
                        }
                        _ => None,
                    };
                    let message = match digits {
                        Some(d) => format!("a hyphen in a theme entry's name is followed by a letter, so `{n}-{d}` reads as `{n}` minus `{d}`: write `{n}{d}` or `{n}_{d}`"),
                        None => format!("a hyphen in a theme entry's name is followed by a letter, so this name ends at `{n}`"),
                    };
                    return p.err("syntax-theme-entry", message);
                }
                (other, _) => {
                    return p.err(
                        "syntax-theme-entry",
                        format!(
                            "a theme line is `name=\"colour\"`: `brand=\"#c8102e\"`, `card=\"secondary-grouped-background\"`; found {}",
                            describe(&other)
                        ),
                    )
                }
            };
            p.next();
            let value = p.expr()?;
            if !matches!(value, Expr::Str(..)) {
                return Err(SyntaxError {
                    id: "syntax-theme-entry",
                    message: format!("`{name}` in `theme` is a string literal, a colour as a row writes one: `{name}=\"light-dark(#d0e2f7, #27394f)\"`"),
                    span: value.span(), related: Vec::new() });
            }
            p.newline()?;
            Ok(Attr {
                name,
                value,
                span: at,
                written: true,
            })
        })?;
        for (i, entry) in entries.iter().enumerate() {
            if let Some(first) = entries[..i].iter().find(|e| e.name == entry.name) {
                return duplicate("theme entry", &entry.name, entry.span, first.span);
            }
        }
        if let Some(first) = &file.theme {
            return duplicate("theme", "theme", span, first.span);
        }
        file.theme = Some(ThemeDecl { entries, span });
        Ok(())
    }
}
