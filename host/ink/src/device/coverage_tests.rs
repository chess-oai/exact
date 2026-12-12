//! Compare Ink's coverage with the shader arithmetic on the CPU, and
//! analytic outer shadows with an independent 2D Gaussian integral.

// The shader's literals, as it writes them.
#![allow(clippy::excessive_precision, clippy::approx_constant)]

use super::*;
use crate::instance::{flags, Bindings, Brush, Encoder, Instance, Kind, RoundedClip};

struct Scene {
    name: &'static str,
    size: [u32; 2],
    /// Alpha may differ from the reference by this much (out of 255).
    tolerance: u8,
    instances: Vec<Instance>,
}

const WHITE: [f32; 4] = [1.; 4];

fn rounded(rect: [f32; 4], radii: [f32; 4], xform: [f32; 6]) -> Instance {
    let mut i = Instance::rounded(rect, radii, WHITE);
    i.xform = xform;
    i
}

fn ring(outer: [f32; 4], radii: [f32; 4], inner: [f32; 4], inner_radii: [f32; 4]) -> Instance {
    let mut i = Instance::new(Kind::Ring, Brush::Solid, outer);
    i.radii = radii;
    i.uv = inner;
    i.param = inner_radii;
    i
}

/// An outer `box-shadow` as the Linux adapter emits it: `border` offset by
/// `offset`, grown by `spread`, blurred by `sigma`, excluded inside `border`.
/// `scale` and `translate` place local coordinates on the device.
fn shadow(
    border: [f32; 4],
    radius: f32,
    offset: [f32; 2],
    spread: f32,
    sigma: f32,
    scale: f32,
    translate: [f32; 2],
) -> Instance {
    let [x, y, w, h] = border;
    let shape = [
        x - spread + offset[0],
        y - spread + offset[1],
        w + 2. * spread,
        h + 2. * spread,
    ];
    let reach = 3. * sigma + 1.;
    let mut i = Instance::new(
        Kind::Shadow,
        Brush::Solid,
        [
            shape[0] - reach,
            shape[1] - reach,
            shape[2] + 2. * reach,
            shape[3] + 2. * reach,
        ],
    );
    i.xform = [scale, 0., 0., scale, translate[0], translate[1]];
    i.uv = shape;
    i.radii = [(radius + spread).clamp(0., shape[2].min(shape[3]) / 2.); 4];
    i.param[0] = sigma;
    i.set_clip(
        1,
        RoundedClip {
            rect: [
                x * scale + translate[0],
                y * scale + translate[1],
                w * scale,
                h * scale,
            ],
            radii: [radius * scale; 4],
        },
    )
    .unwrap();
    i
}

const IDENTITY: [f32; 6] = [1., 0., 0., 1., 0., 0.];

fn at(x: f32, y: f32) -> [f32; 6] {
    [1., 0., 0., 1., x, y]
}

fn scenes() -> Vec<Scene> {
    let mut scenes = Vec::new();
    // Each origin moves the early region's edge across pixel centres.
    for (n, o) in [0., 0.3125, 0.5, 0.8125].into_iter().enumerate() {
        scenes.push(Scene {
            name: ["corners-0", "corners-1", "corners-2", "corners-3"][n],
            size: [256, 192],
            tolerance: 1,
            instances: vec![
                rounded([8. + o, 8. + o, 60., 40.], [6.; 4], IDENTITY),
                rounded([80. + o, 8. + o, 40., 40.], [19.97; 4], IDENTITY),
                rounded([130. + o, 8. + o, 40., 40.], [20.; 4], IDENTITY),
                rounded(
                    [180. + o, 8. + o, 60., 50.],
                    [0., 12., 3.5, 24.98],
                    IDENTITY,
                ),
                rounded([8. + o, 70. + o, 7., 7.], [1.; 4], IDENTITY),
                rounded([30. + o, 70. + o, 100., 9.3], [0.; 4], IDENTITY),
                rounded([140. + o, 70. + o, 100., 100.], [0.; 4], IDENTITY),
                rounded([8. + o, 90. + o, 120., 90.], [44.95, 0., 30., 8.], IDENTITY),
            ],
        });
    }
    scenes.push(Scene {
        name: "transforms",
        size: [256, 256],
        tolerance: 1,
        instances: vec![
            rounded([0., 0., 50., 40.], [8.; 4], [2., 0., 0., 2., 10.3, 10.7]),
            rounded(
                [0., 0., 60., 50.],
                [4., 16., 0., 24.9],
                [0.9, 0.2, -0.15, 0.85, 150., 10.],
            ),
            rounded([0., 0., 120., 80.], [30.; 4], [0.5, 0., 0., 0.5, 10., 110.]),
            rounded(
                [0., 0., 40., 30.],
                [6.; 4],
                [1.5, 0., 0., 1.5, 90.25, 110.5],
            ),
            rounded(
                [0., 0., 400., 200.],
                [99.9; 4],
                [0.25, 0., 0., 0.25, 160., 120.],
            ),
            rounded([0., 0., 30., 40.], [3.; 4], [-1., 0., 0., 1., 60., 180.]),
        ],
    });
    // 2^15 is where the coverage early return stops being taken.
    scenes.push(Scene {
        name: "large",
        size: [256, 256],
        tolerance: 1,
        instances: vec![
            rounded([30000.3, 29999.7, 80., 60.], [10.; 4], at(-29990., -29990.)),
            rounded([32700.2, 32700.2, 60., 60.], [12.; 4], at(-32600., -32690.)),
            rounded([32740., 32740., 60., 60.], [12.; 4], at(-32570., -32730.)),
            rounded([100000., 100000., 60., 50.], [8.; 4], at(-99990., -99900.)),
            rounded([-31000., 20000., 70., 50.], [6.; 4], at(31100., -19900.)),
            rounded(
                [30000., 30000., 280., 200.],
                [40.; 4],
                [0.25, 0., 0., 0.25, -7320., -7320.],
            ),
        ],
    });
    scenes.push(Scene {
        name: "rings",
        size: [256, 192],
        tolerance: 1,
        instances: vec![
            ring(
                [10., 10., 80., 60.],
                [12.; 4],
                [13., 13., 74., 54.],
                [9.; 4],
            ),
            ring(
                [100., 10., 80., 80.],
                [40.; 4],
                [120., 30., 40., 40.],
                [20.; 4],
            ),
            ring(
                [190., 10., 60., 40.],
                [0., 10., 4., 16.],
                [191., 11., 58., 38.],
                [0., 9., 3., 15.],
            ),
            ring(
                [10., 100., 100., 60.],
                [8.; 4],
                [11.5, 101.5, 97., 57.],
                [6.5; 4],
            ),
            ring(
                [130., 100., 110., 80.],
                [39.9; 4],
                [150., 120., 70., 40.],
                [19.9; 4],
            ),
        ],
    });
    let mut clipped = Vec::new();
    for (rect, clips) in [
        (
            [0., 0., 128., 192.],
            [
                ([10.5, 10.25, 100., 80.], [12.; 4]),
                ([20., 50., 90., 120.], [0., 30., 8., 44.9375]),
            ],
        ),
        (
            [128., 0., 128., 192.],
            [
                ([-1000., -1000., 3000., 3000.], [16.; 4]),
                ([140., 100., 100., 80.], [39.9375; 4]),
            ],
        ),
        (
            [256., 0., 128., 192.],
            [
                ([-40000., -40000., 80000., 80000.], [8.; 4]),
                ([270., 20., 100., 150.], [0., 0., 49.9375, 3.]),
            ],
        ),
    ] {
        let mut i = rounded(rect, [0.; 4], IDENTITY);
        for (slot, (rect, radii)) in clips.into_iter().enumerate() {
            i.set_clip(slot, RoundedClip { rect, radii }).unwrap();
        }
        clipped.push(i);
    }
    scenes.push(Scene {
        name: "clips",
        size: [384, 192],
        tolerance: 1,
        instances: clipped,
    });
    // A dialog: its shadow, then the box over it.
    scenes.push(Scene {
        name: "dialog",
        size: [384, 320],
        tolerance: 2,
        instances: vec![
            shadow([60., 60., 260., 180.], 12., [0., 8.], 0., 12., 1., [0.; 2]),
            rounded([60., 60., 260., 180.], [12.; 4], IDENTITY),
        ],
    });
    // The same shadows alone, so the excluded border box shows.
    scenes.push(Scene {
        name: "shadows",
        size: [384, 384],
        tolerance: 2,
        instances: vec![
            shadow([60., 60., 260., 180.], 12., [0., 8.], 0., 12., 1., [0.; 2]),
            shadow([20., 270., 80., 60.], 20., [4., 6.], 6., 4., 1., [0.; 2]),
            shadow([130., 270., 90., 70.], 0., [0., 0.], -10., 10., 1., [0.; 2]),
            shadow([250., 270., 60., 60.], 29.9, [2., -3.], 3., 6., 1., [0.; 2]),
        ],
    });
    scenes.push(Scene {
        name: "shadows-hard-and-wide",
        size: [384, 256],
        tolerance: 2,
        instances: vec![
            shadow([20., 20., 120., 90.], 10., [5., 5.], 0., 0., 1., [0.; 2]),
            shadow([230., 60., 50., 40.], 8., [0., 0.], 0., 40., 1., [0.; 2]),
            shadow([20., 150., 80., 40.], 16.5, [0., 4.], 2., 8., 1., [0.; 2]),
        ],
    });
    scenes.push(Scene {
        name: "shadows-scaled-and-far",
        size: [384, 256],
        tolerance: 2,
        instances: vec![
            shadow([10., 10., 80., 60.], 12., [0., 4.], 0., 6., 2., [10.5, 20.]),
            shadow(
                [30000., 30000., 120., 90.],
                14.,
                [0., 6.],
                2.,
                8.,
                1.,
                [-29790., -29960.],
            ),
        ],
    });
    // Hard outer shadows (sigma = 0) isolate `outer_shadow_clip` around its
    // 1 px boundary, large-coordinate fallback (>= 32768), and degenerate clip1.
    let mut boundary_shadows = Vec::new();
    for (n, frac) in [0.0f32, 0.01, 0.49, 0.5, 0.51, 0.99]
        .into_iter()
        .enumerate()
    {
        let mut s = shadow(
            [12. + n as f32 * 60. + frac, 16. + frac, 40., 40.],
            0.,
            [0., 0.],
            8.,
            0.,
            1.,
            [0.; 2],
        );
        s.set_clip(
            1,
            RoundedClip {
                rect: [12. + n as f32 * 60. + frac, 16. + frac, 40., 40.],
                radii: [0., 8., 4., 12.],
            },
        )
        .unwrap();
        boundary_shadows.push(s);
    }
    // `clip1` with |x| >= 32768 must bypass the fast path and match `shape_coverage`.
    let mut far_clip = shadow([10., 80., 120., 60.], 10., [0., 0.], 8., 0., 1., [0.; 2]);
    far_clip
        .set_clip(
            1,
            RoundedClip {
                rect: [-40000., 80., 40120., 60.],
                radii: [8., 12., 6., 4.],
            },
        )
        .unwrap();
    boundary_shadows.push(far_clip);
    // Degenerate zero-width `clip1` has zero coverage everywhere.
    let mut empty_clip = shadow([160., 80., 60., 50.], 8., [0., 0.], 6., 0., 1., [0.; 2]);
    empty_clip
        .set_clip(
            1,
            RoundedClip {
                rect: [180., 80., 0., 50.],
                radii: [4.; 4],
            },
        )
        .unwrap();
    boundary_shadows.push(empty_clip);
    scenes.push(Scene {
        name: "outer-shadow-clip-boundaries",
        size: [384, 160],
        tolerance: 1,
        instances: boundary_shadows,
    });
    scenes
}

/// Analytical signed distance in device pixels matching `ink.wgsl`'s `shape_coverage`.
fn coverage(p: [f32; 2], rect: [f32; 4], radii: [f32; 4], pixel: [f32; 2]) -> f32 {
    let lo = [rect[0], rect[1]];
    let hi = [lo[0] + rect[2], lo[1] + rect[3]];
    let q = [
        (lo[0] - p[0]).max(p[0] - hi[0]),
        (lo[1] - p[1]).max(p[1] - hi[1]),
    ];
    let box_d_px = (q[0] / pixel[0].max(0.00001)).max(q[1] / pixel[1].max(0.00001));
    let corner = |c: [f32; 2], r: f32| {
        let v = [p[0] - c[0], p[1] - c[1]];
        let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
        let grad = if len > 0. {
            [v[0].abs() / len, v[1].abs() / len]
        } else {
            [0.70710678; 2]
        };
        let width = ((grad[0] * pixel[0]).powi(2) + (grad[1] * pixel[1]).powi(2))
            .sqrt()
            .max(0.00001);
        ((len - r) / width).max(box_d_px)
    };
    let d_px = if p[0] < lo[0] + radii[0] && p[1] < lo[1] + radii[0] {
        corner([lo[0] + radii[0], lo[1] + radii[0]], radii[0])
    } else if p[0] > hi[0] - radii[1] && p[1] < lo[1] + radii[1] {
        corner([hi[0] - radii[1], lo[1] + radii[1]], radii[1])
    } else if p[0] > hi[0] - radii[2] && p[1] > hi[1] - radii[2] {
        corner([hi[0] - radii[2], hi[1] - radii[2]], radii[2])
    } else if p[0] < lo[0] + radii[3] && p[1] > hi[1] - radii[3] {
        corner([lo[0] + radii[3], hi[1] - radii[3]], radii[3])
    } else if q[0] > 0. && q[1] > 0. {
        let len = (q[0] * q[0] + q[1] * q[1]).sqrt();
        let grad = if len > 0. {
            [q[0] / len, q[1] / len]
        } else {
            [0.70710678; 2]
        };
        let width = ((grad[0] * pixel[0]).powi(2) + (grad[1] * pixel[1]).powi(2))
            .sqrt()
            .max(0.00001);
        len / width
    } else {
        box_d_px
    };
    if rect[2] > 0. && rect[3] > 0. {
        (0.5 - d_px).clamp(0., 1.)
    } else {
        0.
    }
}

fn normal_cdf(x: f32) -> f32 {
    let a = x.abs() * 0.707106781;
    let t = 1. / (1. + 0.3275911 * a);
    let poly =
        t * (0.2548296 + t * (-0.2844967 + t * (1.4214137 + t * (-1.4531521 + t * 1.0614054))));
    let tail = 0.5 * poly * (-a * a).exp();
    if x >= 0. {
        1. - tail
    } else {
        tail
    }
}

/// The eight-tap shadow integral, evaluated even inside the outer clip.
fn shadow_alpha(p: [f32; 2], rect: [f32; 4], radii: [f32; 4], sigma: f32, pixel: [f32; 2]) -> f32 {
    if sigma <= 0. {
        return coverage(p, rect, radii, pixel);
    }
    let low = p[1] - rect[1] - rect[3];
    let high = p[1] - rect[1];
    let start = (-3. * sigma).clamp(low, high);
    let end = (3. * sigma).clamp(low, high);
    let step = (end - start) / 8.;
    let mut alpha = 0.;
    for i in 0..8 {
        let y = start + (i as f32 + 0.5) * step;
        let line = p[1] - y;
        let top = line - rect[1];
        let bottom = rect[1] + rect[3] - line;
        let left_r = if top < radii[0] { radii[0] } else { radii[3] };
        let right_r = if top < radii[1] { radii[1] } else { radii[2] };
        let dl = (left_r - if top < radii[0] { top } else { bottom }).max(0.);
        let dr = (right_r - if top < radii[1] { top } else { bottom }).max(0.);
        let left = rect[0] + left_r - (left_r * left_r - dl * dl).max(0.).sqrt();
        let right = rect[0] + rect[2] - right_r + (right_r * right_r - dr * dr).max(0.).sqrt();
        let integral = normal_cdf((right - p[0]) / sigma) - normal_cdf((left - p[0]) / sigma);
        alpha += integral * (-0.5 * (y / sigma) * (y / sigma)).exp() * (0.39894228 / sigma) * step;
    }
    alpha.clamp(0., 1.)
}

fn unpack(packed: &[u32]) -> [f32; 4] {
    [
        packed[0] & 65535,
        packed[0] >> 16,
        packed[1] & 65535,
        packed[1] >> 16,
    ]
    .map(|r| r as f32 / 16.)
}

/// One instance's alpha at a device pixel centre, as the shader computes it.
fn reference(i: &Instance, device: [f32; 2]) -> f32 {
    let [a, b, c, d, tx, ty] = i.xform.map(f64::from);
    let det = a * d - b * c;
    let (x, y) = (device[0] as f64 - tx, device[1] as f64 - ty);
    let local = [
        ((d * x - c * y) / det) as f32,
        ((a * y - b * x) / det) as f32,
    ];
    let pixel = [
        ((c.abs() + d.abs()) / det.abs()) as f32,
        ((a.abs() + b.abs()) / det.abs()) as f32,
    ];
    let quad = if i.kind_brush & 65535 <= 1 {
        [
            (c * c + d * d).sqrt() / det.abs(),
            (a * a + b * b).sqrt() / det.abs(),
        ]
    } else {
        [0.; 2]
    };
    let inside = (0..2).all(|n| {
        let p = local[n] as f64;
        p >= i.rect[n] as f64 - quad[n] && p < (i.rect[n] + i.rect[n + 2]) as f64 + quad[n]
    });
    if !inside {
        return 0.;
    }
    let mut alpha = match i.kind_brush & 65535 {
        0 => coverage(local, i.rect, i.radii, pixel),
        1 => (coverage(local, i.rect, i.radii, pixel) - coverage(local, i.uv, i.param, pixel))
            .max(0.),
        2 => shadow_alpha(local, i.uv, i.radii, i.param[0], pixel),
        _ => unreachable!(),
    };
    if i.flags & flags::CLIP0 != 0 {
        alpha *= coverage(device, i.clip0, unpack(&i.clip_radii[..2]), [1.; 2]);
    }
    if i.flags & flags::CLIP1 != 0 {
        let clip = coverage(device, i.clip1, unpack(&i.clip_radii[2..]), [1.; 2]);
        alpha *= if i.kind_brush & 65535 == 2 {
            1. - clip
        } else {
            clip
        };
    }
    alpha.clamp(0., 1.)
}

fn render(d: &mut impl Device, scene: &Scene) -> Vec<u8> {
    let [w, h] = scene.size;
    let target = d.create_target(w, h).unwrap();
    let mut encoder = Encoder::new(w, h);
    for i in &scene.instances {
        encoder.push(*i, Bindings::default()).unwrap();
    }
    d.render(&encoder.finish(), target, Some([0.; 4])).unwrap();
    let pixels = d.readback(target).unwrap();
    d.retire_texture(target).unwrap();
    pixels
}

fn gaussian_cdf(x: f64) -> f64 {
    if x.abs() >= 8. {
        return if x > 0. { 1. } else { 0. };
    }
    // The Taylor series for the integral divided by the density has positive
    // terms for x >= 0, so it stays accurate in the tails without cancellation.
    let z = x.abs();
    let mut term = z;
    let mut sum = term;
    for divisor in (3..=159).step_by(2) {
        term *= z * z / f64::from(divisor);
        sum += term;
        if term <= f64::EPSILON * sum {
            break;
        }
    }
    0.5 + (sum * gaussian_density(z)).copysign(x)
}

fn gaussian_density(x: f64) -> f64 {
    (-0.5 * x * x).exp() / std::f64::consts::TAU.sqrt()
}

fn gaussian_shadow(i: &Instance, p: [f32; 2]) -> f64 {
    let [x, y, w, h] = i.uv.map(f64::from);
    let [scale, _, _, _, tx, ty] = i.xform.map(f64::from);
    let sigma = f64::from(i.param[0]);
    let dx = ((f64::from(p[0]) - tx) / scale - x) / sigma;
    let dy = ((f64::from(p[1]) - ty) / scale - y) / sigma;
    let (w, h) = (w / sigma, h / sigma);
    let mut alpha =
        (gaussian_cdf(dx) - gaussian_cdf(dx - w)) * (gaussian_cdf(dy) - gaussian_cdf(dy - h));

    // Subtract all four missing corners from the exact separable box integral.
    // u = r*t^2 removes the square-root endpoint before Simpson integration.
    for (radius, (x, y)) in
        i.radii
            .into_iter()
            .zip([(dx, dy), (w - dx, dy), (w - dx, h - dy), (dx, h - dy)])
    {
        let r = f64::from(radius) / sigma;
        if r == 0. || x > r + 8. || y > r + 8. || x < -8. || y < -8. {
            continue;
        }
        const STEPS: u32 = 64;
        let mut cutout = 0.;
        for step in 1..=STEPS {
            let t = f64::from(step) / f64::from(STEPS);
            let u = r * t * t;
            let edge = r - t * r * (2. - t * t).sqrt();
            let mass = gaussian_cdf(edge - x) - gaussian_cdf(-x);
            let weight = if step == STEPS {
                1.
            } else if step.is_multiple_of(2) {
                2.
            } else {
                4.
            };
            cutout += weight * mass * gaussian_density(u - y) * (2. * r * t);
        }
        alpha -= cutout / (3. * f64::from(STEPS));
    }
    alpha.clamp(0., 1.)
}

fn gaussian_shadow_scenes() -> [Scene; 8] {
    [
        (
            "photo-card",
            [22.25, 25.625, 736., 160.],
            [16.; 4],
            [0., 4.],
            9.,
            1.,
            [0.; 2],
            [160, 62],
        ),
        (
            "two-sigma-radius",
            [21.125, 22.875, 46., 46.],
            [8.; 4],
            [0.75, 2.25],
            4.,
            1.,
            [0.; 2],
            [92, 94],
        ),
        (
            "minimum-size",
            [21.125, 22.875, 55.5, 55.5],
            [9.; 4],
            [0.75, 2.25],
            5.,
            1.,
            [0.; 2],
            [99, 101],
        ),
        (
            "minimum-size-rebased",
            [21.125, 8214.875, 55.5, 55.5],
            [9.; 4],
            [0.75, 2.25],
            5.,
            1.,
            [0., -8192.],
            [99, 101],
        ),
        (
            "scaled-minimum-sigma",
            [7.125, 8.25, 16., 14.],
            [0.9, 0., 0.5, 0.9],
            [0., 0.75],
            0.5,
            2.,
            [0.25, 0.625],
            [54, 52],
        ),
        (
            "large-local-coordinates",
            [32412.25, 32412.75, 336., 336.],
            [48., 6., 2., 0.],
            [0., 3.],
            32.,
            1.,
            [-32392., -32392.],
            [110, 110],
        ),
        (
            "fractionally-scaled-large-coordinates",
            [-29980.875, 30022.875, 11.875, 11.5009],
            [2., 1., 0., 1.5],
            [0.75, 13.25],
            1.,
            1.0157470703125,
            [30473., -30471.],
            [52, 65],
        ),
        (
            "small-analytic-caster-on-large-target",
            [0., -20., 10.100794, 9.085],
            [1.; 4],
            [0., 20.],
            0.5,
            2.,
            [162., 98.],
            [2048, 2048],
        ),
    ]
    .map(
        |(name, border, radii, offset, sigma, scale, translate, size)| {
            let mut caster = shadow(border, 0., offset, 0., sigma, scale, translate);
            caster.radii = radii;
            let [x, y, w, h] = border;
            caster
                .set_clip(
                    1,
                    RoundedClip {
                        rect: [
                            x * scale + translate[0],
                            y * scale + translate[1],
                            w * scale,
                            h * scale,
                        ],
                        radii: radii.map(|radius| radius * scale),
                    },
                )
                .unwrap();
            Scene {
                name,
                size,
                tolerance: 0,
                instances: vec![caster],
            }
        },
    )
}

fn analytic_shadows_agree_with_gaussian(d: &mut impl Device) {
    let mut errors = Vec::new();
    let mut original = None;
    for scene in gaussian_shadow_scenes() {
        let pixels = render(d, &scene);
        let i = &scene.instances[0];
        let [w, h] = scene.size;
        let [scale, _, _, _, tx, ty] = i.xform;
        let [left, top, width, height] = i.rect;
        let x_start = (left * scale + tx).floor().max(0.) as u32;
        let x_end = (((left + width) * scale + tx).ceil() as u32).min(w);
        let y_start = (top * scale + ty).floor().max(0.) as u32;
        let y_end = (((top + height) * scale + ty).ceil() as u32).min(h);
        let mut worst = (0., 0, 0);
        for y in y_start..y_end {
            for x in x_start..x_end {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let local = [(p[0] - tx) / scale, (p[1] - ty) / scale];
                if (0..2).any(|n| local[n] < i.rect[n] || local[n] >= i.rect[n] + i.rect[n + 2]) {
                    continue;
                }
                let clip = coverage(p, i.clip1, unpack(&i.clip_radii[2..]), [1.; 2]);
                if clip == 1. {
                    continue;
                }
                let expected = gaussian_shadow(i, p) * f64::from(1. - clip) * 255.;
                let actual = pixels[((y * w + x) * 4 + 3) as usize];
                let off = (f64::from(actual) - expected).abs();
                if off > worst.0 {
                    worst = (off, x, y);
                }
            }
        }
        let (off, x, y) = worst;
        // Reading RGBA8 adds at most half a step to the blur's error budget.
        if off > 0.61 + 0.5 {
            errors.push(format!(
                "{}: alpha at ({x}, {y}) is {off:.4}/255 from the 2D Gaussian",
                scene.name
            ));
        }
        match scene.name {
            "minimum-size" => original = Some(pixels),
            "minimum-size-rebased" if original.as_ref() != Some(&pixels) => {
                errors.push("minimum-size: changing the local origin changed the pixels".into());
            }
            _ => {}
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

fn agrees_with_the_shader_arithmetic(d: &mut impl Device) {
    for scene in scenes() {
        let pixels = render(d, &scene);
        let [w, h] = scene.size;
        let mut worst = (0, 0, 0, 0.);
        for y in 0..h {
            for x in 0..w {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let expected = scene.instances.iter().fold(0., |under, i| {
                    let a = reference(i, p);
                    a + (1. - a) * under
                });
                let actual = pixels[((y * w + x) * 4 + 3) as usize];
                let off = actual.abs_diff((expected * 255.).round() as u8);
                if off > worst.0 {
                    worst = (off, x, y, expected);
                }
            }
        }
        let (off, x, y, expected) = worst;
        assert!(
            off <= scene.tolerance,
            "{}: alpha at ({x}, {y}) is {off}/255 from the reference {:.4}",
            scene.name,
            expected * 255.
        );
    }
}

fn sharp_corners_are_symmetric(d: &mut impl Device) {
    let alpha = |pixels: &[u8], w: u32, x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
    // Integer sharp rect: all four corner pixels are fully covered (no bottom-right notch).
    let integer = Scene {
        name: "sharp-integer",
        size: [40, 40],
        tolerance: 0,
        instances: vec![rounded([10., 10., 20., 20.], [0.; 4], IDENTITY)],
    };
    let pixels = render(d, &integer);
    let corners = [(10, 10), (29, 10), (10, 29), (29, 29)].map(|(x, y)| alpha(&pixels, 40, x, y));
    assert_eq!(corners, [255, 255, 255, 255], "integer sharp rect corners");

    // Symmetric fractional sharp rect: all four corners are 0.25 px inside both edges -> 191/255.
    let fractional = Scene {
        name: "sharp-fractional",
        size: [40, 40],
        tolerance: 0,
        instances: vec![rounded([10.25, 10.25, 19.5, 19.5], [0.; 4], IDENTITY)],
    };
    let pixels = render(d, &fractional);
    let corners = [(10, 10), (29, 10), (10, 29), (29, 29)].map(|(x, y)| alpha(&pixels, 40, x, y));
    assert_eq!(
        corners,
        [191, 191, 191, 191],
        "fractional sharp rect corners"
    );

    // Anisotropic scale (sx = 2, sy = 0.5 -> pixel = (0.5, 2.0)): verify continuity across
    // the local inner diagonal q.x == q.y (no jump when q.y nudges past q.x) and 4-corner symmetry.
    // With local [10, 10, 20, 20], device corner centers at (10.5, 5.5) map to local (10.25, 11.0);
    // shifting ty by +0.375 places device (10.5, 5.5) at local (10.25, 10.25) -> q = (-0.25, -0.25),
    // d_px = max(-0.5, -0.125) = -0.125 -> alpha = 0.625 -> 159/255 on both sides of the diagonal.
    for (name, ty, expected) in [
        ("aniso-tie", 0.375_f32, 159_u8),
        ("aniso-below-diag", 0.374_f32, 160_u8),
        ("aniso-above-diag", 0.376_f32, 159_u8),
    ] {
        let aniso = Scene {
            name,
            size: [60, 30],
            tolerance: 1,
            instances: vec![rounded(
                [10., 10., 20., 20.],
                [0.; 4],
                [2., 0., 0., 0.5, -10., ty],
            )],
        };
        let pixels = render(d, &aniso);
        let tl = alpha(&pixels, 60, 10, 5);
        let tr = alpha(&pixels, 60, 49, 5);
        assert_eq!(tl, tr, "{name}: top corners");
        assert!(
            tl.abs_diff(expected) <= 1,
            "{name}: got {tl}/255, expected {expected}/255"
        );
    }

    // Large local coordinates (> 2^18, where +0.01 rounded away in f32): exact integer and partial coverage.
    let large_int = Scene {
        name: "sharp-large-int",
        size: [40, 40],
        tolerance: 0,
        instances: vec![rounded(
            [300_000., 300_000., 20., 20.],
            [0.; 4],
            at(-299_990., -299_990.),
        )],
    };
    let pixels = render(d, &large_int);
    let corners = [(10, 10), (29, 10), (10, 29), (29, 29)].map(|(x, y)| alpha(&pixels, 40, x, y));
    assert_eq!(corners, [255, 255, 255, 255], "large integer corners");

    let large_frac = Scene {
        name: "sharp-large-frac",
        size: [40, 40],
        tolerance: 1,
        instances: vec![rounded(
            [300_000.25, 300_000.25, 19.5, 19.5],
            [0.; 4],
            at(-299_990., -299_990.),
        )],
    };
    let pixels = render(d, &large_frac);
    let corners = [(10, 10), (29, 10), (10, 29), (29, 29)].map(|(x, y)| alpha(&pixels, 40, x, y));
    assert_eq!(corners, [191, 191, 191, 191], "large fractional corners");

    // Tiny half-box circles: continuous across the center (no direction-dependent flicker).
    for (name, shift, expected) in [
        ("tiny-circle-center", 0.0_f32, 255_u8),
        ("tiny-circle-diag-offset", 0.001_f32, 255_u8),
    ] {
        let tiny = Scene {
            name,
            size: [24, 24],
            tolerance: 1,
            instances: vec![rounded(
                [10. + shift, 10. + shift, 1., 1.],
                [0.5; 4],
                IDENTITY,
            )],
        };
        let pixels = render(d, &tiny);
        assert_eq!(alpha(&pixels, 24, 10, 10), expected, "{name} center");
    }

    // Unequal-scale rounded corner join: local [10, 10, 20, 20], r = 1, scale = (0.25, 1) -> pixel = (4, 1).
    // Sampling device (10.5, 10.5) at local x just below and at the arc join x = 11 stays continuous (~191/255).
    let mut join_alphas = Vec::new();
    for (name, tx) in [("aniso-arc-in", 7.752_f32), ("aniso-arc-out", 7.750_f32)] {
        let join = Scene {
            name,
            size: [32, 32],
            tolerance: 1,
            instances: vec![rounded(
                [10., 10., 20., 20.],
                [1.; 4],
                [0.25, 0., 0., 1., tx, -0.25],
            )],
        };
        let pixels = render(d, &join);
        join_alphas.push(alpha(&pixels, 32, 10, 10));
    }
    assert!(
        join_alphas[0].abs_diff(191) <= 1 && join_alphas[1].abs_diff(191) <= 1,
        "anisotropic rounded join jumped: {join_alphas:?}"
    );
}

#[test]
fn wgpu_coverage_and_shadows_agree_with_the_shader_arithmetic() {
    match super::wgpu::Wgpu::new_at_minimum_inter_stage_limit() {
        Ok(mut d) => {
            agrees_with_the_shader_arithmetic(&mut d);
            sharp_corners_are_symmetric(&mut d);
            analytic_shadows_agree_with_gaussian(&mut d);
        }
        Err(Error::NoAdapter(e)) => eprintln!("no GPU here ({e}); ink's pixels are not checked"),
        Err(e) => panic!("ink device: {e}"),
    }
}

#[cfg(exact_ink_metal)]
#[test]
fn metal_coverage_and_shadows_agree_with_the_shader_arithmetic() {
    let mut d = super::metal::Metal::new().unwrap();
    agrees_with_the_shader_arithmetic(&mut d);
    sharp_corners_are_symmetric(&mut d);
    analytic_shadows_agree_with_gaussian(&mut d);
}

#[cfg(windows)]
#[test]
fn d3d11_coverage_and_shadows_agree_with_the_shader_arithmetic() {
    let mut d = super::d3d11::D3d11::new().unwrap();
    agrees_with_the_shader_arithmetic(&mut d);
    sharp_corners_are_symmetric(&mut d);
    analytic_shadows_agree_with_gaussian(&mut d);
}

#[test]
fn fixed_programs_match_general_coverage_scenes_pixel_for_pixel() {
    let mut d = wgpu::Wgpu::new().expect("wgpu device for program parity");
    for scene in scenes().into_iter().chain(gaussian_shadow_scenes()) {
        d.general_only = true;
        let general = render(&mut d, &scene);
        d.general_only = false;
        let specialized = render(&mut d, &scene);
        assert_eq!(general, specialized, "{}", scene.name);
    }
}
