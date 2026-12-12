//! Viewport-relative `translate` and `:active translate` the kernel restated
//! outside a commit (LLP 1001 §1, LLP 1008 §1).
use super::*;
use exact_kernel::StyleId::PressTranslate;

impl<D: DataSource> Host<D> {
    /// Each restated `Translate` into the engine as the view change's target,
    /// and each restated `PressTranslate` into its view's style.
    pub(super) fn restate_translation(&mut self, batch: &mut Batch) {
        let restated = self.runner.kernel_mut().take_restated();
        if restated.is_empty() {
            return;
        }
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        let mut sync = self.runner.kernel().motion_sync_restated(&restated);
        sync.changes
            .retain(|c| self.engine.target(c.node, c.property) != Some(c.value));
        if !sync.changes.is_empty() {
            let first = self.before_first_frame();
            let applied = sync.apply_restated(&mut self.engine, first);
            debug_assert!(applied.is_ok(), "kernel rows are always valid engine input");
            if let Some(motion) = self.turn.motion {
                (motion.commit)(self, &sync);
            }
            for c in &sync.changes {
                if let Some(&view) = self.keys.get(&node_key(c.node)) {
                    self.svg.element(self.runner.kernel(), view);
                }
            }
        }
        for (key, rows) in restated {
            let Some(&view) = self.keys.get(&key).filter(|_| rows.has(PressTranslate)) else {
                continue;
            };
            self.update(view, batch);
            if self.native_protected_id(view) {
                self.native_moved();
            }
        }
        self.emit_paragraphs(batch);
    }
}
