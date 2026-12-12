//! `match` on a value: literal `case` arms, then perhaps `else`
//! (@ref LLP 1035.005.005). Each form is rewritten here into one Contract
//! already runs: the expression into a `let` around a `?:` chain, the view and
//! action forms into the option `match` over `some(subject)` around an
//! `if`/`else if` chain. The bound name carries the site to the checker,
//! which applies the rules that need the subject's type.

use super::*;
use std::collections::HashMap;
use std::sync::Arc;

/// Hashable key matching [`Expr`] case-literal equality (`-0.0 == 0.0`).
#[derive(Hash, PartialEq, Eq)]
enum CaseKey {
    Str(String),
    Num(u64),
    Bool(bool),
}

impl CaseKey {
    fn from_expr(e: &Expr) -> Self {
        match e {
            Expr::Str(s, _) => Self::Str(s.clone()),
            Expr::Number(n, _) => Self::Num(if *n == 0.0 {
                0.0f64.to_bits()
            } else {
                n.to_bits()
            }),
            Expr::Bool(b, _) => Self::Bool(*b),
            _ => unreachable!("value_case only produces string, number or bool literals"),
        }
    }
}

/// One `case` literal and where it was written.
#[derive(Clone)]
pub(super) struct Case {
    literal: Expr,
    span: Span,
}

impl Case {
    fn kind(&self) -> &'static str {
        match self.literal {
            Expr::Str(..) => "string",
            Expr::Number(..) => "number",
            _ => "bool",
        }
    }

    fn test(&self, subject: &Expr) -> Expr {
        Expr::Binary(
            BinOp::Eq,
            Arc::new(subject.clone()),
            Arc::new(self.literal.clone()),
            self.span,
        )
    }
}

/// Parsed arms of a block value `match`: literal `case` arms and an optional `else`.
type ValueMatchArms<T> = (Vec<(Case, Vec<T>)>, Option<Vec<T>>);

impl Parser {
    /// Whether the token `ahead` places on is a value `case`: `case` then a
    /// string, a number, a negative number or a bool.
    fn value_case_at(&self, ahead: usize) -> bool {
        let at = |n: usize| &self.tokens[(self.pos + n).min(self.tokens.len() - 1)].kind;
        if !matches!(at(ahead), TokenKind::Ident(w) if w == "case") {
            return false;
        }
        match at(ahead + 1) {
            TokenKind::Str(_) | TokenKind::Number(_) => true,
            TokenKind::Ident(w) => w == "true" || w == "false",
            TokenKind::Punct("-") => matches!(at(ahead + 2), TokenKind::Number(_)),
            _ => false,
        }
    }

    /// After `match subject {`: the first arm is a value `case`.
    pub(super) fn at_value_case(&self) -> bool {
        self.value_case_at(0)
    }

    /// After `match subject` and its newline: the block's first arm is a
    /// value `case`.
    pub(super) fn at_value_case_block(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Indent) && self.value_case_at(1)
    }

    /// `case` and its literal, refusing a literal of another kind than the
    /// first arm's and one already written.
    fn value_case(
        &mut self,
        first_kind: &mut Option<&'static str>,
        seen: &mut HashMap<CaseKey, Span>,
    ) -> R<Case> {
        let span = self.expect_word("case")?;
        let negative = self.eat_punct("-");
        let token = self.next();
        let literal = match token.kind {
            TokenKind::Str(s) if !negative => Expr::Str(s, token.span),
            TokenKind::Number(n) => Expr::Number(if negative { -n } else { n }, token.span),
            TokenKind::Ident(w) if !negative && (w == "true" || w == "false") => {
                Expr::Bool(w == "true", token.span)
            }
            TokenKind::Ident(w) if !negative && matches!(w.as_str(), "some" | "none") => {
                return Err(SyntaxError {
                    id: "contract-match-arms",
                    message: "a `match` takes an option (`case some(x)`, `case none`) or a value \
                              (`case \"a\"`), not both"
                        .into(),
                    span: token.span,
                    related: Vec::new(),
                });
            }
            TokenKind::Ident(w) if !negative && w == "_" => {
                return Err(SyntaxError {
                    id: "syntax-refused-idiom",
                    message: "a value `match`'s last arm is `else`: `else => …`".into(),
                    span: token.span,
                    related: Vec::new(),
                });
            }
            other => {
                return Err(SyntaxError {
                    id: "syntax-expected",
                    message: format!(
                        "a value `match` case is a string, number or bool literal, found {}",
                        describe(&other)
                    ),
                    span: token.span,
                    related: Vec::new(),
                });
            }
        };
        let case = Case { literal, span };
        let kind = case.kind();
        if let Some(first) = *first_kind {
            if first != kind {
                return Err(SyntaxError {
                    id: "contract-match-arms",
                    message: format!(
                        "this `match`'s cases are {first}s, so this one cannot be a {kind}"
                    ),
                    span: case.literal.span(),
                    related: Vec::new(),
                });
            }
        } else {
            *first_kind = Some(kind);
        }
        let key = CaseKey::from_expr(&case.literal);
        if let Some(&earlier) = seen.get(&key) {
            return Err(SyntaxError {
                id: "contract-match-duplicate",
                message: format!("this case is written twice; first at {earlier}"),
                span: case.span,
                related: Vec::new(),
            });
        }
        seen.insert(key, case.span);
        Ok(case)
    }

    /// `match subject { case "a" => x, …, else => y }`, after the `{`.
    /// Without `else` the last arm is also the chain's final value: the
    /// checker refuses that unless the arms cover an `enum` or a `bool`.
    pub(super) fn value_match(&mut self, subject: Expr, below: usize, span: Span) -> R<Expr> {
        let mut below = below;
        let mut arms: Vec<(Case, Expr)> = Vec::new();
        let mut first_kind = None;
        let mut seen = HashMap::new();
        let mut otherwise = None;
        loop {
            if self.at_ident("else") {
                self.next();
                self.expect_punct("=>")?;
                otherwise = Some(self.expr()?);
                below = below.max(self.last);
                self.eat_punct(",");
                break;
            }
            if self.at_punct("}") && !arms.is_empty() {
                break;
            }
            let case = self.value_case(&mut first_kind, &mut seen)?;
            self.expect_punct("=>")?;
            let e = self.expr()?;
            below = below.max(self.last);
            arms.push((case, e));
            if !self.eat_punct(",") {
                break;
            }
        }
        if !self.at_punct("}") {
            return self.err(
                "syntax-expected",
                format!(
                    "expected `}}` closing the `match`, found {}: `else` is its last arm",
                    describe(self.peek_kind())
                ),
            );
        }
        self.next();
        let name = value_match_name(span, otherwise.is_none());
        let read = Expr::Ident(name.clone(), span);
        let last = otherwise.unwrap_or_else(|| arms.last().expect("an arm").1.clone());
        let body = arms.into_iter().rev().fold(last, |no, (case, yes)| {
            Expr::Ternary(
                Box::new(case.test(&read)),
                Box::new(yes),
                Box::new(no),
                case.span,
            )
        });
        self.built(below + 1, span)?;
        Ok(Expr::Let {
            name,
            value: Box::new(subject),
            body: Box::new(body),
            span,
        })
    }

    /// The block form's arms, after `match subject` and its newline: each
    /// `case` line with its block, then perhaps `else` with its block.
    /// When `allow_empty_case` is true (statement `match`), a `case` arm may
    /// have no statements; `else` always requires a non-empty body.
    #[inline(never)]
    pub(super) fn value_match_block<T>(
        &mut self,
        allow_empty_case: bool,
        mut parse: impl FnMut(&mut Self) -> R<T>,
    ) -> R<ValueMatchArms<T>> {
        debug_assert!(matches!(self.peek_kind(), TokenKind::Indent));
        self.next(); // the block's Indent
        let mut arms: Vec<(Case, Vec<T>)> = Vec::new();
        let mut first_kind = None;
        let mut seen = HashMap::new();
        let mut otherwise = None;
        loop {
            match self.peek_kind() {
                TokenKind::Dedent => {
                    self.next();
                    break;
                }
                TokenKind::Eof => break,
                TokenKind::Newline => {
                    self.next();
                    continue;
                }
                _ => {}
            }
            if otherwise.is_some() {
                return self.err("contract-match-arms", "`else` is a `match`'s last arm");
            }
            if self.at_ident("else") {
                let at = self.next().span;
                self.newline()?;
                otherwise = Some(self.required_block(at, "else", &mut parse)?);
                continue;
            }
            let case = self.value_case(&mut first_kind, &mut seen)?;
            self.newline()?;
            let body = if allow_empty_case {
                self.block(&mut parse)?
            } else {
                self.required_block(case.span, "case", &mut parse)?
            };
            arms.push((case, body));
        }
        debug_assert!(!arms.is_empty());
        Ok((arms, otherwise))
    }

    /// An action's `match subject` over value cases (see `block_match`).
    pub(super) fn stmt_value_match(&mut self, subject: Expr, span: Span) -> R<Stmt> {
        let arms = self.value_match_block(true, |p| p.stmt())?;
        let (name, some) = block_match(span, arms, |cond, then, otherwise, span| Stmt::If {
            cond,
            then,
            otherwise,
            span,
        });
        Ok(Stmt::Match {
            subject: Expr::Some(Box::new(subject), span),
            some: (name, some),
            none: Vec::new(),
            span,
        })
    }
}

/// A block `match` over value cases becomes the option `match` over
/// `some(subject)`, binding the subject once, whose `some` block is an
/// `if`/`else if` chain that `branch` builds. Its bound name and block.
pub(super) fn block_match<T>(
    span: Span,
    (arms, otherwise): ValueMatchArms<T>,
    branch: impl Fn(Expr, Vec<T>, Vec<T>, Span) -> T,
) -> (String, Vec<T>) {
    let name = value_match_name(span, otherwise.is_none());
    let read = Expr::Ident(name.clone(), span);
    let chain = arms
        .into_iter()
        .rev()
        .fold(otherwise.unwrap_or_default(), |rest, (case, then)| {
            vec![branch(case.test(&read), then, rest, case.span)]
        });
    (name, chain)
}

/// The name a value `match` binds its subject to: its place, and `!` when it
/// has no `else`. `@` keeps it out of every author's reach.
fn value_match_name(span: Span, exhaustive: bool) -> String {
    let bang = if exhaustive { "!" } else { "" };
    format!("match@{}:{}{bang}", span.line, span.col)
}

/// Whether `name` is a value `match`'s subject, and if so whether the
/// `match` has no `else` (so its arms must cover the subject's type).
pub fn value_match_site(name: &str) -> Option<bool> {
    name.strip_prefix("match@").map(|rest| rest.ends_with('!'))
}

/// A value `match`'s case literals, read back from its rewrite: the tests on
/// `name` down a chain whose next link `next` gives, with each link's test.
pub fn value_match_cases<'a, T>(
    name: &str,
    first: &'a T,
    link: impl Fn(&'a T) -> Option<(&'a Expr, Option<&'a T>)>,
) -> Vec<&'a Expr> {
    let mut out = Vec::new();
    let mut at = Some(first);
    while let Some((cond, next)) = at.and_then(&link) {
        match cond {
            Expr::Binary(BinOp::Eq, subject, literal, _) if matches!(&**subject, Expr::Ident(n, _) if n == name) =>
            {
                out.push(&**literal);
            }
            _ => break,
        }
        at = next;
    }
    out
}
