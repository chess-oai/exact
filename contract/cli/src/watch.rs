//! Watch admission (LLP 1126.002 D9): what the watch's live driver draws and
//! takes as input. The schema's `watch` column admits a prop or style row,
//! as `snapshot` does for a widget; absence refuses it at bake, with the edit
//! to make, so the watch never meets a node it cannot place.

use crate::CompileError;
use contract_lower::tags::{attr_valued, AttrTarget};
use contract_syntax::{Attr, Expr, File, Node, Span, Stmt, TemplatePart};
use exact_kernel::{PropId, StyleId};
use std::{collections::HashSet, sync::OnceLock};

/// The elements the driver draws: the snapshot driver's, and what a live
/// session adds (a scroller, a button, a text field).
const TAGS: &[&str] = &[
    "view", "box", "row", "column", "text", "image", "link", "main", "section", "header", "footer",
    "article", "aside", "hr", "time", "progress", "scroll", "button", "input",
];

/// The events the driver delivers: a tap, a field's text, and the
/// platform's Back to a navigation root. A scroller's offset reaches the
/// runner, but its `scroll` and `scrollend` are not dispatched yet.
const HANDLERS: &[&str] = &["press", "input", "navigate"];

/// A horizontal scroller: the driver scrolls vertically only. A value it
/// cannot read at bake may be one.
fn scrolls_across(row: StyleId, value: &Expr) -> bool {
    row.name() == "overflow_x"
        && match value {
            Expr::Str(s, _) => matches!(s.trim(), "scroll" | "auto"),
            _ => true,
        }
}

fn column(table: &str, name: &str) -> HashSet<String> {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json"))
            .expect("schema JSON");
    schema[table]
        .as_array()
        .expect("schema rows")
        .iter()
        .filter_map(|row| {
            let mark = row["watch"].as_str()?;
            assert_eq!(mark, "admit", "unknown watch admission");
            Some(row[name].as_str().expect("row name").to_string())
        })
        .collect()
}

/// Whether the watch driver admits a style row.
pub fn admits(row: StyleId) -> bool {
    static COLUMN: OnceLock<HashSet<String>> = OnceLock::new();
    COLUMN
        .get_or_init(|| column("styles", "field"))
        .contains(row.name())
}

/// Whether the watch driver admits a prop row.
pub fn admits_prop(row: PropId) -> bool {
    static COLUMN: OnceLock<HashSet<String>> = OnceLock::new();
    COLUMN
        .get_or_init(|| column("props", "name"))
        .contains(row.name())
}

fn refusal(id: &str, message: String, span: Span) -> CompileError {
    CompileError {
        pass: "watch",
        id: id.into(),
        message,
        span,
        file: None,
        related: Box::new([]),
    }
}

fn has_ascii_ci(text: &str, needle: &[u8]) -> bool {
    text.as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

/// A length the driver's style reader cannot resolve: `calc()` or `env()`,
/// which the kernel lays out but the drawn box does not take.
fn calculated(e: &Expr) -> bool {
    let has = |s: &str| has_ascii_ci(s, b"calc(") || has_ascii_ci(s, b"env(");
    match e {
        Expr::Str(s, _) => has(s),
        Expr::Template(parts, _) => parts
            .iter()
            .any(|p| matches!(p, TemplatePart::Text(s) if has(s))),
        Expr::Ternary(_, a, b, _) => calculated(a) || calculated(b),
        _ => false,
    }
}

fn attrs<'a>(tag: &str, attrs: impl IntoIterator<Item = &'a Attr>, errors: &mut Vec<CompileError>) {
    for a in attrs {
        let fail = |id, edit: &str| refusal(id, format!("`{}` on `{tag}`: {edit}", a.name), a.span);
        // Responsive `@media` rows resolve to the same underlying style property.
        if let Some((_, row)) = contract_syntax::media::media_of(&a.name) {
            debug_assert!(
                contract_syntax::media::media_of(row).is_none(),
                "nested @media attribute: {}",
                a.name
            );
            let plain = Attr {
                name: row.to_owned(),
                ..a.clone()
            };
            self::attrs(tag, std::iter::once(&plain), errors);
            continue;
        }
        // A state part's row (`:disabled opacity`, LLP 1121 D8). The runner's states
        // fold into ordinary rows, checked as they are; a host state (`:active`,
        // `:hover`, `:focus-visible`) is paint the driver does not draw.
        if let Some((state, row)) = contract_syntax::state::state_of(&a.name) {
            if matches!(state, "disabled" | "checked") {
                let plain = Attr {
                    name: row.to_owned(),
                    ..a.clone()
                };
                self::attrs(tag, std::iter::once(&plain), errors);
            } else {
                errors.push(fail(
                    "watch-state",
                    "the watch draws no pressed, hovered or focus paint; remove this state from the watch entry",
                ));
            }
            continue;
        }
        if a.name == "hatch" {
            errors.push(fail(
                "watch-hatch",
                "the watch has no native hatch; remove it from the watch entry",
            ));
            continue;
        }
        match attr_valued(&a.name, &a.value) {
            Some(AttrTarget::Handler(event)) if !HANDLERS.contains(&event) => errors.push(fail(
                "watch-handler",
                "the watch delivers press, input and the platform's Back; remove this handler from the watch entry",
            )),
            Some(AttrTarget::Surface | AttrTarget::MediaMetadata) => errors.push(fail(
                "watch-surface",
                "the watch has no GPU surface or media player; remove it from the watch entry",
            )),
            Some(AttrTarget::DataTransfer) => errors.push(fail(
                "watch-surface",
                "the watch lifts nothing to drag; remove `dataTransfer` from the watch entry",
            )),
            Some(AttrTarget::Prop(p) | AttrTarget::InvertedBoolProp(p)) if !admits_prop(p) => {
                let why = p.aria_number_refusal(Some(tag)).unwrap_or(
                    "the watch driver does not draw this prop; remove it from the watch entry",
                );
                errors.push(fail("watch-prop", why));
            }
            Some(AttrTarget::Styles(_) | AttrTarget::Shorthand | AttrTarget::Flex) => {
                if let Ok(rows) = contract_lower::style_values(&a.name, &a.value) {
                    if rows.iter().any(|(row, _)| !admits(*row)) {
                        errors.push(fail("watch-row", "the watch driver cannot draw this row; remove it from the watch entry"));
                    } else if rows.iter().any(|(row, value)| scrolls_across(*row, value)) {
                        errors.push(fail("watch-scroll-x", "the watch scrolls vertically only; write overflow-y, or overflow-x=\"hidden\""));
                    }
                }
                if calculated(&a.value) {
                    errors.push(fail("watch-calc", "the watch driver draws boxes at plain lengths; write points or a percentage, not calc() or env()"));
                }
                // The driver paints with the snapshot driver's leaves, so their
                // value limits are its own (one border for four sides, sRGB…).
                crate::snapshot::values::attribute(a, errors, true);
            }
            _ => {}
        }
    }
}

/// An image the driver cannot draw, in any branch: its leaf reads the bundle and
/// the app group, never the network. A source computed at run time is the runtime's.
fn remote_image(src: &Expr) -> bool {
    match src {
        Expr::Template(parts, _) => parts.iter().any(|p| match p {
            TemplatePart::Text(t) => t.contains("://"),
            TemplatePart::Expr(e) => remote_image(e),
        }),
        Expr::Str(..) => !crate::snapshot::local_image(src),
        Expr::Ternary(_, a, b, _)
        | Expr::Match {
            some: a, none: b, ..
        } => remote_image(a) || remote_image(b),
        Expr::Let { body, .. } => remote_image(body),
        _ => false,
    }
}

/// The rows a named style gives an element (`class=Name`, or `class=(cond ? A
/// : B)`), checked as its own are: each reachable alternative's after constant
/// folding, less the attributes or style rows the element overrides in the same
/// layer, which win in lowering (`contract/lower/src/class.rs`).
fn classes<'a>(file: &'a File, own: &'a [Attr], errors: &mut Vec<CompileError>) {
    type Layer<'b> = (Option<&'b str>, Option<&'b str>);
    fn layer(name: &str) -> (Layer<'_>, &str) {
        let (media, row_name) = match contract_syntax::media::media_of(name) {
            Some((q, r)) => (Some(q), r),
            None => (None, name),
        };
        let (state, lookup) = match contract_syntax::state::state_of(row_name) {
            Some((s, row)) if s != "active" => (Some(s), row),
            Some((s, _)) => (Some(s), row_name),
            None => (None, row_name),
        };
        ((media, state), lookup)
    }
    let mut own_rows: HashSet<(Layer<'a>, StyleId)> = HashSet::new();
    let mut own_single_rows: HashSet<(Layer<'a>, StyleId)> = HashSet::new();
    for o in own {
        let (l, lookup) = layer(&o.name);
        let unwrapped = Attr {
            name: lookup.to_owned(),
            ..o.clone()
        };
        let rows = contract_lower::tags::rows(&unwrapped);
        if rows.len() == 1 {
            own_single_rows.insert((l, rows[0]));
        }
        if crate::terminal::always_present(&o.value) {
            for row in rows {
                own_rows.insert((l, row));
            }
        }
    }
    for a in own.iter().filter(|a| a.name == "class") {
        if let Err(err) = contract_syntax::class::leaves(&a.value) {
            match err {
                contract_syntax::class::ClassError::TooManyLeaves { count, limit, span } => {
                    errors.push(refusal(
                        "watch-class",
                        format!(
                            "`class=` chooses among {count} style arms; at most {limit} are allowed"
                        ),
                        span,
                    ));
                }
                contract_syntax::class::ClassError::Invalid(_) => {
                    errors.push(refusal(
                        "watch-class",
                        "write a style name, `none`, or nested ternaries `class=(condition ? A : B)`, so the bake can check each"
                            .into(),
                        a.span,
                    ));
                }
            }
            continue;
        }
        let folded = contract_syntax::class::fold_expr(&a.value);
        let Ok(leaves) = contract_syntax::class::leaves(&folded) else {
            continue;
        };
        let mut seen: Vec<&str> = Vec::new();
        for leaf in leaves {
            if let contract_syntax::class::ClassLeaf::Style(name, _) = leaf {
                if !seen.contains(&name) {
                    seen.push(name);
                }
            }
        }
        let arm_styles: Vec<&contract_syntax::StyleDecl> = seen
            .iter()
            .flat_map(|name| file.styles.iter().filter(move |s| s.name == *name))
            .collect();
        let split = crate::terminal::split_names(&folded, &arm_styles);
        for style in arm_styles {
            let rows = style.attrs.iter().filter(|r| {
                let is_split = split.contains(r.name.as_str());
                if !is_split && own.iter().any(|o| o.name == r.name) {
                    return false;
                }
                let (l, lookup) = layer(&r.name);
                let unwrapped = Attr {
                    name: lookup.to_owned(),
                    ..(*r).clone()
                };
                let ids = contract_lower::tags::rows(&unwrapped);
                !(!ids.is_empty()
                    && ids.iter().all(|id| {
                        own_rows.contains(&(l, *id))
                            || (is_split && own_single_rows.contains(&(l, *id)))
                    }))
            });
            attrs(&format!("style {}", style.name), rows, errors);
        }
    }
}

/// Commands the watch entry refuses at compile time: `focus(id, preventScroll=…)`
/// cannot be honoured because the watch host handles no `focus` command.
fn check_stmts(stmts: &[Stmt], errors: &mut Vec<CompileError>) {
    let mut stack = vec![stmts];
    while let Some(body) = stack.pop() {
        for stmt in body {
            match stmt {
                Stmt::Command { name, args, span }
                    if name == "focus"
                        && args.iter().any(|arg| {
                            matches!(arg, Expr::NamedArg(opt, _, _) if opt == "preventScroll")
                        }) =>
                {
                    errors.push(refusal(
                        "watch-focus-prevent-scroll",
                        "`focus(id, preventScroll=…)` is not supported on watchOS: the watch does not handle `focus` commands; remove `preventScroll=` from the watch entry".into(),
                        *span,
                    ));
                }
                Stmt::If {
                    then, otherwise, ..
                } => {
                    stack.push(otherwise);
                    stack.push(then);
                }
                Stmt::Match { some, none, .. } => {
                    stack.push(none);
                    stack.push(&some.1);
                }
                Stmt::Call { body, .. } => stack.push(body),
                _ => {}
            }
        }
    }
}

/// Verify that `entry.component` is the first component declared in `file`.
pub(crate) fn check_component(
    file: &File,
    path: &std::path::Path,
    entry: &crate::manifest::WatchEntry,
) -> Result<(), CompileError> {
    if file.components.first().map(|c| c.name.as_str()) == Some(entry.component.as_str()) {
        return Ok(());
    }
    Err(CompileError {
        pass: "watch",
        id: "watch-component".to_owned(),
        message: format!(
            "app.json's watch.component is `{}`, which is not the first component of {}; make it the first, or name the first",
            entry.component, entry.source
        ),
        span: Span::default(),
        file: Some(path.to_path_buf().into_boxed_path()),
        related: Box::default(),
    })
}

/// Every refusal in a watch entry's file, each with the edit that admits it.
pub fn check(file: &File) -> Result<(), Vec<CompileError>> {
    let mut errors = Vec::new();
    // The driver stacks one tab's routes (LLP 1126.002 §4: tabs are stage 4's).
    if let Some(routes) = &file.routes {
        if routes.rows.iter().filter(|r| r.tab).count() > 1 {
            errors.push(refusal(
                "watch-tabs",
                "the watch shows one tab's routes; declare one `tab` in the watch entry's routes"
                    .into(),
                routes.span,
            ));
        }
    }
    for c in &file.components {
        for a in &c.actions {
            check_stmts(&a.body, &mut errors);
        }
        Node::walk(&c.view).for_each(|n| {
            if let Node::Element {
                tag,
                attrs: a,
                positional,
                span,
                ..
            } = n
            {
                if tag == "image" {
                    let src = a
                        .iter()
                        .find(|a| a.name == "src")
                        .map(|a| &a.value)
                        .or(positional.first());
                    if let Some(src) = src.filter(|src| remote_image(src)) {
                        errors.push(refusal(
                            "watch-image",
                            "the watch draws an image from the app: an `app:/` path, a bundle-relative path, or a `symbol:` source".into(),
                            src.span(),
                        ));
                    }
                }
                if !TAGS.contains(&tag.as_str()) {
                    errors.push(refusal(
                        "watch-tag",
                        format!("`{tag}` has no watch drawing; replace it with boxes, text, an image, a button, a field or a scroller"),
                        *span,
                    ));
                }
                attrs(tag, a, &mut errors);
            }
        });
    }
    match contract_syntax::inline::expand(file) {
        Ok(expanded) => {
            for n in Node::walk(&expanded.root.view) {
                if let Node::Element { attrs: a, .. } = n {
                    classes(file, a, &mut errors);
                }
            }
        }
        Err(_) => {
            for c in &file.components {
                for n in Node::walk(&c.view) {
                    if let Node::Element { attrs: a, .. } = n {
                        classes(file, a, &mut errors);
                    }
                }
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::distinct(errors, usize::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(src: &str) -> Vec<String> {
        let file = contract_syntax::parse(src).expect("parses");
        check(&file)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.id)
            .collect()
    }

    #[test]
    fn caltrains_watch_entry_is_admitted() {
        let src = include_str!("../../../apps/caltrain/watch.contract");
        assert_eq!(ids(src), Vec::<String>::new());
    }

    #[test]
    fn what_the_driver_cannot_draw_or_deliver_is_refused() {
        let ok = "component A\n  action go\n    nothing()\n  view\n    scroll width=\"100%\" height=\"100%\"\n      button press=go padding=8 border-radius=10\n        text \"Go\"\n";
        assert_eq!(ids(ok), Vec::<String>::new());
        let bad = "component A\n  action go\n    nothing()\n  view\n    column width=\"calc(100% - 8px)\" hover=go\n      canvas width=10\n      text \"hi\" box-shadow=\"0 1px #000\"\n";
        assert_eq!(
            ids(bad),
            ["watch-calc", "watch-handler", "watch-tag", "watch-row"]
        );
        let scrolled = "component A\n  action go\n    nothing()\n  view\n    column scroll=go overflow-x=\"scroll\"\n      text \"hi\"\n";
        assert_eq!(ids(scrolled), ["watch-handler", "watch-scroll-x"]);
        let clipped = "component A\n  view\n    column overflow=\"hidden\" data-privacy=\"private\"\n      link href=\"/stations\"\n        text \"Stations\"\n";
        assert_eq!(ids(clipped), Vec::<String>::new());
        let tabs = "routes nav\n  tab home \"/\"\n  tab more \"/more\"\ncomponent A\n  view\n    text \"hi\"\n";
        assert_eq!(ids(tabs), ["watch-tabs"]);
    }

    /// A named style is checked as an element's own rows are, and the leaves'
    /// paint limits are the watch's: one border for four sides, a local image.
    /// A computed value is the runtime's.
    #[test]
    fn named_styles_and_the_leaves_paint_limits_are_the_watchs() {
        let classed = "style Card\n  box-shadow=\"0 1px #000\"\nstyle Wide\n  overflow-x=\"scroll\"\ncomponent A\n  state on = false\n  view\n    column class=Card\n      column class=(on ? Wide : Card)\n        text \"hi\"\n";
        assert_eq!(ids(classed), ["watch-row", "watch-scroll-x"]);
        let painted = "component A\n  view\n    column border-left=\"4px solid red\"\n      image \"https://example.com/a.png\" width=10 height=10\n      image \"assets/a.png\" width=10 height=10\n";
        assert_eq!(ids(painted), ["snapshot-border", "watch-image"]);
        let computed = "component A\n  state tint = \"#ff0000\"\n  state src = \"assets/a.png\"\n  view\n    column color=tint background-color=\"accent.fill\" overflow-y=\"auto\"\n      image src width=10 height=10\n";
        assert_eq!(ids(computed), Vec::<String>::new());
        // The element's own row wins over its style's, as lowering has it; a
        // style's state block is a host state the watch does not paint.
        let overridden = "style Shared\n  overflow-x=\"auto\"\nstyle Pressy\n  :active\n    background-color=\"red\"\n  :disabled\n    opacity=0.4\ncomponent A\n  view\n    column class=Shared overflow-x=\"hidden\"\n      column class=Pressy\n        text \"hi\"\n      column class=Pressy\n        text \"again\"\n";
        assert_eq!(ids(overridden), ["watch-state"]);
        let disabled = "style Off\n  :disabled\n    box-shadow=\"0 1px #000\"\ncomponent A\n  view\n    column class=Off\n      text \"hi\"\n";
        assert_eq!(ids(disabled), ["watch-row"]);
        let branched = "component A\n  state id = \"a\"\n  state on = false\n  view\n    image (on ? `https://example.com/${id}.png` : \"assets/b.png\") width=10 height=10\n";
        assert_eq!(ids(branched), ["watch-image"]);
        let tokened = "component A\n  view\n    column border=\"1px solid accent.fill\" background-image=\"linear-gradient(accent.fill, white)\"\n      column background-image=\"conic-gradient(accent.fill, white)\"\n        text \"hi\"\n";
        assert_eq!(ids(tokened), ["snapshot-gradient"]);
        // CSS function names match in any ASCII case (#3478).
        let upper = "component A\n  view\n    column width=\"CALC(100% - 8px)\" padding-top=\"ENV(safe-area-inset-top)\" background-image=\"CONIC-GRADIENT(accent.fill, white)\"\n      column background-image=\"REPEATING-LINEAR-GRADIENT(accent.fill, white)\"\n        column background-image=\"URL(accent.fill)\"\n          text \"hi\"\n";
        assert_eq!(
            ids(upper),
            [
                "watch-calc",
                "watch-calc",
                "snapshot-gradient",
                "snapshot-gradient",
                "snapshot-gradient",
            ]
        );
    }

    /// An app directory holding `files`, removed on drop.
    struct App(std::path::PathBuf);
    impl App {
        fn new(files: &[(&str, &str)]) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("exact-watch-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("app.json"),
                r#"{"name":"W","app":{"id":"dev.exact.w","name":"W"}}"#,
            )
            .unwrap();
            for (name, src) in files {
                std::fs::write(dir.join(name), src).unwrap();
            }
            Self(dir)
        }
        fn compile(&self, component: &str) -> Vec<String> {
            let entry = crate::manifest::WatchEntry {
                source: "watch.contract".into(),
                component: component.into(),
                sync: Default::default(),
            };
            crate::compile_watch(&self.0, &entry)
                .err()
                .unwrap_or_default()
                .into_iter()
                .map(|e| e.id)
                .collect()
        }
    }
    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_document_scroll_by_is_refused() {
        let app = App::new(&[(
            "watch.contract",
            "component Root\n  action go\n    scrollBy(0, 16)\n  view\n    button \"Go\" press=go\n",
        )]);
        assert_eq!(app.compile("Root"), ["lower-scroll-by-host"]);
    }

    #[test]
    fn the_named_component_must_be_the_files_first() {
        let app = App::new(&[(
            "watch.contract",
            "component Root\n  view\n    text \"hi\"\n",
        )]);
        assert_eq!(app.compile("Root"), Vec::<String>::new());
        assert_eq!(app.compile("Other"), ["watch-component"]);
    }

    #[test]
    fn a_used_files_components_are_admitted_too() {
        let app = App::new(&[
            (
                "watch.contract",
                "use Card from \"./card.contract\"\ncomponent Root\n  view\n    Card()\n",
            ),
            (
                "card.contract",
                "component Card\n  view\n    canvas width=10\n",
            ),
        ]);
        assert_eq!(app.compile("Root"), ["watch-tag"]);
    }

    /// The watch draws a route's `header` as written, so the iOS navigation
    /// bar's rule (`lower-header-item`) is the app's main entry's alone.
    #[test]
    fn a_watch_entry_keeps_the_route_header_the_ios_bar_refuses() {
        let src = "routes nav\n  home \"/\"\ncomponent Root\n  view\n    main navigationKey=`${top(nav).id}`\n      for e in stack(nav) key=e.id\n        column navigationKey=`${e.id}`\n          header\n            text \"Car\" role=\"heading\" aria-level=1\n            progress\n          text \"body\"\n";
        let app = App::new(&[
            (
                "app.json",
                r#"{"name":"W","app":{"id":"dev.exact.w","name":"W"},"host":{"ios":{}}}"#,
            ),
            ("app.contract", src),
            ("watch.contract", src),
        ]);
        assert_eq!(app.compile("Root"), Vec::<String>::new());
        let phone = crate::compile_path(&app.0.join("app.contract")).unwrap_err();
        assert_eq!(phone.id, "lower-header-item");
    }

    #[test]
    fn composition_events_are_refused_by_name() {
        let src = "component Root\n  action a(v: string)\n    let x = v\n  view\n    input value=\"\" compositionstart=a compositionend=a\n";
        let errs = check(&contract_syntax::parse(src).unwrap()).unwrap_err();
        assert_eq!(errs.len(), 2);
        for (e, n) in errs.iter().zip(["compositionstart", "compositionend"]) {
            assert!(e.id == "watch-handler" && e.message.contains(n), "{e}");
        }
    }

    #[test]
    fn positions_and_counts_are_refused_with_the_reason_for_their_element() {
        let src = "component Root\n  view\n    column role=\"listbox\" aria-label=\"Fruits\"\n      text \"Apple\" role=\"option\" aria-posinset=5 aria-setsize=100\n    column role=\"grid\" aria-rowcount=10\n      row role=\"row\" aria-rowindex=2\n        text \"A\" role=\"gridcell\"\n    table aria-rowcount=10\n      tr aria-rowindex=2\n        td\n          text \"A\"\n";
        let errs = check(&contract_syntax::parse(src).unwrap()).unwrap_err();
        let props: Vec<_> = errs.iter().filter(|e| e.id == "watch-prop").collect();
        let (watch, boxes) = (
            "the watch driver does not draw this prop",
            "a grid built from boxes has no row numbers",
        );
        let expected = [
            ("aria-posinset", watch),
            ("aria-setsize", watch),
            ("aria-rowcount", boxes),
            ("aria-rowindex", boxes),
            ("aria-rowcount", watch),
            ("aria-rowindex", watch),
        ];
        assert_eq!(props.len(), expected.len(), "{errs:?}");
        for (e, (name, why)) in props.iter().zip(expected) {
            assert!(e.message.contains(name) && e.message.contains(why), "{e}");
        }
    }

    #[test]
    fn focus_prevent_scroll_is_refused_in_a_watch_entry() {
        for command in [
            r#"focus("field", preventScroll=true)"#,
            r#"focus("field", preventScroll=false)"#,
            r#"focus("field", preventScroll=(not quiet))"#,
        ] {
            let src = format!(
                "component Root\n  state quiet = true\n  action go\n    if quiet\n      {command}\n  view\n    column\n      input id=\"field\" value=\"\"\n      button press=go\n        text \"Go\"\n"
            );
            let app = App::new(&[("watch.contract", &src)]);
            let entry = crate::manifest::WatchEntry {
                source: "watch.contract".into(),
                component: "Root".into(),
                sync: Default::default(),
            };
            let errors = crate::compile_watch(&app.0, &entry).unwrap_err();
            assert_eq!(
                errors.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
                ["watch-focus-prevent-scroll"],
                "{command}"
            );
            assert!(
                errors[0].message.contains("preventScroll")
                    && errors[0].message.contains("watchOS"),
                "{command}: {}",
                errors[0].message
            );
        }
        // A `use`-imported component is checked too.
        let imported = App::new(&[
            (
                "watch.contract",
                "use Helper from \"./helper.contract\"\ncomponent Root\n  view\n    Helper()\n",
            ),
            (
                "helper.contract",
                "component Helper\n  action go\n    focus(\"field\", preventScroll=true)\n  view\n    column\n      input id=\"field\" value=\"\"\n      button press=go\n        text \"Go\"\n",
            ),
        ]);
        assert_eq!(imported.compile("Root"), ["watch-focus-prevent-scroll"]);
        // Plain `focus(id)` and bare `focus()` keep compiling as on main.
        let plain = App::new(&[(
            "watch.contract",
            "component Root\n  action go\n    focus(\"field\")\n    focus()\n  view\n    column\n      input id=\"field\" value=\"\"\n      button press=go\n        text \"Go\"\n",
        )]);
        assert_eq!(plain.compile("Root"), Vec::<String>::new());
    }

    #[test]
    fn control_size_on_input_is_refused_by_name() {
        let src = "style Compact\n  -exact-control-size = \"small\"\nstyle MediaCompact\n  @media (min-width: 600px)\n    -exact-control-size = \"small\"\ncomponent Root\n  state dense = true\n  view\n    column\n      input value=\"\" -exact-control-size=\"small\"\n      input value=\"\"\n        @media (min-width: 600px)\n          -exact-control-size = \"small\"\n      input value=\"\" class=Compact\n      input value=\"\" class=(dense ? MediaCompact : none)\n";
        let errs = check(&contract_syntax::parse(src).unwrap()).unwrap_err();
        assert_eq!(errs.len(), 4, "{errs:?}");
        for e in &errs {
            assert!(
                e.id == "watch-row" && e.message.contains("-exact-control-size"),
                "{e}"
            );
        }
        let app = App::new(&[(
            "watch.contract",
            "component Root\n  view\n    input value=\"\"\n      @media (min-width: 600px)\n        -exact-control-size = \"small\"\n",
        )]);
        assert_eq!(app.compile("Root"), ["watch-row"]);
        // Unreachable constant-folded `class=` arm and shorthand-overridden longhand pass.
        let ok = App::new(&[(
            "watch.contract",
            "style Compact\n  -exact-control-size = \"small\"\nstyle CalcPad\n  padding-top = \"calc(100% - 8px)\"\ncomponent Root\n  view\n    column class=CalcPad padding=8\n      input value=\"\" class=(false ? Compact : none)\n",
        )]);
        assert_eq!(ok.compile("Root"), Vec::<String>::new());

        // Conditional-`none` shorthand overrides leave class longhands active at runtime
        // (`emit_layered_styles`), so watch validation still refuses them.
        let cond_none = "\
style Bad
  padding-top = \"calc(100% - 8px)\"
  border-top-width = 2
component Root
  state c = false
  view
    column class=Bad padding=(c ? 8 : none) border-width=(c ? 1 : none)
      text \"hi\"
";
        assert_eq!(ids(cond_none), ["watch-calc", "snapshot-border"]);
        let cond_app = App::new(&[("watch.contract", cond_none)]);
        assert_eq!(cond_app.compile("Root"), ["watch-calc", "snapshot-border"]);

        // Constant-folded non-`none` shorthand overrides and exact-name overrides still pass.
        let const_ok = App::new(&[(
            "watch.contract",
            "\
style Bad
  padding-top = \"calc(100% - 8px)\"
  border-top-width = 2
component Root
  state c = false
  view
    column
      column class=Bad padding=(true ? 8 : none) border-width=(true ? 1 : none)
        text \"hi\"
      column class=Bad padding-top=(c ? 8 : none) border-width=1
        text \"hi\"
",
        )]);
        assert_eq!(const_ok.compile("Root"), Vec::<String>::new());

        // Prop-substituted `class=` arms follow reachability, and row-split conditional
        // shorthands are not hidden by conditional-`none` own shorthands.
        let prop_ok = App::new(&[(
            "watch.contract",
            "\
style Compact
  -exact-control-size = \"small\"
component Root
  view
    Field(dense=false)
component Field
  props
    dense: bool
  view
    input value=\"\" class=(dense ? Compact : none)
",
        )]);
        assert_eq!(prop_ok.compile("Root"), Vec::<String>::new());

        let prop_bad = App::new(&[(
            "watch.contract",
            "\
style Compact
  -exact-control-size = \"small\"
component Root
  view
    Field(dense=true)
component Field
  props
    dense: bool
  view
    input value=\"\" class=(dense ? Compact : none)
",
        )]);
        assert_eq!(prop_bad.compile("Root"), ["watch-row"]);

        let split_calc = "\
style A
  padding = \"calc(100% - 8px)\"
style B
  padding-top = 4
component Root
  state cond = true
  state c = false
  view
    column class=(cond ? A : B) padding=(c ? 8 : none)
      text \"hi\"
";
        assert_eq!(ids(split_calc), ["watch-calc"]);
        let split_app = App::new(&[("watch.contract", split_calc)]);
        assert_eq!(split_app.compile("Root"), ["watch-calc"]);
    }

    #[test]
    fn build_advised_reads_declared_watch_entry_with_watch_profile_and_warnings() {
        let header_src = "\
theme
  AccentColor = \"#0066cc\"
routes nav
  home \"/\"
component Root
  state count = 0
  action go
    count = count + 1
  view
    main navigationKey=`${top(nav).id}`
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}`
          header
            text \"Car\" role=\"heading\" aria-level=1
            progress
          image \"symbol:sf/tram.fill\" width=16 height=16
          button press=go
            text \"Go\"
";
        let app = App::new(&[
            (
                "app.json",
                r#"{"name":"W","app":{"id":"dev.exact.w","name":"W"},"host":{"web":{},"ios":{},"macos":{},"android":{}},"watch":{"source":"watch.contract","component":"Root"}}"#,
            ),
            ("app.contract", header_src),
            ("watch.contract", header_src),
        ]);
        let watch_path = app.0.join("watch.contract");
        let advised = crate::compile_path_advised(
            &watch_path,
            true,
            contract_lower::Profile::Web,
            contract_lower::MAX_WARNINGS,
        );
        let (compiled, warnings) = advised.compiled;
        assert!(
            compiled.is_ok(),
            "watch entry builds through compile_path_advised without lower-header-item: {:?}",
            compiled.err()
        );
        let warn_ids: Vec<&str> = warnings.iter().map(|w| w.id.as_str()).collect();
        for forbidden in [
            "header-item-left-out",
            "lower-header-no-bar",
            "lower-header-unplaced",
            "forma-unreachable",
            "style-undrawn",
            "lower-symbol-platform",
            "lower-web-unavailable-read",
        ] {
            assert!(
                !warn_ids.contains(&forbidden),
                "watch entry should not emit {forbidden}: {warnings:#?}"
            );
        }

        // The main `app.contract` in the same app still enforces the iOS bar rule
        // and reports the app's shipped-target warnings.
        let main_advised = crate::compile_path_advised(
            &app.0.join("app.contract"),
            true,
            contract_lower::Profile::Web,
            contract_lower::MAX_WARNINGS,
        );
        let main_errs: Vec<String> = main_advised
            .compiled
            .0
            .err()
            .expect("app.contract refuses non-bar header item on iOS")
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert!(
            main_errs.contains(&"lower-header-item".to_owned()),
            "{main_errs:?}"
        );
        let main_warns: Vec<&str> = main_advised
            .compiled
            .1
            .iter()
            .map(|w| w.id.as_str())
            .collect();
        assert!(
            main_warns.contains(&"lower-symbol-platform"),
            "main app still reports non-Apple SF symbol warning: {main_warns:?}"
        );
        assert!(
            main_warns.contains(&"header-item-left-out"),
            "main app still reports Android/macOS header-item-left-out: {main_warns:?}"
        );

        // Watch admission (`watch::check`) refuses a `canvas` even through `compile_path_advised`.
        let bad_canvas = "component Root\n  view\n    canvas width=10\n";
        let stdin_advised =
            crate::with_contract_texts(vec![(watch_path.clone(), bad_canvas.to_owned())], || {
                crate::compile_path_advised(
                    &watch_path,
                    true,
                    contract_lower::Profile::Web,
                    contract_lower::MAX_WARNINGS,
                )
            });
        let err_ids: Vec<String> = stdin_advised
            .compiled
            .0
            .err()
            .expect("canvas refused in watch entry")
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(err_ids, ["watch-tag"]);

        // Component mismatch is also refused via `compile_path_advised`.
        let wrong_root = "component Other\n  view\n    text \"hi\"\n";
        let mismatch =
            crate::with_contract_texts(vec![(watch_path.clone(), wrong_root.to_owned())], || {
                crate::compile_path_advised(
                    &watch_path,
                    true,
                    contract_lower::Profile::Web,
                    contract_lower::MAX_WARNINGS,
                )
            });
        let mismatch_ids: Vec<String> = mismatch
            .compiled
            .0
            .err()
            .expect("wrong watch.component refused")
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(mismatch_ids, ["watch-component"]);
    }
}
