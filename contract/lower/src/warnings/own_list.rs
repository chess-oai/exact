//! `lower-row-own-list` (LLP 1017.003 D3): a row whose binding walks the
//! list its own `for` iterates (`tokens.slice(0, i)` in `for t, i in
//! tokens`), directly or through a `fn` that walks its parameter. Each row's
//! work grows with the list, so an update walks rows × items, and the list
//! step bound is per evaluation: such a binding passes every list the app
//! was tried with and is unset on a longer one. `lower-row-lookup` names a
//! row that searches another list. As there, only a list of the file's records
//! is named: a list of strings is most often a short set of choices.

use super::{path, WALKS};
use crate::LowerError;
use contract_checking::{Checking, View};
use contract_syntax::{Binds, Expr, FnDecl};
use contract_types::{infer, Shapes, Ty};
use std::collections::{BTreeMap, BTreeSet};

/// How deep a `fn` calling a `fn` is followed to a walk of its parameter.
const DEPTH: usize = 4;

struct Own<'a> {
    fns: FnWalks<'a>,
    shapes: &'a Shapes,
    /// The file's own shapes: a router's tabs are records too, but each of
    /// their rows is a screen.
    declared: BTreeSet<&'a str>,
    seen: BTreeSet<(u32, u32, u32, u32)>,
    out: Vec<LowerError>,
}

/// Which parameters the file's `fn`s walk, each found once a pass. Asked
/// afresh, every call site would walk a chain of helpers once per path
/// through it, and a path picks one of a `fn`'s parameters at each call.
struct FnWalks<'a> {
    fns: &'a [FnDecl],
    /// By `(f, p, depth)`, whether `fns[f]` walks its parameter `p` within
    /// `depth` further calls: a walk a short chain reaches can be past
    /// `DEPTH` through a longer one. At most `fns × parameters × DEPTH`.
    answers: BTreeMap<(usize, usize, usize), bool>,
    /// How many `fn` bodies were walked for an answer: one per answer.
    bodies_walked: usize,
}

impl FnWalks<'_> {
    /// The receiver as written when `e` walks one: a roster walk's first
    /// argument, or an argument a `fn` walks, as its parameter.
    fn walked<'e>(&mut self, e: &'e Expr, depth: usize) -> Vec<(&'e Expr, String)> {
        let Expr::Call(name, args, _) = e else {
            return Vec::new();
        };
        if WALKS.contains(&name.as_str()) {
            let how = if contract_syntax::idioms::is_method(name) {
                format!("`.{name}`")
            } else {
                format!("`{name}(…)`")
            };
            return args.first().map(|a| (a, how)).into_iter().collect();
        }
        let fns = self.fns;
        let Some(f) = fns
            .iter()
            .position(|f| &f.name == name)
            .filter(|_| depth > 0)
        else {
            return Vec::new();
        };
        args.iter()
            .take(fns[f].params.len())
            .enumerate()
            .filter(|&(p, _)| self.param(f, p, depth - 1))
            .map(|(_, a)| (a, format!("`{name}(…)`")))
            .collect()
    }

    /// Whether `fns[f]`'s body walks its parameter `p`, following calls
    /// `depth` deep.
    fn param(&mut self, f: usize, p: usize, depth: usize) -> bool {
        debug_assert!(depth < DEPTH);
        if let Some(&walked) = self.answers.get(&(f, p, depth)) {
            return walked;
        }
        let fns = self.fns;
        let walked = self.walks(&fns[f].body, &fns[f].params[p].name, depth);
        self.bodies_walked += 1;
        self.answers.insert((f, p, depth), walked);
        // Finding an answer asks only for answers one call shallower, so
        // this key is new: each answer is found by walking a body once.
        debug_assert_eq!(self.answers.len(), self.bodies_walked);
        walked
    }

    /// Whether `e` walks the parameter `name` (never rebound in a `fn` body
    /// but by an arrow, `let` or `match`, which are followed as `rows::reads`
    /// follows them).
    fn walks(&mut self, e: &Expr, name: &str, depth: usize) -> bool {
        if self
            .walked(e, depth)
            .iter()
            .any(|(a, _)| matches!(a, Expr::Ident(n, _) if n == name))
        {
            return true;
        }
        e.scoped_operands()
            .any(|(x, binds)| !binds.contains(name) && self.walks(x, name, depth))
    }
}

impl Own<'_> {
    /// The walks `e` makes of a list in `rows` (each enclosing `for`'s list
    /// as written, and the name it starts from).
    fn expr(&mut self, e: &Expr, rows: &[(String, String)]) {
        if rows.is_empty() {
            return;
        }
        for (receiver, how) in self.fns.walked(e, DEPTH) {
            let Some((list, _)) = path(receiver) else {
                continue;
            };
            if rows.iter().any(|(l, _)| *l == list) {
                let span = e.span();
                if self
                    .seen
                    .insert((span.source_id, span.line, span.col, span.end_col))
                {
                    self.out.push(LowerError {
                        id: "lower-row-own-list",
                        message: format!(
                            "each row of `{list}` walks `{list}` ({how}), so a row's work grows with the list: an update walks every row times every item, and past 65,536 list steps the row's binding is unset; count what a row needs once, in the data module, giving each row the field it reads (an offset, a position)"
                        ),
                        span,
                    });
                }
            }
        }
        for (x, binds) in e.scoped_operands() {
            if binds.is_empty() {
                self.expr(x, rows);
            } else {
                self.expr(x, &without(rows, binds));
            }
        }
    }

    fn nodes(&mut self, view: &View<'_>) {
        let shapes = self.shapes;
        let declared = self.declared.clone();
        for (node, _, rows) in view.scoped_with(Vec::<(String, String)>::new(), |node, scope, rows, binds| {
            let mut inner = without(rows, binds);
            if let Some((_, _, _, list, _)) = node.repetition() {
                let records = matches!(infer(list, scope, shapes), Ok(Ty::List(t)) if matches!(*t, Ty::Record(ref n) if declared.contains(n.as_str())));
                if let Some((list, root)) = path(list).filter(|(_, root)| records && !binds.contains(root)) {
                    inner.push((list, root.to_owned()));
                }
            }
            inner
        }) {
            if let Some((_, _, _, list, _)) = node.repetition() {
                self.expr(list, &rows);
            } else {
                for expr in node.expressions() { self.expr(expr, &rows); }
            }
        }
    }
}

/// `rows` less the lists a name in `binds` now shadows.
fn without(rows: &[(String, String)], binds: Binds<'_>) -> Vec<(String, String)> {
    rows.iter()
        .filter(|(_, root)| !binds.contains(root))
        .cloned()
        .collect()
}

/// `lower-row-own-list`'s sites in the expanded root's view.
pub(super) fn own_list(checking: &Checking<'_>) -> Vec<LowerError> {
    pass(checking).out
}

/// The pass `own_list` runs, returned whole for a test to count its walks.
fn pass<'a>(checking: &'a Checking<'_>) -> Own<'a> {
    let mut own = Own {
        fns: FnWalks {
            fns: checking.functions(),
            answers: BTreeMap::new(),
            bodies_walked: 0,
        },
        shapes: checking.shapes(),
        declared: checking.declared_shapes().collect(),
        seen: BTreeSet::new(),
        out: Vec::new(),
    };
    own.nodes(&checking.expanded());
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two sites call a chain of four two-parameter `fn`s. With no answer
    /// kept, a site walks 2 + 4 + 8 + 16 bodies; with answers kept for one
    /// site, each site walks 8.
    #[test]
    fn each_fn_parameter_is_walked_once_a_pass_at_each_depth() {
        let mut src = String::from("fn via1(a: number, b: number): number = a + b\n");
        for i in 2..=4 {
            src += &format!(
                "fn via{i}(a: number, b: number): number = via{}(a, b)\n",
                i - 1
            );
        }
        // The direct call outside a row should never ask about via1 at depth 3.
        src += "shape Row\n  id: string\ncomponent App\n  state items = [Row(id=\"a\")]\n  view\n    column\n      text `${via1(1, 2)}`\n      for r in items key=r.id\n        column\n";
        src += &"          text `${via4(1, 2)}`\n".repeat(2);
        let file = contract_syntax::parse(&src).unwrap();
        let checked = contract_types::check(&file, |_| false).unwrap();
        let checking = Checking::new(&checked);
        let walks = pass(&checking).fns;
        // `via{n}` (index n - 1) is asked at depth n - 1, for both parameters.
        let asked: Vec<_> = (0..4).flat_map(|f| [(f, 0, f), (f, 1, f)]).collect();
        assert_eq!(walks.answers.keys().copied().collect::<Vec<_>>(), asked);
        assert_eq!(walks.bodies_walked, asked.len());
    }
}
