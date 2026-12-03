//! Pixel-aligned square borders need no scan conversion of their empty centre.
use super::*;

impl Raster {
    pub(super) fn fill_square_border(&mut self, part: &BorderFill, dev: Transform) -> bool {
        let Some(((outer, outer_radii), (inner, inner_radii))) = part.ring else {
            return false;
        };
        let clip_bounds = if self.has_active_clip() {
            let Some(rect) = self.pure_rect_clip() else {
                return false;
            };
            [
                rect.left().max(0.0),
                rect.top().max(0.0),
                rect.right().min(self.width as f32),
                rect.bottom().min(self.height as f32),
            ]
        } else {
            [0.0, 0.0, self.width as f32, self.height as f32]
        };
        if part.clip.is_some()
            || part.ring_clip.is_some()
            || outer_radii != [(0., 0.); 4]
            || inner_radii != [(0., 0.); 4]
            || self.width > 8191
            || self.height > 8191
            || !dev.is_finite()
            || dev.kx != 0.
            || dev.ky != 0.
            || dev.sx <= 0.
            || dev.sy <= 0.
        {
            return false;
        }
        let bounds = |(x, y, w, h): Rect4| {
            [
                x * dev.sx + dev.tx,
                y * dev.sy + dev.ty,
                (x + w) * dev.sx + dev.tx,
                (y + h) * dev.sy + dev.ty,
            ]
        };
        let a = bounds(outer);
        let b = bounds(inner);
        if a.iter()
            .chain(b.iter())
            .any(|v| !v.is_finite() || v.abs() > 8191. || v.fract() != 0.)
            || b[0] < a[0]
            || b[1] < a[1]
            || b[2] > a[2]
            || b[3] > a[3]
            || b[0] > b[2]
            || b[1] > b[3]
        {
            return false;
        }
        // Integer shared edges have no partial coverage or overlapping ink.
        if part.color[3] == 0 {
            return true;
        }
        for [left, top, right, bottom] in [
            [a[0], a[1], a[2], b[1]],
            [a[0], b[3], a[2], a[3]],
            [a[0], b[1], b[0], b[3]],
            [b[2], b[1], a[2], b[3]],
        ] {
            let ix0 = left.max(clip_bounds[0]);
            let iy0 = top.max(clip_bounds[1]);
            let ix1 = right.min(clip_bounds[2]);
            let iy1 = bottom.min(clip_bounds[3]);
            if ix0 < ix1 && iy0 < iy1 {
                #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
                self.fill_solid_block(
                    ix0 as usize,
                    iy0 as usize,
                    ix1 as usize,
                    iy1 as usize,
                    part.color,
                );
                #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
                if let Some(rect) = Rect::from_ltrb(ix0, iy0, ix1, iy1) {
                    self.target.draw_rows(|target| {
                        target.fill_rect(rect, &solid(part.color), Transform::identity(), None);
                        iy0 as u32..iy1 as u32
                    });
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::border::border_fills;

    #[test]
    fn square_border_pixels_match_rings_with_alpha_clipping_and_dpi() {
        for scale in [1., 1.25, 1.5, 2.] {
            for widths in [[4.; 4], [0., 0., 4., 0.], [8., 4., 12., 0.], [20.; 4]] {
                for alpha in [0, 83, 255] {
                    for origin in [(-8., -4.), (4., 8.), (32., 24.)] {
                        let shape = Shape::rect((origin.0, origin.1, 40., 40.));
                        for part in border_fills(&shape, widths, [[17, 71, 183, alpha]; 4]) {
                            let mut actual = Raster::new();
                            actual.begin(60., 60., scale);
                            let mut expected = Raster::new();
                            expected.begin(60., 60., scale);
                            let path = tiny_path(&part.region).unwrap();
                            let dev = actual.device(Transform::identity());
                            assert!(actual.fill_square_border(&part, dev));
                            expected.target.pixels().unwrap().fill_path(
                                &path,
                                &solid(part.color),
                                FillRule::EvenOdd,
                                dev,
                                None,
                            );
                            assert_eq!(
                                actual.finish().unwrap().data(),
                                expected.finish().unwrap().data(),
                                "scale={scale} widths={widths:?} origin={origin:?} alpha={alpha}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn square_border_under_integer_rect_clip_matches_path_painting() {
        for scale in [1., 1.5, 2.] {
            for alpha in [0, 83, 255] {
                let shape = Shape::rect((4., 4., 40., 40.));
                let clip = Shape::rect((10., 8., 24., 30.));
                for part in border_fills(&shape, [6., 4., 8., 6.], [[24, 92, 177, alpha]; 4]) {
                    let mut actual = Raster::new();
                    actual.begin(60., 60., scale);
                    actual.push_clip(&clip, Transform::identity());
                    let dev = actual.device(Transform::identity());
                    assert!(actual.fill_square_border(&part, dev));
                    let mut expected = Raster::new();
                    expected.begin(60., 60., scale);
                    let clip_path = rounded_rect(&clip).unwrap();
                    let mut mask = Mask::new(expected.width, expected.height).unwrap();
                    mask.fill_path(&clip_path, FillRule::Winding, true, dev);
                    let path = tiny_path(&part.region).unwrap();
                    expected.target.pixels().unwrap().fill_path(
                        &path,
                        &solid(part.color),
                        FillRule::EvenOdd,
                        dev,
                        Some(&mask),
                    );
                    assert_eq!(
                        actual.finish().unwrap().data(),
                        expected.finish().unwrap().data(),
                        "scale={scale} alpha={alpha}"
                    );
                }
            }
        }
    }

    #[test]
    fn square_border_under_viewport_clip_inside_lazy_shape_keeps_corners() {
        let mut actual = Raster::new();
        actual.begin(100., 100., 1.);
        // Prime first_clip_used so the rounded parent uses a lazy Shape clip.
        actual.push_clip(&Shape::rect((0., 0., 50., 50.)), Transform::identity());
        actual.pop_clip();
        let rounded = Shape::new((-4., -4., 108., 108.), [6.; 4]);
        let viewport = Shape::rect((0., 0., 100., 100.));
        actual.push_clip(&rounded, Transform::identity());
        actual.push_clip(&viewport, Transform::identity());
        let shape = Shape::rect((0., 0., 100., 100.));
        let part = border_fills(&shape, [2.; 4], [[20, 140, 220, 255]; 4]).remove(0);
        let dev = actual.device(Transform::identity());
        assert!(actual.fill_square_border(&part, dev));

        let mut expected = Raster::new();
        expected.begin(100., 100., 1.);
        let path = tiny_path(&part.region).unwrap();
        expected.target.pixels().unwrap().fill_path(
            &path,
            &solid(part.color),
            FillRule::EvenOdd,
            dev,
            None,
        );
        assert_eq!(
            actual.finish().unwrap().data(),
            expected.finish().unwrap().data(),
        );
    }

    #[test]
    fn fractional_curved_transformed_and_clipped_borders_keep_path_painting() {
        for case in 0..5 {
            let mut r = Raster::new();
            r.begin(60., 60., 1.);
            let mut shape = Shape::rect((4., 4., 40., 40.));
            let mut dev = Transform::identity();
            match case {
                0 => shape.rect.0 += 0.25,
                1 => shape.radii = [(4., 4.); 4],
                2 => dev = Transform::from_rotate(15.),
                3 => r.push_clip(&Shape::new((0., 0., 10., 10.), [3.; 4]), dev),
                _ => dev = Transform::from_scale(-1., 1.),
            }
            let part = border_fills(&shape, [2.; 4], [[10, 20, 30, 255]; 4]).remove(0);
            assert!(!r.fill_square_border(&part, dev));
        }
    }
}
