//! The natural sizes a host reports for the views it draws: a loaded image, a symbol, a native control.
use super::*;

impl<D: DataSource> Host<D> {
    /// An image loaded: its intrinsic size, in points (`None` when it failed
    /// or was cleared). Lays out again; the batch carries the frames that
    /// moved — the image's, and everything its size pushed. A removed view or
    /// a size the kernel has already lays out only what is owed (`inert_layout`).
    pub fn set_intrinsic(&mut self, view: ViewId, size: Option<(f32, f32)>) -> String {
        self.presence.unauthored = true;
        let mut batch = Batch::new();
        if self.runner.kernel().view_was_removed(view) {
            let error = self.inert_layout(&mut batch, false).err();
            return self.finish(batch, error);
        }
        batch.controls = self.option_part(view);
        let error = match self.runner.kernel_mut().set_intrinsic_size(view, size) {
            Ok(true) => {
                // A size the kernel had already moves no height target
                self.height_targets_dirty = true;
                self.layout_resized(view, &mut batch).err()
            }
            Ok(false) => self.inert_layout(&mut batch, false).err(),
            Err(e) => Some(format!("intrinsic: {e:?}")),
        };
        self.finish(batch, error)
    }

    /// Apply several intrinsic sizes under one layout, skipping views the
    /// kernel has removed. A refusal for a remaining entry leaves the other
    /// sizes set and becomes the batch's error. With no size change, lay out
    /// what is owed (`inert_layout`).
    pub fn set_intrinsics(&mut self, sizes: &[(ViewId, Option<(f32, f32)>)]) -> String {
        self.presence.unauthored = true;
        let mut batch = Batch::new();
        let mut error = None;
        let mut owed = false;
        for &(view, size) in sizes {
            if self.runner.kernel().view_was_removed(view) {
                continue;
            }
            batch.controls |= self.option_part(view);
            match self.runner.kernel_mut().set_intrinsic_size(view, size) {
                Ok(changed) => owed |= changed,
                Err(e) => drop(error.get_or_insert(format!("intrinsic: {e:?}"))),
            }
            self.inline_image_resized(view, &mut batch);
        }
        self.height_targets_dirty |= owed;
        let laid = if owed {
            self.layout(&mut batch)
        } else {
            self.inert_layout(&mut batch, false)
        };
        if let Err(e) = laid {
            error.get_or_insert(e);
        }
        self.finish(batch, error)
    }
}
