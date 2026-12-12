//! Per-shape accessibility elements for interactive SVG children
//! (LLP 1055.000 D17).

use super::super::svg_focus::svg_item_text;
use super::super::svg_hit::svg_overflows;
use super::*;
use exact_kernel::svg::scene::{Item, Kind};

impl<D: DataSource> Presenter<D> {
    /// Emit accessibility nodes for every rendered, visible, interactive SVG
    /// child element inside `svg` in tree order.
    pub(super) fn access_svg_elements(&self, b: &mut Build, svg: &NodeRef<'_>, mut scope: Scope) {
        if !self.svg_has_interactive_descendant(svg.id) {
            return;
        }
        let Some(svg_box) = b.boxes.get(&svg.id).cloned() else {
            return;
        };
        let kernel = self.host.kernel();
        let content = exact_kernel::svg::scene::content_box(kernel, svg);
        if content.2 <= 0.0 || content.3 <= 0.0 {
            return;
        }
        if !svg_overflows(svg) {
            let box_rect = (
                svg_box.rect.0 + scope.shift.0,
                svg_box.rect.1 + scope.shift.1,
                svg_box.rect.2,
                svg_box.rect.3,
            );
            let Some(clipped) = intersect(box_rect, scope.clip) else {
                return;
            };
            scope.clip = clipped;
        }
        let scene = self.hit_scene(svg, content);
        if scene.view.is_none() || scene.over.is_some() {
            return;
        }
        self.access_svg_items(b, &scene.items, &svg_box, content, scope);
    }

    fn access_svg_items(
        &self,
        b: &mut Build,
        items: &[Item],
        svg_box: &PaintedBox,
        content: Rect4,
        scope: Scope,
    ) {
        let kernel = self.host.kernel();
        for (index, item) in items.iter().enumerate() {
            let Some(node) = kernel.node(item.id) else {
                continue;
            };
            if self.access_excluded(&node) {
                continue;
            }
            let mut item_scope = scope;
            item_scope.hash = scope
                .hash
                .map(|hash| fnv(hash, &(index as u32).to_le_bytes()));
            let mut child_scope = item_scope;
            if crate::paint::paints(kernel, node.id, None) && self.svg_element_interactive(&node) {
                if let Some(emitted) =
                    self.access_emit_svg_item(b, &item_scope, &node, item, svg_box, content)
                {
                    child_scope.parent = emitted;
                }
            }
            if item.instance {
                continue;
            }
            match &item.kind {
                Kind::Group(children) | Kind::Viewport { children, .. } => {
                    self.access_svg_items(b, children, svg_box, content, child_scope);
                }
                Kind::Shape(_) | Kind::Text(_) => {}
            }
        }
    }

    fn access_emit_svg_item(
        &self,
        b: &mut Build,
        scope: &Scope,
        node: &NodeRef<'_>,
        item: &Item,
        svg_box: &PaintedBox,
        content: Rect4,
    ) -> Option<i32> {
        let kernel = self.host.kernel();
        if !self.display.allows(kernel, node.id) {
            return None;
        }
        let painted = self.svg_box_from_item(item, svg_box, content)?;
        let rect = (
            painted.rect.0 + scope.shift.0,
            painted.rect.1 + scope.shift.1,
            painted.rect.2,
            painted.rect.3,
        );
        let shows = intersect(rect, scope.clip)?;
        let handlers = self.host.runner().handlers_of(node.id);
        let presses = handlers.contains(&EventKind::Press);
        let role = if presses {
            role::BUTTON
        } else if matches!(item.kind, Kind::Text(_)) {
            role::TEXT
        } else {
            role::GROUP
        };
        let mut flags = scope.live;
        if presses {
            flags |= flag::CLICK;
        }
        if self.focusable(node.id) {
            flags |= flag::FOCUSABLE;
        }
        if scope.disabled {
            flags = (flags | flag::DISABLED) & !flag::CLICK;
        }
        let id = b.unique(match scope.hash {
            Some(hash) => rowed(hash),
            None => (node.id & 0x3fff_ffff) as i32,
        });
        b.out.push(Node {
            id,
            parent: scope.parent,
            view: node.id,
            role,
            flags,
            rect: [shows.0 + b.origin.0, shows.1 + b.origin.1, shows.2, shows.3],
            range: [0.0; 3].into(),
            set: std::mem::take(&mut b.item),
            grid: [0; 4],
            name: svg_item_text(item),
            value: String::new(),
            hint: String::new(),
            role_description: String::new(),
            test_id: access_test_id(node),
            action_owner: node.id,
            actions: Vec::new(),
        });
        Some(id)
    }
}
