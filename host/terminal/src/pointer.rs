//! Pointer events against what the terminal last showed (LLP 1101.002 §0
//! P3): one record of the presented painting — its boxes, its scrollers,
//! the open layer's bounds, and where its first row sits on the screen —
//! answers every click and wheel, in both modes. Inline, the origin is the
//! live region's screen row, learned from the terminal's answer to a
//! cursor-position query; until it is known, a pointer event goes nowhere.

use crate::grid::CellRect;
use crate::host::Host;
use crate::paint::{CellPress, Painted};
use exact_kernel::style::cells::ROW;
use exact_kernel::{PropId, ViewId};
use exact_plan::EventKind;
use exact_runner::DataSource;

/// What a frame presented.
#[derive(Debug, Clone, Default)]
pub struct Presented {
    /// Controls and inline runs with their cells in paint order.
    hits: Vec<(CellPress, CellRect)>,
    /// Scrollers, their visible cells and reach.
    pub scrollers: Vec<(ViewId, CellRect, f32)>,
    /// The open top layer's cells, when one is open.
    pub layer: Option<CellRect>,
    /// The nodes painted with visible cells.
    pub shown: Vec<(ViewId, CellRect)>,
    /// The screen row of the painting's first row.
    pub origin: Option<i32>,
    /// A layer opened or closed since this was presented: what it shows is
    /// not what a press would reach, so none lands until the next frame.
    pub stale: bool,
}

impl<D: DataSource> Host<D> {
    /// Record what was just presented, and where (full screen: row 0).
    pub fn present(&mut self, painted: &Painted, origin: Option<i32>) {
        self.presented = Presented {
            hits: painted.hits.clone(),
            scrollers: painted.scrollers.clone(),
            layer: painted.layer,
            shown: painted.shown.clone(),
            origin: origin.or(self.presented.origin),
            stale: false,
        };
    }

    /// The presented painting's first row is at this screen row.
    pub fn anchor(&mut self, origin: i32) {
        self.presented.origin = Some(origin);
    }

    /// A screen row in the presented painting's rows.
    fn local(&self, y: i32) -> Option<i32> {
        if self.presented.stale {
            return None;
        }
        self.presented.origin.map(|o| y - o)
    }

    /// The run on top, if any, and what takes the press. A styled label
    /// inside a control leaves the press to the control it labels.
    fn press_target(&self, x: i32, y: i32) -> (Option<ViewId>, Option<CellPress>) {
        let mut hits = self
            .presented
            .hits
            .iter()
            .rev()
            .filter_map(|&(hit, rect)| rect.contains(x, y).then_some(hit));
        let top = hits.next();
        let Some(CellPress::Run(run)) = top else {
            return (None, top);
        };
        let node = hits.find_map(|hit| match hit {
            CellPress::Node(id) => Some(id),
            CellPress::Run(_) => None,
        });
        let owns_press = self.handler(run, EventKind::Press).is_some_and(|owner| {
            Some(owner) != node.and_then(|id| self.handler(id, EventKind::Press))
        });
        let target = if !self.input_eligible(run) || self.run_link(run).is_some() || owns_press {
            Some(CellPress::Run(run))
        } else {
            node.map(CellPress::Node)
        };
        (Some(run), target)
    }

    fn press_cell(&mut self, target: CellPress) {
        match target {
            CellPress::Run(id) => {
                self.press_run(id);
            }
            CellPress::Node(id) => self.press(id),
        }
    }

    /// A press on an inline run: the nearest `press` handler or link from it
    /// up through its paragraph takes it, so a link with no `press` of its
    /// own is followed and no `press` above it hears; else the nearest
    /// `press` handler above. Whether anything took it.
    pub fn press_run(&mut self, id: ViewId) -> bool {
        if !self.input_eligible(id) {
            return false;
        }
        if let Some(link) = self.run_link(id) {
            let href = self
                .kernel()
                .node(link)
                .unwrap()
                .props
                .str(PropId::Href)
                .unwrap()
                .to_owned();
            self.follow(&href);
            return true;
        }
        if self.link_for(id).is_some() || self.handler(id, exact_plan::EventKind::Press).is_some() {
            self.press_with(id, false);
            return true;
        }
        false
    }

    fn run_link(&self, id: ViewId) -> Option<ViewId> {
        let kernel = self.kernel();
        let mut at = Some(id);
        while let Some(n) = at.and_then(|a| kernel.node(a)) {
            if (self.runner.handlers_of(n.id)).contains(&exact_plan::EventKind::Press) {
                break;
            }
            if n.props
                .str(PropId::Href)
                .is_some_and(|href| !href.is_empty())
            {
                return Some(n.id);
            }
            if n.node_type != exact_kernel::NodeType::Text {
                break;
            }
            at = n.parent;
        }
        None
    }

    /// Whether `id` is an inline run a click can reach on the screen.
    pub fn is_presented_run(&self, id: ViewId) -> bool {
        self.presented
            .hits
            .iter()
            .any(|&(hit, _)| hit == CellPress::Run(id))
    }

    fn shown_cells(&self, id: ViewId) -> Option<CellRect> {
        self.presented
            .shown
            .iter()
            .find_map(|&(shown, cells)| (shown == id).then_some(cells))
    }

    /// A mouse press at a screen cell. With a layer open, a press anywhere
    /// in its bounds (its title, its padding) is inside it; one outside
    /// closes it only when `closedby="any"`, and presses nothing beneath.
    pub fn click(&mut self, x: i32, y: i32) {
        self.advance_for_input();
        let Some(local) = self.local(y) else { return };
        self.press_point = Some((x, local));
        self.click_at(x, local);
        self.press_point = None;
    }

    /// Driver `tap` chooses a presented cell where a click would reach the node.
    pub fn tap(&mut self, id: ViewId) -> bool {
        if self.presented.stale || !self.input_eligible(id) {
            return false;
        }
        let inline = self.is_presented_run(id);
        let hit = self.shown_hit(id).map(CellPress::Node);
        let cell = |x, y| {
            if self
                .presented
                .layer
                .is_some_and(|layer| !layer.contains(x, y))
            {
                return None;
            }
            let (run, target) = self.press_target(x, y);
            (target == Some(CellPress::Run(id)) || (target == hit && (!inline || run == Some(id))))
                .then_some((x, y, target))
        };
        let in_rect = |rect: CellRect| {
            cell(rect.x + rect.w / 2, rect.y + rect.h / 2).or_else(|| {
                (rect.y..rect.y + rect.h)
                    .find_map(|y| (rect.x..rect.x + rect.w).find_map(|x| cell(x, y)))
            })
        };
        let found = if inline {
            self.presented
                .hits
                .iter()
                .filter(|(hit, _)| *hit == CellPress::Run(id))
                .find_map(|&(_, rect)| in_rect(rect))
        } else {
            self.shown_cells(id).and_then(in_rect)
        };
        let Some((x, y, target)) = found else {
            return false;
        };
        if let Some(target) = target {
            self.press_point = Some((x, y));
            self.press_cell(target);
            self.press_point = None;
        }
        true
    }

    fn click_at(&mut self, x: i32, local: i32) {
        if let Some((top, ..)) = self.layers.last().copied() {
            let inside = self.presented.layer.is_some_and(|r| r.contains(x, local));
            if !inside {
                let any = self
                    .kernel()
                    .node(top)
                    .and_then(|n| n.props.str(PropId::Closedby).map(str::to_string));
                if any.as_deref() == Some("any") {
                    self.dismiss(top);
                }
                return;
            }
        }
        if let (_, Some(target)) = self.press_target(x, local) {
            self.press_cell(target);
        } else if self.layers.is_empty() {
            self.focus(None);
        }
    }

    /// A wheel at a screen cell: the innermost presented scroller under it
    /// moves by rows (with a layer open, only the layer's are presented).
    pub fn wheel(&mut self, x: i32, y: i32, rows: i32) {
        self.advance_for_input();
        let Some(y) = self.local(y) else { return };
        let found = self
            .presented
            .scrollers
            .iter()
            .rev()
            .find(|(_, r, _)| r.contains(x, y))
            .map(|(id, _, reach)| (*id, *reach));
        if let Some((id, reach)) = found {
            self.scroll_by(id, reach, rows);
        }
    }

    /// Page Up or Page Down: the first presented scroller (the outermost;
    /// with a layer open, the layer's) by its own height less a row kept in
    /// view.
    pub fn page(&mut self, down: bool) {
        if let Some((id, r, reach)) = self.presented.scrollers.first().copied() {
            let rows = (r.h - 1).max(1);
            self.scroll_by(id, reach, if down { rows } else { -rows });
        }
    }

    /// The wheel over `id`: the innermost presented scroller that is `id` or
    /// holds it moves by rows. False when none was presented.
    pub fn wheel_on(&mut self, id: ViewId, rows: i32) -> bool {
        let mut at = Some(id);
        while let Some(n) = at {
            let found = self.presented.scrollers.iter().find(|(s, _, _)| *s == n);
            if let Some((s, _, reach)) = found.copied() {
                self.scroll_by(s, reach, rows);
                return true;
            }
            at = self.kernel().node(n).and_then(|n| n.parent);
        }
        false
    }

    /// The first presented scroller (with a layer open, the layer's) by
    /// rows: the arrows, with nothing focused.
    pub fn scroll_rows(&mut self, rows: i32) {
        if let Some((id, _, reach)) = self.presented.scrollers.first().copied() {
            self.scroll_by(id, reach, rows);
        }
    }

    /// The first presented scroller to its top or its end: Home and End.
    pub fn scroll_edge(&mut self, end: bool) {
        if let Some((id, _, reach)) = self.presented.scrollers.first().copied() {
            self.collection_scrolled(id);
            let to = if end { reach } else { 0.0 };
            let from = self.scroll.insert(id, to).unwrap_or(0.0).clamp(0.0, reach);
            if to != from {
                self.collection_moved(id, from);
            }
            self.changed();
            self.settle_collections();
        }
    }

    /// A scroller by `y` pixels, rounded to whole rows and kept within its
    /// reach; a node that does not scroll does not move (the web's
    /// `Element.scrollBy` on an element without overflow).
    pub(crate) fn scroll_node_by(&mut self, id: ViewId, y: f32) {
        let kernel = self.kernel();
        let Some(n) = kernel.node(id) else { return };
        if !Self::is_scroller(&n) {
            return;
        }
        let [bt, _, bb, _] = n.style.border_widths_in(&kernel.env_of(n.id));
        let reach = (n.content.1 - (n.frame.height - bt - bb)).max(0.0);
        self.scroll_by(id, reach, (y / ROW).round() as i32);
    }

    fn scroll_by(&mut self, id: ViewId, reach: f32, rows: i32) {
        self.collection_scrolled(id);
        // Compared within the range the list has now: a stale offset the range no longer
        // holds is clamped, which this request does not move
        let at = self.scroll.entry(id).or_insert(0.0);
        let from = at.clamp(0.0, reach);
        *at = (from + rows as f32 * ROW).clamp(0.0, reach);
        if *at != from {
            self.collection_moved(id, from);
        }
        self.changed();
        self.settle_collections();
    }

    /// Whether `id` has cells in what was presented, and it or the
    /// interactive node it sits in takes a press there: the agent's `tap`
    /// presses only what a person could (never a node scrolled out of, or
    /// hidden in, a pressable box that shows).
    pub fn on_screen(&self, id: ViewId) -> bool {
        if self.is_presented_run(id) {
            return true;
        }
        if self.shown_cells(id).is_none() {
            return false;
        }
        self.shown_hit(id).is_some()
            || self
                .presented
                .scrollers
                .iter()
                .any(|(s, r, _)| *s == id && r.w > 0 && r.h > 0)
    }

    fn shown_hit(&self, id: ViewId) -> Option<ViewId> {
        let kernel = self.kernel();
        let mut at = Some(id);
        while let Some(n) = at {
            if self
                .presented
                .hits
                .iter()
                .any(|(hit, _)| *hit == CellPress::Node(n))
            {
                return Some(n);
            }
            at = kernel.node(n).and_then(|n| n.parent);
        }
        None
    }
}
