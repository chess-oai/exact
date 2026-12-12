//! The portable native display baseline: GPU canvas readback composed by the
//! same painter as Canvas 2D. Device-free agent runs never enter this path.
use super::*;
use std::sync::Arc;
use tiny_skia::{IntSize, Pixmap};

impl<D: DataSource> Presenter<D> {
    /// Clock stops can refresh painted geometry without drawing a GPU frame.
    pub(crate) fn defer_gpu_readback<T>(&mut self, seek: impl FnOnce(&mut Self) -> T) -> T {
        let deferred = std::mem::replace(&mut self.surfaces.defer_readback, true);
        let result = seek(self);
        self.surfaces.defer_readback = deferred;
        // A geometry pass may have cleared the damage. Paint at the landing.
        if !deferred && self.surfaces.has_rendered_canvas() {
            self.repaint();
        }
        result
    }
}

impl Abi {
    /// Raster scale relative to device pixels, defaulting to 1 when an older module lacks the export.
    pub(super) fn render_scale(&self, id: u32) -> f32 {
        let address = *self
            .symbols
            .borrow_mut()
            .entry(b"gpu_render_scale")
            .or_insert_with(|| {
                unsafe { self.library.get::<usize>(b"gpu_render_scale") }.map_or(0, |s| *s)
            });
        let scale = if address == 0 {
            1.0
        } else {
            // SAFETY: gpu/src/native.rs declares `gpu_render_scale(u32) -> f32`.
            unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(u32) -> f32>(address)(id) }
        };
        if scale.is_finite() && scale > 0.0 && scale <= 1.0 {
            scale
        } else {
            1.0
        }
    }
}

impl Surfaces {
    pub(crate) fn has_rendered_canvas(&self) -> bool {
        self.canvases
            .values()
            .any(|c| self.abis.get(&c.artifact).is_some_and(|a| a.rendered))
    }

    /// Whether any readback-composed GPU canvas has not settled to rest or has
    /// pending work (including an asynchronous `SurfaceWaker::wake`). Excludes
    /// the full-window Windows canvas and zero-extent canvases that `pixels` skips.
    pub(crate) fn has_pending_readback(&self, kernel: &exact_kernel::Kernel) -> bool {
        #[cfg(windows)]
        let window_canvas = self.window_canvas();
        #[cfg(not(windows))]
        let window_canvas: Option<u32> = None;
        self.canvases.iter().any(|(&view, c)| {
            window_canvas != Some(view)
                && kernel
                    .node(view)
                    .is_some_and(|n| n.frame.width > 0.0 && n.frame.height > 0.0)
                && self.abis.get(&c.artifact).is_some_and(|a| {
                    a.rendered && (!self.rested_pixels.contains_key(&view) || a.frame_pending(c.id))
                })
        })
    }

    /// Whether any rendered GPU canvas (readback or full-window) wants a frame.
    pub(crate) fn wants_rendered_frame(&self, kernel: &exact_kernel::Kernel) -> bool {
        #[cfg(windows)]
        if let Some(view) = self.window_canvas() {
            if kernel
                .node(view)
                .is_some_and(|n| n.frame.width > 0.0 && n.frame.height > 0.0)
            {
                if let Some(c) = self.canvases.get(&view) {
                    if self
                        .abis
                        .get(&c.artifact)
                        .is_some_and(|a| a.rendered && a.frame_pending(c.id))
                    {
                        return true;
                    }
                }
            }
        }
        self.has_pending_readback(kernel)
    }
    pub(crate) fn pixels<D: DataSource>(
        &mut self,
        host: &mut Host<D>,
        scale: f32,
        mut previous: BTreeMap<u32, crate::canvas2d::CanvasPaint>,
        skip: Option<u32>,
    ) -> BTreeMap<u32, crate::canvas2d::CanvasPaint> {
        let mut result = BTreeMap::new();
        let mut shown = Vec::new();
        for (&view, canvas) in &self.canvases {
            if skip == Some(view) {
                continue;
            }
            let Some(abi) = self.abis.get(&canvas.artifact).filter(|a| a.rendered) else {
                continue;
            };
            let Some(node) = host.kernel().node(view) else {
                continue;
            };
            let (width, height) = (node.frame.width, node.frame.height);
            if width <= 0.0 || height <= 0.0 {
                continue;
            }
            if self.defer_readback {
                if let Some(paint) = previous.remove(&view) {
                    result.insert(view, paint);
                }
                continue;
            }
            let draw_scale = scale * abi.render_scale(canvas.id);
            let extent = (canvas.id, width, height, draw_scale);
            if self.rested_pixels.get(&view) == Some(&extent)
                && previous.contains_key(&view)
                && !abi.frame_dirty(canvas.id, host.now())
                // A readback has no callback of its own to retry an undecided tick.
                && !abi.frame_pending(canvas.id)
            {
                result.insert(view, previous.remove(&view).unwrap());
                continue;
            }
            self.rested_pixels.remove(&view);
            let (w, h) = (
                ((width * draw_scale).round() as u32).max(1),
                ((height * draw_scale).round() as u32).max(1),
            );
            let Some(size) = IntSize::from_wh(w, h) else {
                continue;
            };
            let Some(len) = (w as usize)
                .checked_mul(h as usize)
                .and_then(|n| n.checked_mul(4))
                .filter(|&n| n <= LIMIT)
            else {
                host.log("GPU canvas exceeds native readback limit");
                continue;
            };
            // The previous CPU canvas is no longer being painted. Reuse its
            // allocation only when there are no retained readers.
            let mut bytes = previous
                .remove(&view)
                .and_then(|c| Arc::try_unwrap(c.pixels).ok())
                .filter(|p| p.width() == w && p.height() == h)
                .map(Pixmap::take)
                .unwrap_or_else(|| vec![0; len]);
            let code = unsafe {
                abi.symbol::<unsafe extern "C" fn(u32, f32, f32, f32, f64, *mut u8, usize) -> u32>(
                    b"gpu_readback",
                )(
                    canvas.id,
                    width,
                    height,
                    scale,
                    host.now(),
                    bytes.as_mut_ptr(),
                    bytes.len(),
                )
            };
            if matches!(code, 0 | 2) {
                self.drawn_sizes.insert(view, (width, height));
                if code == 0 {
                    self.rested_pixels.insert(view, extent);
                }
                shown.push(view);
                if let Some(pixels) = Pixmap::from_vec(bytes, size) {
                    result.insert(
                        view,
                        crate::canvas2d::CanvasPaint {
                            pixels: Arc::new(pixels),
                            update: None,
                        },
                    );
                }
            } else {
                host.log(format!(
                    "GPU canvas readback failed ({code}): {}",
                    abi.error().unwrap_or_default()
                ));
            }
        }
        // These pixels are this frame's picture of each canvas: the module
        // counts a complete one presented (`gpu_readback`).
        self.owe_records(shown);
        result
    }

    /// Take `views`' canvases' records now, for the next sync to give the
    /// app: a frame just presented may have made a record's `presented` true
    /// (LLP 1009), and a canvas that wants no further frame would not be
    /// synced again to hear it. A presenter runs another frame while records
    /// are owed ([`Surfaces::owes_records`]).
    pub(crate) fn owe_records(&mut self, views: impl IntoIterator<Item = u32>) {
        for view in views {
            let Some(c) = self.canvases.get(&view) else {
                continue;
            };
            let Some(bytes) = self.abis[&c.artifact].read(b"gpu_published", c.id) else {
                continue;
            };
            if c.owner {
                let record = String::from_utf8_lossy(&bytes).into_owned();
                self.owed.push((c.name.clone(), record));
            }
        }
    }

    /// Records are owed to the app ([`Surfaces::owe_records`]).
    pub(crate) fn owes_records(&self) -> bool {
        !self.owed.is_empty()
    }

    /// Give the app the owed records, first thing in a sync, before a canvas
    /// that went releases its name; whether there were any.
    pub(super) fn forward_owed<D: DataSource>(&mut self, host: &mut Host<D>) -> bool {
        let owed = std::mem::take(&mut self.owed);
        let any = !owed.is_empty();
        for (name, record) in owed {
            self.error = self
                .error
                .take()
                .or(host.surface_record(&name, Some(&record)));
        }
        any
    }
}
