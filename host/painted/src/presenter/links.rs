//! A followed link (LLP 1038 §7; LLP 1045 D4): a press on a Markdown
//! reader's link run, an inline run's `href` or a `link href` follows it,
//! as the web's same-document link and Apple's `ExactSession.follow` do. A
//! path naming one of the app's routes is a location for the navigation
//! root's `navigate`; an `http`, `https`, `mailto` or `tel` target leaves
//! the app: the host's shell opens it (LLP 1115.001 D5), and a host with no
//! shell, which has no browser, logs it instead.
use super::*;

pub(super) type UrlOpener = Box<dyn Fn(&str) -> Result<(), String>>;
pub(super) type FileViewer =
    Box<dyn Fn(&str, &str, Option<&[std::path::PathBuf; 3]>, &str) -> Result<(), String>>;

/// A link that takes a press.
pub(crate) struct PressLink {
    pub(crate) owner: ViewId,
    /// An inert or disabled link takes the press with no destination.
    pub(crate) href: Option<String>,
}

impl<D: DataSource> Presenter<D> {
    /// Use the window's default browser, mail app or dialer for external links.
    pub fn set_url_opener(&mut self, open: impl Fn(&str) -> Result<(), String> + 'static) {
        self.url_opener = Some(Box::new(open));
    }

    /// Use the desktop carrier's native file previewer for `showFile(path, title=)` (LLP 1069.012).
    pub fn set_file_viewer(
        &mut self,
        open: impl Fn(&str, &str, Option<&[std::path::PathBuf; 3]>, &str) -> Result<(), String>
            + 'static,
    ) {
        self.file_viewer = Some(Box::new(open));
    }

    /// The link under the point in a painted paragraph, else the nearest
    /// `href` at or above the hit. A link's own handler takes precedence.
    pub(crate) fn link_at(&self, hit: ViewId, point: Option<(f32, f32)>) -> Option<PressLink> {
        let kernel = self.host.kernel();
        let node = kernel.node(hit)?;
        if let Some(run) = point
            .filter(|_| node.node_type == NodeType::Text)
            .and_then(|(x, y)| self.run_link_target(hit, x, y))
        {
            return run;
        }
        let mut at = Some(hit);
        while let Some(id) = at {
            let node = kernel.node(id)?;
            if let Some(href) = node.props.link() {
                return self
                    .unhandled_href(id, href)
                    .map(|href| self.press_link(id, hit, href));
            }
            at = node.parent;
        }
        None
    }

    /// A link activated directly by a key, bar item or accessibility action.
    pub(super) fn link_on(&self, id: ViewId) -> Option<PressLink> {
        let node = self.host.kernel().node(id)?;
        let href = self.unhandled_href(id, node.props.link()?)?;
        Some(self.press_link(id, id, href))
    }

    fn unhandled_href<'a>(&self, id: ViewId, href: &'a str) -> Option<&'a str> {
        (!self
            .host
            .runner()
            .handlers_of(id)
            .contains(&EventKind::Press))
        .then_some(href)
    }

    fn press_link(&self, owner: ViewId, hit: ViewId, href: &str) -> PressLink {
        let kernel = self.host.kernel();
        let disabled = std::iter::successors(kernel.node(hit), |node| {
            node.parent.and_then(|parent| kernel.node(parent))
        })
        .any(|node| node.props.bool(PropId::Disabled) == Some(true));
        let enabled = !disabled && !self.host.authored_visibility(hit).1;
        PressLink {
            owner,
            href: enabled.then(|| href.to_owned()),
        }
    }

    /// Whether the press reaches `target` before the link on its listener path.
    pub(crate) fn link_listener(
        &self,
        hit: ViewId,
        target: ViewId,
        link: Option<&PressLink>,
    ) -> bool {
        let Some(link) = link else {
            return true;
        };
        let kernel = self.host.kernel();
        // A link run inside the hit paragraph takes the press at the paragraph.
        if kernel
            .node(link.owner)
            .is_some_and(|node| node.node_type == NodeType::Text)
            && self.is_inside(link.owner, hit)
        {
            return false;
        }
        let mut at = Some(hit);
        while let Some(id) = at {
            if id == link.owner {
                return false;
            }
            if id == target {
                return true;
            }
            at = kernel
                .node(id)
                .and_then(|node| self.kernel_listener_parent(&node));
        }
        true
    }

    /// The nearest `press` handler and the link to follow. A link with no
    /// `press` of its own stops the press from reaching handlers above it on
    /// the listener path.
    pub(crate) fn press_targets(
        &self,
        hit: ViewId,
        point: Option<(f32, f32)>,
    ) -> (Option<ViewId>, Option<PressLink>) {
        let link = self.link_at(hit, point);
        let target = self
            .handler_target(hit, EventKind::Press)
            .filter(|&target| self.link_listener(hit, target, link.as_ref()));
        (target, link)
    }

    pub(crate) fn follow_press_link(
        &mut self,
        from: ViewId,
        link: PressLink,
        now_ms: f64,
    ) -> Option<ViewId> {
        self.follow(from, &link.href?, now_ms);
        Some(from)
    }

    /// The glyph under a point in `id`'s painted paragraph, and its run's
    /// link: a Markdown run's own target, or an inline run's `href` (its
    /// leaf or an inline ancestor below the paragraph).
    pub(super) fn run_link(&self, id: ViewId, x: f32, y: f32) -> Option<String> {
        self.run_link_target(id, x, y).flatten()?.href
    }

    fn run_link_target(&self, id: ViewId, x: f32, y: f32) -> Option<Option<PressLink>> {
        let run = self.inline_run_at(id, x, y)?;
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        if node.props.str(PropId::Markup) == Some("markdown") {
            let href = &self.paragraph(id)?.runs().get(run)?.href;
            return (!href.is_empty()).then(|| Some(self.press_link(id, id, href)));
        }
        let hit = *node.text_leaves().get(run)?;
        let mut at = Some(hit);
        while let Some(leaf) = at.filter(|leaf| *leaf != id) {
            let leaf = kernel.node(leaf)?;
            if let Some(href) = leaf.props.link() {
                return Some(
                    self.unhandled_href(leaf.id, href)
                        .map(|href| self.press_link(leaf.id, hit, href)),
                );
            }
            at = leaf.parent;
        }
        None
    }

    fn inline_run_at(&self, id: ViewId, x: f32, y: f32) -> Option<usize> {
        let _roles = self.host.runner().bind_roles();
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        let paragraph = self.paragraph(id)?;
        let b = self.boxes.iter().find(|b| b.id == id)?.for_hit();
        let content = exact_kernel::svg::scene::content_box(kernel, &node);
        let inverse = crate::placement::inverse(b.scroll_mapping()?)?;
        let (x, y) = crate::placement::map(&inverse, x, y);
        let (tx, ty) = b.text_origin?;
        let (mut px, mut py) = (x - tx, y - ty);
        let lines = if let Some(fragments) = kernel.fragments(node.key) {
            let rect = b.scroll_rect();
            let fragment = fragments
                .iter()
                .find(|g| g.contains(x - rect.0, y - rect.1))?;
            px -= fragment.dx;
            py -= fragment.dy;
            fragment.lines.0 as usize..fragment.lines.1 as usize
        } else {
            py -= kernel.text_line_offset(&node);
            0..usize::MAX
        };
        let left = kernel.text_item_box(&node).map_or(0.0, |item| item.x);
        let (px, py) = (px - content.0 - left, py - content.1);
        // The line whose box the point is in: from a little over the glyphs'
        // ascent above its baseline to their descent below it.
        paragraph
            .layout_runs()
            .zip(paragraph.baselines())
            .enumerate()
            .filter(|(i, _)| lines.contains(i))
            .map(|(_, line)| line)
            .flat_map(|(line, baseline)| {
                line.glyphs
                    .iter()
                    .map(move |g| (g, *baseline, line.run_base))
            })
            .find(|(g, baseline, _)| {
                (g.x..g.x + g.w).contains(&px)
                    && (baseline - g.font_size * 1.05..baseline + g.font_size * 0.35).contains(&py)
            })
            .map(|(g, _, base)| g.run(base))
    }

    pub(super) fn inline_hit(&self, id: ViewId, x: f32, y: f32) -> Option<ViewId> {
        self.inline_hit_with_region(id, x, y, false)
    }

    pub(super) fn inline_hit_with_region(
        &self,
        id: ViewId,
        x: f32,
        y: f32,
        window_drag: bool,
    ) -> Option<ViewId> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        if node.node_type != NodeType::Text || node.props.str(PropId::Text).is_some() {
            return None;
        }
        let run = self.inline_run_at(id, x, y)?;
        let mut at = node.text_leaves().get(run).copied();
        while let Some(leaf) = at.filter(|leaf| *leaf != id) {
            let leaf = kernel.node(leaf)?;
            if leaf.computed_row(exact_kernel::StyleId::PointerEvents, |s| s.pointer_events)
                != exact_kernel::PointerEvents::None
                && crate::paint::paints(kernel, leaf.id, None)
                && (leaf.props.link().is_some()
                    || leaf.props.str(PropId::ContextPopover).is_some()
                    || leaf.props.str(PropId::Popovertarget).is_some()
                    || exact_kernel::Invocation::of(kernel, &leaf).is_some()
                    || window_drag && leaf.style.mask.has(exact_kernel::StyleId::AppRegion)
                    || self.host.runner().handlers_of(leaf.id).iter().any(|kind| {
                        matches!(
                            kind,
                            EventKind::Press
                                | EventKind::Contextmenu
                                | EventKind::Hover
                                | EventKind::Dblclick
                                | EventKind::Pointerdown
                                | EventKind::Pointerup
                        )
                    }))
            {
                return Some(leaf.id);
            }
            at = leaf.parent;
        }
        None
    }

    /// The paragraph whose paint box the inline node `id` shares.
    pub(super) fn inline_block(&self, id: ViewId) -> Option<ViewId> {
        let kernel = self.host.kernel();
        let mut parent = kernel.node(id)?.parent?;
        loop {
            let node = kernel.node(parent)?;
            if node.node_type != NodeType::Text {
                return None;
            }
            if self.boxes.iter().any(|b| b.id == parent) {
                return Some(parent);
            }
            parent = node.parent?;
        }
    }

    /// Inline nodes keep the paragraph's captured ownership and placement,
    /// including wrapping, fragmentation and its scroll mapping.
    pub(super) fn inline_box(&self, id: ViewId) -> Option<PaintedBox> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        if node.node_type != NodeType::Text || !crate::paint::paints(kernel, id, None) {
            return None;
        }
        let parent = self.inline_block(id)?;
        let mut painted = self.boxes.iter().find(|b| b.id == parent)?.clone();
        let paragraph = self.brush.inline_text.get(&parent)?;
        painted.id = id;
        painted.with_scroll_rect(paragraph.local_frame(id)?)
    }

    /// Each non-empty wrapped line fragment of inline node `id`, paired with a
    /// glyph-aligned viewport aim point inside `inline_run_at`'s vertical band.
    pub(super) fn inline_fragment_boxes(&self, id: ViewId) -> Vec<(PaintedBox, (f32, f32))> {
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(id) else {
            return Vec::new();
        };
        if node.node_type != NodeType::Text || !crate::paint::paints(kernel, id, None) {
            return Vec::new();
        }
        let Some(parent) = self.inline_block(id) else {
            return Vec::new();
        };
        let Some(parent_box) = self.boxes.iter().find(|b| b.id == parent) else {
            return Vec::new();
        };
        let Some(paragraph) = self.brush.inline_text.get(&parent) else {
            return Vec::new();
        };
        let font_size = node.computed_row(exact_kernel::StyleId::FontSize, |s| s.font_size);
        let mapping = parent_box.scroll_mapping();
        paragraph
            .local_fragments(id)
            .into_iter()
            .filter(|(rect, _)| rect.2 > 0. && rect.3 > 0.)
            .filter_map(|(local, baseline)| {
                let mut painted = parent_box.clone();
                painted.id = id;
                let frag = painted.with_scroll_rect(local)?;
                let aim = mapping
                    .map(|m| {
                        crate::placement::map(
                            &m,
                            local.0 + local.2 * 0.5,
                            baseline - font_size * 0.35,
                        )
                    })
                    .unwrap_or_else(|| frag.center());
                Some((frag, aim))
            })
            .collect()
    }

    /// Follow `href` from `from`: a path naming a declared route navigates
    /// the navigation root above `from`; anything else the reader keeps
    /// leaves the app, where the host's shell can open it.
    pub(crate) fn follow(&mut self, from: ViewId, href: &str, now_ms: f64) {
        // A link to a fragment (`href="#moves"`) is the visit shown, at that
        // fragment (LLP 1153 D5).
        let shown = (href.trim().starts_with('#'))
            .then(|| {
                self.host
                    .router_op()
                    .map(|op| format!("{}{}", op.url, href.trim()))
            })
            .flatten();
        let Some(target) = shown
            .as_deref()
            .or_else(|| crate::text::markup::target(href))
        else {
            self.host.log(format!(
                "link {href:?}: only an app path, http, https, mailto and tel are followed"
            ));
            return;
        };
        if target.starts_with('/') && self.host.runner().route_matches(target) {
            let kernel = self.host.kernel();
            let mut at = Some(from);
            while let Some(id) = at {
                let Some(node) = kernel.node(id) else { break };
                if node.props.str(PropId::NavigationBack).is_some()
                    && self
                        .host
                        .runner()
                        .handlers_of(id)
                        .contains(&EventKind::Navigate)
                {
                    let location = target.to_string();
                    // The work a followed link starts is not the person's (LLP 1123 D6)
                    let error = self.not_the_persons(|p| {
                        (p.host)
                            .dispatch_at(id, Event::Navigate(location), now_ms)
                            .or(p.after_commit())
                    });
                    if let Some(error) = error {
                        self.host.log(error);
                    }
                    return;
                }
                at = node.parent;
            }
            self.host.log(format!(
                "link {target}: no navigation root takes `navigate` here"
            ));
            return;
        }
        // The shell's browser, mail app or dialer.
        if self.leave(target) {
            return;
        }
        // No browser, mail or phone app on the headless/DRM host.
        self.host.log(format!(
            "openURL {target}: the Linux host has no browser to open it in"
        ));
    }

    /// A URL arriving from outside while the app runs (LLP 1133.023 D15
    /// item 3: Android's `onNewIntent`, a shortcut): its location, as a
    /// link's, goes to the navigation root's `navigate` when the root routes
    /// it, at its scheme's registered `protocol_handlers` template when there
    /// is one (`app::incoming_location`). The refusal, else `None`.
    pub fn open_location(&mut self, href: &str, now_ms: f64) -> Option<String> {
        let Some(location) = crate::app::incoming_location_at(href, &self.host.incoming_links)
        else {
            return Some(format!("open {href}: URL is outside this app"));
        };
        let location = match self.host.runner_mut().resolve_external(&location) {
            Ok(target) => target,
            Err(reason) => return Some(format!("open {location}: {reason}")),
        };
        if !self.host.runner().route_accepts(&location) {
            return Some(format!("open {location}: no route matches it"));
        }
        let root = self.navigation_root().filter(|root| {
            self.host
                .runner()
                .handlers_of(*root)
                .contains(&EventKind::Navigate)
        });
        let Some(root) = root else {
            return Some(format!(
                "open {location}: no navigation root takes `navigate`"
            ));
        };
        // The work a followed link starts is not the person's (LLP 1123 D6)
        self.not_the_persons(|p| {
            (p.host)
                .dispatch_at(root, Event::Navigate(location), now_ms)
                .or(p.after_commit())
        })
    }

    /// The launch URL of the first window to show a host that booted with
    /// nothing showing it (LLP 1133.017 D7: Android's boot for a wake), read
    /// as `EXACT_LAUNCH_URL` is at a boot. The refusal, else `None`.
    pub fn launch_location(&mut self, href: &str, now_ms: f64) -> Option<String> {
        let Some(location) = crate::app::incoming_location_at(href, &self.host.incoming_links)
        else {
            return Some(format!("launch {href}: URL is outside this app"));
        };
        self.launch_at(&location, now_ms)
    }

    /// The router as a boot at `location` makes it ([`Runner::host_launch`]).
    pub(crate) fn launch_at(&mut self, location: &str, now_ms: f64) -> Option<String> {
        match self.host.host_launch(location, now_ms) {
            Ok(true) => self.after_commit(),
            Ok(false) => Some(format!("launch {location}: no route matches it")),
            Err(error) => Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presenter::PainterChoice;

    const SRC: &str = r##"routes nav
  home "/"
  note "/note/:note"
  notfound

component App
  derive current = top(nav)
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${current.id}` navigationBack="back" navigate=follow width="100%" height="100%" testId="root"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` testId=`route-${e.name}` position="absolute" inset=0 padding=10 background-color="#fff"
          text "- [Note](/note/3) and [out](https://example.com) and [inert](ftp://x)" markup="markdown" testId=`reader-${e.name}` font-size=16
"##;

    /// Where the run linking to `href` paints in `reader`, in window points.
    fn link(p: &mut Presenter<()>, reader: &str, href: &str) -> (f32, f32) {
        p.frame();
        let kernel = p.host.kernel();
        let id = kernel
            .node_by_key(kernel.find_by_test_id(reader)[0])
            .unwrap()
            .id;
        let content = exact_kernel::svg::scene::content_box(kernel, &kernel.node(id).unwrap());
        let rect = p.rect_of(id).unwrap();
        let paragraph = p.paragraph(id).unwrap();
        let (line, baseline) = paragraph
            .layout_runs()
            .zip(paragraph.baselines())
            .next()
            .unwrap();
        let g = line
            .glyphs
            .iter()
            .find(|g| paragraph.runs()[g.run(line.run_base)].href == href)
            .unwrap();
        (
            rect.0 + content.0 + g.x + g.w / 2.0,
            rect.1 + content.1 + baseline - 4.0,
        )
    }

    #[test]
    fn a_markdown_link_to_a_route_navigates_and_one_out_of_the_app_is_logged() {
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(SRC),
            (),
            (400., 300.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        // An inert target paints as words and is no link (`markup::target`).
        assert!(p
            .paragraph_runs_with_href("reader-home")
            .iter()
            .all(|h| h != "ftp://x"));
        let (x, y) = link(&mut p, "reader-home", "/note/3");
        p.press_at(x, y, 10.);
        assert!(
            !p.host.kernel().find_by_test_id("route-note").is_empty(),
            "the route was pushed"
        );
        let (x, y) = link(&mut p, "reader-note", "https://example.com");
        p.press_at(x, y, 20.);
        assert!(
            p.host
                .runner()
                .journal()
                .any(|l| l.contains("openURL https://example.com")),
            "{:?}",
            p.host.runner().journal().collect::<Vec<_>>()
        );
    }

    #[test]
    fn adjacent_inline_links_are_hit_at_their_painted_boundary() {
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(
                r#"component App
  view
    column padding-left=4
      text font-size=16 testId="line"
        text "A" href="/first" testId="first"
        text "B" href="/second" testId="second"
"#,
            ),
            (),
            (200., 100.),
            2.625,
            std::path::PathBuf::new(),
            PainterChoice::Canvas,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let k = p.host.kernel();
        let node = k.node_by_key(k.find_by_test_id("line")[0]).unwrap();
        assert_eq!(node.frame.x, 4.);
        let ids =
            ["first", "second"].map(|name| k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id);
        let paragraph = p.paragraph(node.id).unwrap();
        let line = paragraph.layout_runs().next().unwrap();
        let second = line
            .glyphs
            .iter()
            .find(|g| g.run(line.run_base) == 1)
            .unwrap();
        let x = node.frame.x + second.x;
        let y = paragraph.baselines()[0] - 4.;
        for (dx, id) in [-0.25, 0.25].into_iter().zip(ids) {
            assert_eq!(p.hit(x + dx / 2.625, y), Some(id));
        }
    }

    /// A `display: none` run makes no run, and an image in the text makes one
    /// (LLP 1011.002): a link after either is hit as itself.
    #[test]
    fn links_after_a_hidden_run_and_an_image_are_hit_as_themselves() {
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(
                r#"component App
  view
    column
      text font-size=16 testId="line"
        text "A " href="/first"
        text "gone " href="/hidden" display="none"
        text "B" href="/second" testId="second"
        image "app:/x.png" width=16 height=8
        text "C" href="/third" testId="third"
        text "D" href="/fourth"
"#,
            ),
            (),
            (200., 100.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let k = p.host.kernel();
        let node = k.node_by_key(k.find_by_test_id("line")[0]).unwrap();
        let paragraph = p.paragraph(node.id).unwrap();
        let line = paragraph.layout_runs().next().unwrap();
        let (line_id, y) = (node.id, node.frame.y + paragraph.baselines()[0] - 4.);
        // The image is run 2.
        let links = [(1, "second"), (3, "third")].map(|(run, name)| {
            let g = line.glyphs.iter().find(|g| g.run(line.run_base) == run);
            let g = g.unwrap();
            let id = k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id;
            (name, id, node.frame.x + g.x + g.w / 2.)
        });
        for (name, id, x) in links {
            assert_eq!(p.hit(x, y), Some(id), "{name}");
            assert_eq!(p.run_link(line_id, x, y), Some(format!("/{name}")));
        }
    }

    #[test]
    fn a_url_from_outside_goes_to_the_root_when_it_routes_it() {
        // The compiler supplies a fallback even when the source omits one.
        let mut plan = exact_plan::Plan::decode(&crate::test_plan(SRC)).unwrap();
        plan.routes.retain(|route| !route.notfound);
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &plan.encode(),
            (),
            (400., 300.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        // A scheme's URL as Android's intent data carries it: its location, as a link's.
        assert_eq!(p.open_location("shelf://note/7", 10.), None);
        assert!(!p.host.kernel().find_by_test_id("route-note").is_empty());
        let notes = p.host.kernel().find_by_test_id("route-note").len();
        assert_eq!(p.open_location("/note/8?from=shortcut", 20.), None);
        assert_eq!(
            p.host.kernel().find_by_test_id("route-note").len(),
            notes + 1
        );
        // The agent's `type <root> <url>` delivers a URL as one from outside.
        let kernel = p.host.kernel();
        let root = kernel
            .node_by_key(kernel.find_by_test_id("root")[0])
            .unwrap()
            .id;
        p.type_text(root, "shelf://note/9").unwrap();
        assert_eq!(
            p.host.kernel().find_by_test_id("route-note").len(),
            notes + 2
        );
        // A path no route matches is refused, and nothing moves.
        assert_eq!(
            p.open_location("/elsewhere", 30.).as_deref(),
            Some("open /elsewhere: no route matches it")
        );
        assert_eq!(
            p.host.kernel().find_by_test_id("route-note").len(),
            notes + 2
        );
    }

    #[test]
    fn a_url_from_outside_uses_the_notfound_route() {
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(SRC),
            (),
            (400., 300.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        assert!(!p.host.runner().route_matches("/nope-missing"));
        assert_eq!(
            p.open_location("shelf:///nope-missing?from=link#detail", 10.),
            None
        );
        let change = p.host.router_op().unwrap();
        assert_eq!(change.location(), "/nope-missing?from=link#detail");
        assert_eq!(change.visits.len(), 2);
        assert_eq!(p.host.kernel().find_by_test_id("route-notfound").len(), 1);
        assert_eq!(p.open_location("/note/7", 20.), None);
        assert_eq!(p.host.kernel().find_by_test_id("route-note").len(), 1);
    }

    impl Presenter<()> {
        fn paragraph_runs_with_href(&mut self, reader: &str) -> Vec<String> {
            self.frame();
            let kernel = self.host.kernel();
            let id = kernel
                .node_by_key(kernel.find_by_test_id(reader)[0])
                .unwrap()
                .id;
            let runs = self.paragraph(id).unwrap().runs();
            runs.iter()
                .map(|r| r.href.clone())
                .filter(|h| !h.is_empty())
                .collect()
        }
    }

    #[test]
    fn android_open_url_waits_for_the_intent_and_keeps_declarations_out_of_links() {
        let source = r#"component App
  state status = ""
  action hear(value: string)
    status = status + value
  view
    input id="result" change=hear
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (300., 500.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none());
        p.compat = r#"{"inputs":{"capabilities":{"openUrlSchemes":["demo","unhandled","file","intent"]}}}"#.into();
        p.serve_requests();
        let status = |p: &Presenter<()>| {
            p.host
                .runner()
                .slot("status")
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        };
        let open = |p: &mut Presenter<()>, url: &str| {
            p.open_url(&[
                exact_plan::Value::from(url),
                exact_plan::Value::from("result"),
            ]);
        };
        assert!(
            !p.leave("demo:///links"),
            "an inline link keeps its own policy"
        );
        p.take_requests();
        open(&mut p, "DeMo:///links?from=test");
        let words = p
            .take_requests()
            .expect("the declared scheme reaches Android");
        assert_eq!(words[0], 1);
        let accepted = words[1] as u32;
        open(&mut p, "unhandled://item");
        let missing = p.take_requests().unwrap()[1] as u32;
        assert_ne!(accepted, missing);
        p.requests_reset();
        assert_eq!(status(&p), "");
        assert!(p.answer_request(missing, Some("failed")));
        assert!(p.answer_request(accepted, Some("opened")));
        assert!(!p.answer_request(accepted, Some("opened")));
        assert_eq!(status(&p), "failedopened");
        p.take_requests();
        for url in [
            "unlisted:thing",
            "file:///path",
            "intent:thing",
            "demo:\0bad",
        ] {
            open(&mut p, url);
            assert!(p.take_requests().is_none());
        }
        assert_eq!(status(&p), "failedopenedfailedfailedfailedfailed");
        open(&mut p, "https://example.com");
        let old = p.take_requests().unwrap()[1] as u32;
        p.open_url(&[exact_plan::Value::from("https://example.com/queued")]);
        p.opens_replaced();
        assert!(!p.answer_request(old, Some("opened")));
        let queued = p
            .take_requests()
            .expect("an issued link still opens after reload");
        assert_eq!(queued[0], 1);
        open(&mut p, " app-settings: ");
        assert!(p.take_requests().is_none());

        p.agent = true;
        let before = status(&p);
        open(&mut p, "demo:///links");
        assert_eq!(status(&p), before + "opened");
        assert!(p.take_requests().is_none());
        assert!(p
            .host
            .runner()
            .journal()
            .any(|s| s.contains("openURL demo: journaled under the agent")));
    }

    #[test]
    fn a_refused_open_url_journals_its_scheme_and_none_of_the_url() {
        let source = r#"component App
  view
    text "x"
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (300., 500.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none());
        p.compat = r#"{"inputs":{"capabilities":{"openUrlSchemes":["demo"]}}}"#.into();
        p.serve_requests();
        for url in [
            "unknown:/route?token=private",
            "JavaScript:alert('private')",
            "demo:\0private",
            "/route?token=private",
            "not a url: private",
        ] {
            p.open_url(&[exact_plan::Value::from(url)]);
        }
        assert!(p.take_requests().is_none());
        let refused: Vec<String> = p
            .host
            .runner()
            .journal()
            .filter_map(|l| l.find("openURL refused").map(|at| l[at..].to_owned()))
            .collect();
        let head = |l: &String| l.split(" is not ").next().unwrap_or_default().to_owned();
        assert_eq!(
            refused.iter().map(head).collect::<Vec<_>>(),
            [
                "openURL refused: unknown:",
                "openURL refused: javascript:",
                "openURL refused: demo:",
                "openURL refused: a URL with no scheme",
                "openURL refused: a URL with no scheme",
            ]
        );
        assert!(
            refused.iter().all(|l| !l.contains("private")),
            "{refused:?}"
        );
    }

    #[test]
    fn desktop_links_and_open_url_commands_use_the_registered_handler() {
        use std::{
            cell::{Cell, RefCell},
            rc::Rc,
        };
        let source = r#"component App
  action launch
    openURL("https://example.com/command?x=1&y=2")
  view
    column width=400 height=300
      text "[Open](https://example.com/link)" markup="markdown" testId="reader" font-size=16
      button press=launch testId="launch" height=40
        text "Open a URL"
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (400., 300.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let opened = Rc::new(RefCell::new(Vec::new()));
        let fail = Rc::new(Cell::new(false));
        p.set_url_opener({
            let (opened, fail) = (opened.clone(), fail.clone());
            move |url| {
                opened.borrow_mut().push(url.to_owned());
                if fail.get() {
                    Err("no registered handler".into())
                } else {
                    Ok(())
                }
            }
        });
        let (x, y) = link(&mut p, "reader", "https://example.com/link");
        p.press_at(x, y, 10.);
        let launch = p.host.kernel().find_by_test_id("launch")[0];
        p.tap(p.host.kernel().node_by_key(launch).unwrap().id)
            .unwrap();
        p.run_commands(|| ());
        assert_eq!(
            &*opened.borrow(),
            &[
                "https://example.com/link",
                "https://example.com/command?x=1&y=2",
            ]
        );
        for url in [
            " HTTP://example.com/café ",
            "mailto:hello@example.com",
            "tel:+15555550123",
        ] {
            assert!(p.leave(url));
            assert_eq!(opened.borrow().last().unwrap(), url.trim());
        }
        let before = opened.borrow().len();
        for url in [
            "/route",
            "//example.com",
            "file:///test.exe",
            "javascript:alert(1)",
            "ftp://example.com",
            "https://example.com\0ignored",
        ] {
            assert!(!p.leave(url), "{url:?}");
        }
        p.open_url(&[exact_plan::Value::from("app-settings:")]);
        assert_eq!(opened.borrow().len(), before);
        assert!(p.take_requests().is_none());
        fail.set(true);
        assert!(p.leave("https://example.com/unavailable"));
        assert_eq!(opened.borrow().len(), before + 1);
        assert!(p
            .host
            .runner()
            .journal()
            .any(|line| line.contains("no registered handler")));
    }

    #[test]
    fn a_link_with_both_href_and_press_runs_press_without_following_href() {
        let source = r#"routes nav
  home "/"
  step "/step/:n"
component App
  state taps = 0
  action follow(url: string)
    nav = go(nav, url)
  action count
    taps = taps + 1
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          link href="/step/1" press=count testId="both" height=40
            text "Go to step"
          link href="/step/2" testId="plain" height=40
            text "Plain link"
          text `depth ${depth(nav)} taps ${taps}` testId="status"
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (400., 300.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let status = |p: &Presenter<()>| {
            let k = p.host.kernel();
            let key = k.find_by_test_id("status")[0];
            k.node_by_key(key)
                .unwrap()
                .props
                .str(PropId::Text)
                .unwrap()
                .to_string()
        };
        let node_id = |p: &Presenter<()>, tid: &str| {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id(tid)[0]).unwrap().id
        };
        // Pointer tap on a link with both `href` and `press`: runs `press`, does not follow `href`.
        let both = node_id(&p, "both");
        p.tap(both).unwrap();
        assert_eq!(status(&p), "depth 1 taps 1");
        // Keyboard Enter on the same link: runs `press`, does not follow `href`.
        p.set_focus(Some(both), 10.);
        p.key_down("Enter", 10.);
        assert_eq!(status(&p), "depth 1 taps 2");
        // A link with `href` alone still follows it.
        let plain = node_id(&p, "plain");
        p.tap(plain).unwrap();
        assert_eq!(status(&p), "depth 2 taps 2");
    }

    #[test]
    fn a_link_takes_the_press_without_notifying_ancestors() {
        let plan = crate::test_plan(
            r#"component App
  state outer = 0
  state inner = 0
  state destination = "https://example.com/before-focus"
  action outside
    outer = outer + 1
  action inside
    inner = inner + 1
  action checked(v: bool)
    inner = v ? 1 : 0
  action moved(dx: number, dy: number)
    inner = inner + dx
  action focused
    destination = "https://example.com/focused"
  view
    column
      text "Actions" aria-actions="plain" testId="actions"
      column press=outside -exact-press-opacity=0.5
        link href="https://example.com/plain" id="plain" testId="plain" height=40 -exact-press-opacity=0.5
          text "Plain"
        text press=outside
          text "Inline" href="https://example.com/inline" testId="inline"
        text "[Markdown](https://example.com/markdown)" markup="markdown" press=outside testId="markdown"
        link href="https://example.com/wrapped" height=40
          column press=inside testId="wrapped" height=40 -exact-press-opacity=0.5
            text "Inside"
        column disabled=true
          link href="https://example.com/disabled" testId="disabled" height=40
            text "Disabled"
        link href="https://example.com/checkbox"
          input type="checkbox" change=checked testId="checkbox"
        button "Button" testId="button" height=40
        box pan=moved
          link href=destination focus=focused testId="focused" height=40
"#,
        );
        let mut results = Vec::new();
        for (name, inputs, expected) in [
            (
                "plain",
                &[
                    "tap", "point", "finger", "mouse", "Enter", "access", "custom",
                ][..],
                (true, 0., 0.),
            ),
            (
                "inline",
                &["tap", "point", "finger", "mouse", "Enter"][..],
                (true, 0., 0.),
            ),
            (
                "markdown",
                &["point", "finger", "mouse"][..],
                (true, 0., 0.),
            ),
            (
                "wrapped",
                &["tap", "point", "finger", "mouse"][..],
                (true, 0., 1.),
            ),
            (
                "disabled",
                &["tap", "point", "finger", "mouse", "Enter"][..],
                (false, 0., 0.),
            ),
            ("checkbox", &["mouse"][..], (false, 0., 1.)),
            ("button", &["tap", "point"][..], (false, 1., 0.)),
            ("focused", &["mouse"][..], (true, 0., 0.)),
        ] {
            for &input in inputs {
                let (mut p, error) = Presenter::boot_with_fixture_fonts(
                    &plan,
                    (),
                    (400., 300.),
                    1.,
                    std::path::PathBuf::new(),
                    PainterChoice::Cpu,
                )
                .unwrap();
                assert!(error.is_none(), "{error:?}");
                let node = |p: &Presenter<()>, id| {
                    let k = p.host.kernel();
                    k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id
                };
                let id = node(&p, name);
                let url = format!("https://example.com/{name}");
                let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
                let seen = opened.clone();
                p.set_url_opener(move |url| {
                    seen.borrow_mut().push(url.to_owned());
                    Ok(())
                });
                p.frame();
                let (x, y) = match name {
                    "inline" => p.inline_fragment_boxes(id)[0].1,
                    "markdown" => link(&mut p, name, &url),
                    _ => p.box_of(id).unwrap().center(),
                };
                match input {
                    "tap" => {
                        p.tap(id).unwrap();
                    }
                    "point" => {
                        p.press_at(x, y, 0.);
                    }
                    "finger" | "mouse" => {
                        p.agent_finger(input == "finger");
                        p.pointer_down(x, y, 0.).unwrap();
                        if name == "focused" {
                            assert_ne!(p.focus, Some(id));
                        }
                        p.pointer_up(x, y, 10.).unwrap();
                    }
                    "Enter" => {
                        p.set_focus(Some(id), 0.);
                        p.key_down("Enter", 10.);
                    }
                    "access" | "custom" => {
                        p.reader_access(1.0, false).unwrap();
                        let view = if input == "custom" {
                            node(&p, "actions")
                        } else {
                            id
                        };
                        let access = p
                            .access_told()
                            .iter()
                            .find(|n| n.view == view)
                            .unwrap_or_else(|| {
                                panic!("{name} via {input}: view {view} is not exposed")
                            })
                            .id;
                        assert!(if input == "custom" {
                            p.access_custom_action(access, id, 0.)
                        } else {
                            p.access_act(access, super::super::access::act::CLICK, 0., 0.)
                        });
                    }
                    _ => unreachable!(),
                }
                let opened = opened.borrow();
                let want: &[_] = if expected.0 {
                    std::slice::from_ref(&url)
                } else {
                    &[]
                };
                let run = p.host.runner();
                if opened.as_slice() != want
                    || run.slot("outer") != Some(&exact_plan::Value::Number(expected.1))
                    || run.slot("inner") != Some(&exact_plan::Value::Number(expected.2))
                {
                    results.push(format!(
                        "{name} via {input}: opened {opened:?}, outer {:?}, inner {:?}",
                        run.slot("outer"),
                        run.slot("inner"),
                    ));
                }
            }
        }
        assert!(results.is_empty(), "{}", results.join("\n"));
    }

    #[test]
    fn external_route_policy_restricts_open_launch_and_agent_type_but_allows_in_app_links() {
        let source = r#"routes nav external=none fallback=notifUnknown
  home "/"
  notifItem "/notifications/item/:id" external=link
  notifUnknown "/notifications/unknown" external=link
  transfer "/transfer"
  notfound
component App
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%" testId="root"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          link href="/transfer" testId=`to-transfer-${e.id}` height=40
            text "Transfer"
          text top(nav).url testId=`url-${e.id}`
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (400., 300.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        // Warm external open (push/link/scheme) to disallowed route redirects to fallback.
        assert_eq!(p.open_location("wallet://transfer?amount=500", 10.), None);
        assert_eq!(p.host.router_op().unwrap().url, "/notifications/unknown");
        // Warm external open to allowlisted route succeeds.
        assert_eq!(p.open_location("wallet://notifications/item/7", 20.), None);
        assert_eq!(p.host.router_op().unwrap().url, "/notifications/item/7");
        // Headless-wake launch to unknown path redirects to fallback.
        assert_eq!(p.launch_location("wallet://bogus/path", 30.), None);
        assert_eq!(p.host.router_op().unwrap().url, "/notifications/unknown");
        // Agent `type <root> <url>` uses the same external choke point.
        let k = p.host.kernel();
        let root = k.node_by_key(k.find_by_test_id("root")[0]).unwrap().id;
        p.type_text(root, "/transfer").unwrap();
        assert_eq!(p.host.router_op().unwrap().url, "/notifications/unknown");
        // In-app `link href="/transfer"` click (`follow`) is internal and still reaches `/transfer`.
        let top_id = p.host.router_op().unwrap().top;
        let link_tid = format!("to-transfer-{top_id}");
        let k = p.host.kernel();
        let link_id = k.node_by_key(k.find_by_test_id(&link_tid)[0]).unwrap().id;
        p.tap(link_id).unwrap();
        assert_eq!(p.host.router_op().unwrap().url, "/transfer");

        // Without fallback: warm `open_location` refuses without changing the route.
        let no_fb = r#"routes nav
  home "/"
  secret "/secret" external=none
component App
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          text top(nav).url
"#;
        let (mut p2, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(no_fb),
            (),
            (400., 300.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let refused = p2.open_location("/secret", 10.).expect("refused");
        assert!(refused.contains("route `secret`"), "{refused}");
        assert_eq!(p2.host.router_op().unwrap().url, "/");
    }

    #[test]
    fn wrapped_inline_tap_and_contextmenu_aim_at_a_live_line_fragment() {
        struct NoopSurface;
        impl super::top::SurfacePainter for NoopSurface {
            fn record(
                &mut self,
                _: (f32, f32),
                _: f32,
                _: &mut dyn FnMut(&mut dyn crate::paint::Backend),
            ) -> Vec<u32> {
                Vec::new()
            }
        }

        // #2712: pressable inline text run that wraps from the end of line 1 to the start of line 2,
        // leaving its union bounding-box center outside its glyphs.
        let wrap_tap = r#"component Wraplink
  state opened = false
  action open
    opened = true
  view
    column testId="root" padding=24 gap=16 width=320
      p font-size=14 line-height="18px" margin=0
        text "Add your details in one step by "
        text "entering the long link text here" text-decoration="underline" press=open testId="inlineLink"
        text "."
      text (opened ? "opened" : "closed") testId="result"
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(wrap_tap),
            (),
            (320., 300.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let link = p
            .host
            .kernel()
            .node_by_key(p.host.kernel().find_by_test_id("inlineLink")[0])
            .unwrap()
            .id;
        let frags = p.inline_fragment_boxes(link);
        assert!(
            frags.len() >= 2,
            "expected wrapped link across >=2 lines, got {}",
            frags.len()
        );
        p.tap(link).expect("wrapped inline link tap must succeed");
        let result = p
            .host
            .kernel()
            .node_by_key(p.host.kernel().find_by_test_id("result")[0])
            .unwrap()
            .id;
        assert_eq!(
            p.host
                .kernel()
                .node(result)
                .unwrap()
                .props
                .str(PropId::Text),
            Some("opened")
        );

        // #2692: wrapped inline contextmenu run (both with nested pressable words and standalone
        // contextmenu-only inline text without press handlers) under Android surface-window mode.
        let wrap_ctx = r#"component App
  state held = ""
  state picked = ""
  action hold(id: string)
    held = id
  action pick(word: string)
    picked = word
  view
    column padding=24 gap=12 width=260 testId="root"
      text font-size=19 line-height=1.75
        text contextmenu=hold("s1") testId="sentence"
          for w, i in ["Maya", "used", "to", "give", "up", "on", "books", "after", "a", "few", "pages"] key=i
            text w press=pick(w) testId=`w${i}`
            text " "
        text " Then a friend told her to read for only ten minutes a day."
      text font-size=16 line-height=1.6
        text "Prefix text before a "
        text "standalone wrapped contextmenu inline run" contextmenu=hold("s2") testId="solo"
        text " suffix."
      text held testId="held"
"#;
        let (mut p2, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(wrap_ctx),
            (),
            (300., 500.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p2.serve_windows(Box::new(NoopSurface));
        p2.frame();

        let sentence = p2
            .host
            .kernel()
            .node_by_key(p2.host.kernel().find_by_test_id("sentence")[0])
            .unwrap()
            .id;
        assert!(p2.inline_fragment_boxes(sentence).len() >= 2);
        p2.contextmenu(sentence, None)
            .expect("wrapped sentence contextmenu must succeed");
        let held = p2
            .host
            .kernel()
            .node_by_key(p2.host.kernel().find_by_test_id("held")[0])
            .unwrap()
            .id;
        assert_eq!(
            p2.host.kernel().node(held).unwrap().props.str(PropId::Text),
            Some("s1")
        );

        let solo = p2
            .host
            .kernel()
            .node_by_key(p2.host.kernel().find_by_test_id("solo")[0])
            .unwrap()
            .id;
        assert!(p2.inline_fragment_boxes(solo).len() >= 2);
        p2.contextmenu(solo, None)
            .expect("standalone wrapped contextmenu inline run must succeed");
        assert_eq!(
            p2.host.kernel().node(held).unwrap().props.str(PropId::Text),
            Some("s2")
        );

        // A genuinely covered wrapped inline run is still refused.
        let covered = r##"component Covered
  state opened = false
  action open
    opened = true
  view
    box position="relative" width=260 height=200
      p font-size=14 line-height="18px" margin=0
        text "Add your details in one step by "
        text "entering the long link text here" press=open testId="inlineLink"
        text "."
      box position="absolute" inset=0 background-color="#000"
"##;
        let (mut p3, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(covered),
            (),
            (260., 200.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p3.frame();
        let blocked = p3
            .host
            .kernel()
            .node_by_key(p3.host.kernel().find_by_test_id("inlineLink")[0])
            .unwrap()
            .id;
        let err = p3.tap(blocked).unwrap_err();
        assert!(err.contains("covered or not hit"), "{err}");
    }
}
