//! Action bodies: assignments, commands, `send`, `refresh`, `if`/`else` and
//! `match` (LLP 1017 P2), and `let` (LLP 1035.005.000 D2). A branch is a
//! forward jump over the arm not taken, as the ternary and the inline
//! `match` are in `expr.rs`; a `match` binds a local for its `some` block,
//! and a `let` binds one for the rest of its block, dropped where the
//! block ends. A call is its callee's statements in a block of their own
//! (LLP 1089 D8). Still no loops or recursion; a body always terminates
//! (LLP 1005 §2).

use crate::{expr, LowerError, Lowerer};
use contract_syntax::{inline::Owner, Expr, Node, Span, Stmt};
use contract_types::{ComponentTypes, Ref, Scope, Ty};
use exact_plan::asm::Asm;
use exact_plan::Opcode;
use std::collections::BTreeSet;

impl Lowerer<'_> {
    /// Lower action bodies matching `child` (`false`: root actions before
    /// `nodes` and `before_view`; `true`: lifted child actions after view
    /// regions so they share their component's cached derive rows).
    pub(crate) fn lower_actions(
        &mut self,
        ex: &contract_syntax::Expanded,
        root_types: &ComponentTypes,
        scope: &Scope,
        child: bool,
    ) -> Result<(), LowerError> {
        for (i, a) in ex.root.actions.iter().enumerate() {
            if (ex.action_owners[i] != Owner::Root) != child {
                continue;
            }
            let mut inner = scope.clone();
            inner.push(
                a.params
                    .iter()
                    .enumerate()
                    .map(|(pi, p)| {
                        (
                            p.name.clone(),
                            Ref::Param(pi as u32),
                            root_types.actions[i][pi].clone(),
                        )
                    })
                    .collect(),
            );
            self.sharing.instance = ex.action_instances[i];
            self.sharing.arm = match ex.action_owners[i] {
                Owner::Arm { tag, arm } => self.arm_scopes.get(&(tag, arm)).map(|(id, _)| *id),
                Owner::Root | Owner::Instance => None,
            };
            self.sharing.in_action = true;
            let mut asm = Asm::new();
            let mut locals = 0u16;
            let result = self.block(&mut asm, &a.body, &inner, &mut locals);
            self.sharing.in_action = false;
            self.sharing.arm = None;
            self.sharing.instance = 0;
            result?;
            let code = self.b.code(asm);
            self.b.set_action_body(self.actions[i], code);
        }
        Ok(())
    }

    /// The slot a state's or a mutation's name writes.
    pub(crate) fn slot_named(&self, name: &str) -> exact_plan::SlotsId {
        match self
            .slot_names
            .get(name)
            .expect("the type pass resolved it")
        {
            Ok(si) => self.slots[*si],
            Err(mi) => self.mutation_slots[*mi],
        }
    }

    /// Lower a block of statements in `scope`. Each `let` is evaluated once
    /// where it stands and read from the locals stack by the statements
    /// after it; the block drops its locals before control leaves it.
    pub(crate) fn block(
        &mut self,
        asm: &mut Asm,
        stmts: &[Stmt],
        scope: &Scope,
        locals: &mut u16,
    ) -> Result<(), LowerError> {
        let mut scope = scope.clone();
        let mut bound = 0;
        for stmt in stmts {
            if let Stmt::Let { name, expr, .. } = stmt {
                let ty = expr::compile(self, asm, expr, &scope, locals)?;
                asm.bind_local();
                scope.push(vec![(name.clone(), Ref::Local(*locals as u32), ty)]);
                *locals += 1;
                bound += 1;
                continue;
            }
            self.stmt(asm, stmt, &scope, locals)?;
        }
        for _ in 0..bound {
            *locals -= 1;
            asm.drop_local();
        }
        Ok(())
    }

    fn stmt(
        &mut self,
        asm: &mut Asm,
        stmt: &Stmt,
        scope: &Scope,
        locals: &mut u16,
    ) -> Result<(), LowerError> {
        let root = self.root;
        match stmt {
            Stmt::Let { .. } => unreachable!("bound by the block"),
            Stmt::Assign { target, expr, .. } => {
                expr::compile(self, asm, expr, scope, locals)?;
                asm.store_slot(self.slot_named(target));
            }
            Stmt::Forget { target, span } => {
                // The terminal host boots with no store and takes no writes.
                if self.profile == crate::Profile::Terminal {
                    return crate::err(
                        "lower-forget-host",
                        format!("`forget {target}`: the terminal keeps no persisted state"),
                        *span,
                    );
                }
                asm.str(self.b.str(target));
                asm.command(self.b.str("@forget"), 1);
            }
            Stmt::Send {
                target,
                source,
                args,
                ..
            } => {
                let activity = matches!(
                    source.as_str(),
                    "startActivity" | "updateActivity" | "endActivity"
                );
                let mut types = Vec::new();
                for (i, arg) in args.iter().enumerate() {
                    let ty = expr::compile(self, asm, arg, scope, locals)?;
                    if activity {
                        let ty = contract_types::activity_option_type(source, i).unwrap_or(ty);
                        types.push(self.ty_id(&ty)?.0.to_string());
                    }
                }
                if activity {
                    let descriptor = self.b.str(&types.join(","));
                    asm.str(descriptor);
                }
                let m = self.mutations[self.mutation_names[target.as_str()]];
                let source = self.b.str(source);
                asm.send(m, source, args.len() as u16 + u16::from(activity));
            }
            Stmt::Refresh { target, .. } => {
                let r = self.resources[root
                    .resources
                    .iter()
                    .position(|r| &r.name == target)
                    .unwrap()];
                asm.refresh(r);
            }
            // A call (LLP 1089 D8): its callee's statements, its parameters'
            // `let`s first, as a block of their own, whose locals drop before
            // the next statement. No call opcode: the plan never sees one.
            Stmt::Call { body, .. } => self.block(asm, body, scope, locals)?,
            // Hosts receive records positionally (`expr::observe_args`).
            Stmt::Command { name, args, .. }
                if matches!(
                    name.as_str(),
                    "observe" | "observeAttributes" | "observeFeedback"
                ) =>
            {
                let flat = expr::observe_args(name, args).expect("an observe command");
                for arg in &flat {
                    expr::compile_or_none(self, asm, Some(arg), scope, locals)?;
                }
                let name = self.b.str(name);
                asm.command(name, flat.len() as u16);
            }
            Stmt::Command { name, args, span } => {
                if name == "requestPictureInPicture" && args.len() > 1 {
                    self.picture_ids
                        .get_or_init(|| PictureIds::in_view(&self.root.view))
                        .video_window_options(args)?;
                }
                if name == "share" {
                    self.picture_ids
                        .get_or_init(|| PictureIds::in_view(&self.root.view))
                        .share_pictures(args)?;
                }
                // @ref LLP 1010 §6.5 — the document form, refused where no host runs it.
                let refused = match self.profile {
                    crate::Profile::Terminal => Some(
                        "the terminal has no page scroller for `scrollBy(x, y)`; \
                         `scrollBy(\"id\", x, y)` scrolls a named one",
                    ),
                    crate::Profile::Watch => Some("watchOS does not run `scrollBy(x, y)`"),
                    crate::Profile::Web => None,
                };
                if let Some(message) = refused.filter(|_| name == "scrollBy" && args.len() == 2) {
                    return crate::err("lower-scroll-by-host", message, *span);
                }
                crate::frames::check_command(&self.root.view, name, args)?;
                if name == "scrollIntoView" {
                    crate::collection::check_into_view_list(&self.root.view, args)?;
                }
                let iframe = name == "postMessage"
                    && !matches!(args.get(1), Some(Expr::Str(target, _)) if self.canvas_targets.contains(target));
                let cmd_args = expr::command_args(name, args);
                let mut arg_types = Vec::with_capacity(cmd_args.len());
                for arg in &cmd_args {
                    arg_types.push(expr::compile_or_none(self, asm, *arg, scope, locals)?);
                }
                // Said beside the rest, not in their place: a design's own
                // refusal (an axis declared twice) comes first.
                if name == "setMode" {
                    if let Err(e) = crate::theme::set_mode_args(args, &arg_types, *span) {
                        self.push(e);
                    }
                }
                // An absent iframe must drop, never enter the canvas's pending queue.
                if iframe {
                    expr::compile_or_none(
                        self,
                        asm,
                        Some(&Expr::Str("iframe".into(), *span)),
                        scope,
                        locals,
                    )?;
                }
                let name = self.b.str(name);
                asm.command(name, cmd_args.len() as u16 + u16::from(iframe));
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                // Unwind `else if` and value-`match` chains iteratively so
                // long chains stay off the call stack.
                let (mut cond, mut then, mut otherwise) =
                    (cond, then.as_slice(), otherwise.as_slice());
                let end = asm.label();
                loop {
                    expr::compile(self, asm, cond, scope, locals)?;
                    let els = asm.label();
                    asm.jump_if_false(els);
                    self.block(asm, then, scope, locals)?;
                    asm.jump(end);
                    asm.place(els);
                    if let [Stmt::If {
                        cond: next_cond,
                        then: next_then,
                        otherwise: next_otherwise,
                        ..
                    }] = otherwise
                    {
                        cond = next_cond;
                        then = next_then.as_slice();
                        otherwise = next_otherwise.as_slice();
                    } else {
                        self.block(asm, otherwise, scope, locals)?;
                        break;
                    }
                }
                asm.place(end);
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                let bound_ty = match expr::compile(self, asm, subject, scope, locals)? {
                    Ty::Option(t) => *t,
                    _ => Ty::Unknown,
                };
                let is_none = asm.label();
                let end = asm.label();
                asm.jump_if_none(is_none);
                asm.simple(Opcode::Unwrap);
                asm.bind_local();
                let index = *locals;
                *locals += 1;
                let mut inner = scope.clone();
                inner.push(vec![(some.0.clone(), Ref::Local(index as u32), bound_ty)]);
                self.block(asm, &some.1, &inner, locals)?;
                *locals -= 1;
                asm.drop_local();
                asm.jump(end);
                asm.place(is_none);
                asm.simple(Opcode::Pop);
                self.block(asm, none, scope, locals)?;
                asm.place(end);
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct PictureIds<'a> {
    elements: BTreeSet<&'a str>,
    videos: BTreeSet<&'a str>,
    images: Vec<&'a Expr>,
    may_generate_ids: bool,
}

impl<'a> PictureIds<'a> {
    fn in_view(view: &'a [Node]) -> Self {
        let mut ids = Self::default();
        for node in Node::walk(view) {
            match node {
                Node::Element { tag, attrs, .. } => {
                    ids.may_generate_ids |= tag == "markdown";
                    let Some(id) = attrs.iter().rev().find(|a| a.name == "id") else {
                        continue;
                    };
                    if tag == "image" {
                        ids.images.push(&id.value);
                    }
                    if let Expr::Str(name, _) = &id.value {
                        ids.elements.insert(name);
                        if tag == "video" {
                            ids.videos.insert(name);
                        }
                    } else {
                        ids.may_generate_ids = true;
                    }
                }
                Node::Use { .. } | Node::Children { .. } => ids.may_generate_ids = true,
                _ => {}
            }
        }
        ids
    }

    /// `share(files=["#id"])` (LLP 1125 D12): a literal `#id` that no element of
    /// the whole expanded view carries is refused here. Where some element's id
    /// is computed, or a node is not expanded or draws elements of its own
    /// (Markdown's headings), any id may exist, and the runner refuses a
    /// missing one into the journal when the share runs.
    fn share_pictures(&self, args: &[Expr]) -> Result<(), LowerError> {
        let wanted: Vec<(&str, Span)> = args
            .iter()
            .filter_map(|a| match a {
                Expr::NamedArg(n, value, _) if n == "files" => match value.as_ref() {
                    Expr::List(items, _) => Some(items),
                    _ => None,
                },
                _ => None,
            })
            .flatten()
            .filter_map(|item| match item {
                Expr::Str(s, at) => s.strip_prefix('#').map(|id| (id, *at)),
                _ => None,
            })
            .collect();
        if self.may_generate_ids {
            return Ok(());
        }
        match wanted.into_iter().find(|(id, _)| !self.elements.contains(id)) {
        Some((id, at)) => crate::err(
            "lower-share-picture",
            format!("`files=[\"#{id}\"]` names no element: nothing in the view has `id=\"{id}\"`, so there is no element to draw. Give the element to share `id=\"{id}\"`"),
            at,
        ),
        None => Ok(()),
    }
    }

    /// A computed target is checked by the live host. A literal video target can be checked
    /// here, after component expansion has supplied its attributes.
    fn video_window_options(&self, args: &[Expr]) -> Result<(), LowerError> {
        let Some(Expr::Str(target, _)) = args.iter().find(|a| !matches!(a, Expr::NamedArg(..)))
        else {
            return Ok(());
        };
        if self.videos.contains(target.as_str())
            && !self.images.iter().any(|id| names_literal(id, target))
        {
            if let Some(Expr::NamedArg(name, _, at)) =
                args.iter().find(|arg| matches!(arg, Expr::NamedArg(..)))
            {
                return crate::err(
                    "type-media-command",
                    format!("`{name}` is an image window option and \"{target}\" is a video"),
                    *at,
                );
            }
        }
        Ok(())
    }
}

/// Whether an `image`'s `id` expression explicitly names `target`. An unrelated
/// computed image id (`id=status`, `id=item.id`, ``id=`${name}` ``) must not
/// shadow a literal `video` id; only an image that explicitly names `target`
/// (such as a branch sharing that id) defers to the runtime check (#1799).
fn names_literal(id: &Expr, target: &str) -> bool {
    use contract_syntax::TemplatePart::Text;
    match id {
        Expr::Str(value, _) => value == target,
        Expr::Template(parts, _) => {
            parts.iter().all(|p| matches!(p, Text(_))) && {
                let mut joined = String::new();
                for p in parts {
                    if let Text(t) = p {
                        joined.push_str(t);
                    }
                }
                joined == target
            }
        }
        Expr::Ternary(_, then, otherwise, _) => {
            names_literal(then, target) || names_literal(otherwise, target)
        }
        Expr::Match { some, none, .. } => {
            names_literal(some, target) || names_literal(none, target)
        }
        _ => false,
    }
}

pub(crate) fn could_name(id: &Expr, target: &str) -> bool {
    use contract_syntax::TemplatePart::Text;
    match id {
        Expr::Str(value, _) => value == target,
        Expr::Template(parts, _) => {
            let mut rest = target;
            parts.iter().all(|part| match part {
                Text(text) => rest.split_once(text.as_str()).is_some_and(|(_, after)| {
                    rest = after;
                    true
                }),
                _ => true,
            }) && !matches!(parts.first(), Some(Text(prefix)) if !target.starts_with(prefix))
                && !matches!(parts.last(), Some(Text(suffix)) if !target.ends_with(suffix))
        }
        _ => true,
    }
}

pub(crate) fn canvas_targets(nodes: &[Node]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for node in Node::walk(nodes) {
        let Node::Element { tag, attrs, .. } = node else {
            continue;
        };
        if tag == "canvas" {
            for a in attrs.iter().filter(|a| a.name == "surface") {
                if let Expr::Ident(name, _) | Expr::Call(name, _, _) = &a.value {
                    out.insert(name.clone());
                }
            }
        }
    }
    out
}
