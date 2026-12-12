//! Authored top-layer subtrees, with a scrim only for modal dialogs.
use super::*;
use exact_kernel::NodeKey;
#[derive(Clone)]
pub(crate) struct Picture {
    pub key: NodeKey,
    pub serial: u32,
    pub above_surface: bool,
    pub scrim: Option<[u8; 4]>,
    /// The modal dialog's `::backdrop` filter beneath its scrim (LLP 1035.001 D11).
    pub filter: Option<exact_kernel::style::BackdropFilter>,
    pub offset: (f32, f32),
    pub title: Option<(Rc<Paragraph>, Rect4, crate::text::RunPaint)>,
}
impl Painter {
    pub(super) fn top_layer_split(&self, menu: Option<&control::MenuPaint>) -> Option<(u32, bool)> {
        self.top_surface
            .as_ref()
            .map(|s| (s.order, s.manual))
            .or_else(|| menu.map(|m| (m.serial, false)))
    }
    pub(super) fn paint_alert(&mut self, walk: &mut Walk<'_, '_>) {
        self.paint_alerts(walk, None, false);
    }
    pub(super) fn paint_alerts(
        &mut self,
        walk: &mut Walk<'_, '_>,
        split: Option<(u32, bool)>,
        above: bool,
    ) {
        if self.alerts.is_empty() || (above && split.is_none()) {
            return;
        }
        self.damage.unsupported = true;
        for alert in self.alerts.clone() {
            let is_above = split.is_some_and(|(top, manual_surface)| {
                alert.serial > top && (alert.above_surface || manual_surface)
            });
            if is_above != above {
                continue;
            }
            let Some(node) = walk.scene.kernel.node_by_key(alert.key) else {
                continue;
            };
            let window = Shape::rect((0., 0., self.viewport.0, self.viewport.1));
            if let Some(filter) = &alert.filter {
                self.backend
                    .backdrop_filter(&window, filter, Transform::identity());
            }
            if let Some(scrim) = alert.scrim {
                self.backend.fill(&window, scrim, Transform::identity());
            }
            walk.dialog = Some(node.id);
            // Lifted out of its ancestors, it keeps their scheme.
            let previous = self.dark;
            let prev_field_clip = walk.field_clip.replace((0.0, f64::from(self.viewport.0)));
            self.dark =
                scheme_of(walk.scene.kernel, walk.scene.presented, node.id).unwrap_or(previous);
            self.node(
                walk,
                node.id,
                Transform::identity(),
                (alert.offset.0.into(), alert.offset.1.into()),
                Some((0., 0., self.viewport.0, self.viewport.1)),
            );
            walk.field_clip = prev_field_clip;
            self.dark = previous;
            walk.dialog = None;
        }
    }
    pub(super) fn alert_title(
        &mut self,
        walk: &mut Walk<'_, '_>,
        node: &NodeRef<'_>,
        ts: Transform,
        offset: PaintOffset,
    ) {
        let Some(alert) = self.alerts.iter().find(|a| a.key == node.key).cloned() else {
            return;
        };
        if let Some((paragraph, rect, ink)) = alert.title {
            self.backend.text(
                &mut self.text.borrow_mut(),
                &paragraph,
                &[ink],
                grid::paint_origin((rect.0, rect.1), offset),
                ts,
            );
            walk.text.insert(node.key, paragraph);
        }
    }
}
