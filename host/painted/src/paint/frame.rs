use super::*;

/// One painted frame and the image required by its consumer.
pub struct Frame<P = Arc<Pixmap>> {
    /// Premultiplied RGBA at device scale. A window or geometry paint may omit
    /// its image when its backend does not need to return CPU pixels.
    pub pixmap: P,
    /// Every node's box, in paint order (a later box is above an earlier).
    pub boxes: Vec<PaintedBox>,
}

impl<P> Frame<P> {
    pub(crate) fn map_pixels<Q>(self, map: impl FnOnce(P) -> Q) -> Frame<Q> {
        Frame {
            pixmap: map(self.pixmap),
            boxes: self.boxes,
        }
    }
}

impl Painter {
    /// The longest side a picture's pixels may have: the backend's texture side.
    pub(crate) fn max_image_side(&self) -> u32 {
        self.backend.max_island_side()
    }

    /// The nodes above a picture drawn from its part (`Images::part_ancestors`).
    pub(crate) fn set_part_ancestors(&mut self, ids: Vec<ViewId>) {
        self.rows.part_ancestors.clear();
        self.rows.part_ancestors.extend(ids);
    }

    /// Whether `node`'s poster is no longer painted because its video player
    /// has shown a frame (LLP 1042.001 D5).
    pub(crate) fn poster_hidden(&self, node: &NodeRef<'_>) -> bool {
        node.node_type == NodeType::Video && self.media.framed.contains(&node.key)
    }

    pub(crate) fn recycle_frame(&mut self, pixels: Arc<Pixmap>) {
        if let Ok(pixels) = Arc::try_unwrap(pixels) {
            self.backend.recycle_frame(pixels);
        }
    }

    #[cfg(windows)]
    pub(crate) fn recycle_window_layers(
        &mut self,
        below: Pixmap,
        above: Arc<Pixmap>,
        rows: (u32, u32),
    ) {
        // Damage snapshots contain only the overlay after a split, not a
        // complete CPU picture. A window repaint rebuilds both layers.
        self.damage.pixels = None;
        self.damage.next.clear();
        self.backend
            .recycle_window_layers(below, Arc::try_unwrap(above).ok(), Some(rows));
    }

    #[cfg(windows)]
    pub(crate) fn take_window_underlay(&mut self) -> Option<WindowLayer> {
        self.backend.take_window_underlay()
    }

    #[cfg(windows)]
    pub(crate) fn window_overlay_rows(&self) -> Option<(u32, u32)> {
        self.backend.window_overlay_rows()
    }

    pub(crate) fn replaced(&mut self) {
        self.native_session = native::new_session();
        // A new runner's frames have issued no command; the reader runs what a session's props carry.
        self.media.frames.clear();
        // The new kernel can reuse the old tree's epochs, view IDs and node keys.
        self.paint_epoch = None;
        self.discard_rows();
        self.shared = SharedState::default();
        self.warned.clear();
        self.ripples.clear();
        self.symbol_effects.clear();
        self.zoom.clear();
        self.reader_highlights.clear();
        // A new plan is read again, and the old tree's drawing goes.
        self.window = Default::default();
    }

    /// Locate a target for scrolling before publishing its first frame.
    pub(crate) fn reveal_probe(
        &mut self,
        scene: &Scene<'_>,
        viewport: (f32, f32),
    ) -> Result<Frame<Option<Arc<Pixmap>>>, String> {
        let backend = std::mem::replace(
            &mut self.backend,
            Box::new(layer::Unpainted::<false, false>),
        );
        let rows = std::mem::take(&mut self.rows);
        let frame = self.paint_selected_for(scene, viewport, None, None, FrameTarget::Geometry);
        self.rows = rows;
        self.backend = backend;
        frame
    }

    pub(super) fn paint_selected(
        &mut self,
        scene: &Scene<'_>,
        viewport: (f32, f32),
        skip: Option<exact_kernel::NodeKey>,
        replay: Option<&region::Replay<'_>>,
    ) -> Result<Frame, String> {
        self.paint_selected_for(scene, viewport, skip, replay, FrameTarget::Pixels)
            .map(|frame| frame.map_pixels(|pixels| pixels.expect("capture validated its pixels")))
    }

    pub(crate) fn paint_for(
        &mut self,
        scene: &Scene<'_>,
        viewport: (f32, f32),
        target: FrameTarget,
    ) -> Result<Frame<Option<Arc<Pixmap>>>, String> {
        if target == FrameTarget::Geometry && !self.backend.needs_geometry_paint() {
            let unpainted = layer::Unpainted::boxed(
                self.backend.independent_section_rows(),
                self.backend.supports_layers(),
            );
            let backend = std::mem::replace(&mut self.backend, unpainted);
            let frame = self.paint_selected_for(scene, viewport, None, None, target);
            self.backend = backend;
            return frame;
        }
        self.paint_selected_for(scene, viewport, None, None, target)
    }
}
