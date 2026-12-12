//! SVG path data and point lists as absolute paths of moves, lines, cubics
//! and closes, read by the parser `clip-path: path()` shares
//! ([`exact_motion::path::parse`]), and a path's length and bounds.
//!
//! @ref LLP 1055 D1

use exact_motion::path as motion_path;
use exact_motion::PathCommand;

/// One absolute path segment, as the shared parser draws it.
pub use exact_motion::path::PathSeg as Seg;

/// An absolute path.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Path(pub Vec<Seg>);

/// Parse `d`. A syntax error ends the path at the last complete segment, as
/// browsers render it.
pub fn parse_d(d: &str) -> Path {
    parse_d_commands(d).0
}

/// `d` as the motion engine moves it (LLP 1055.000 D15): each authored
/// command made absolute, its kind kept, so two paths interpolate exactly
/// when Chrome's do. `None` for data with an error, which does not move.
pub fn parse_d_motion(d: &str) -> Option<exact_motion::PathValue> {
    let (path, _, whole, commands) = parse(d);
    (whole && !path.0.is_empty()).then_some(exact_motion::PathValue(commands))
}

/// [`parse_d`], with where each authored command's segments end: a marker
/// sits at the end of each command, so an arc drawn as several cubics is
/// one vertex (LLP 1055.000 D9).
pub fn parse_d_commands(d: &str) -> (Path, Vec<usize>) {
    let (path, ends, _, _) = parse(d);
    (path, ends)
}

/// `d` with no error in it, or `None`: CSS's `path()` refuses the whole
/// declaration where an SVG `path` renders up to the error.
pub fn parse_d_whole(d: &str) -> Option<Path> {
    let (path, _, whole, _) = parse(d);
    (whole && !path.0.is_empty()).then_some(path)
}

/// The path, its commands' ends, whether every byte of `d` was read, and
/// the commands made absolute ([`exact_motion::path::parse_svg`]).
fn parse(d: &str) -> (Path, Vec<usize>, bool, Vec<PathCommand>) {
    let (segs, ends, whole, commands) = motion_path::parse_svg(d);
    (Path(segs), ends, whole, commands)
}

/// Parse `points`: pairs of numbers; an odd trailing coordinate is dropped,
/// and a syntax error ends the list, as browsers do.
pub fn parse_points(text: &str) -> Vec<(f32, f32)> {
    motion_path::parse_points(text)
}

impl Path {
    /// A polyline, or a closed polygon.
    pub fn polyline(points: &[(f32, f32)], close: bool) -> Path {
        let mut segs = Vec::with_capacity(points.len() + 1);
        for (i, (x, y)) in points.iter().enumerate() {
            segs.push(if i == 0 {
                Seg::Move(*x, *y)
            } else {
                Seg::Line(*x, *y)
            });
        }
        if close && !segs.is_empty() {
            segs.push(Seg::Close);
        }
        Path(segs)
    }

    /// The path's total length (every subpath, closes included), the number
    /// `pathLength` and dashes are measured against.
    pub fn length(&self) -> f64 {
        let (mut total, mut cx, mut cy, mut sx, mut sy) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let dist =
            |ax: f64, ay: f64, bx: f64, by: f64| ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
        for seg in &self.0 {
            match *seg {
                Seg::Move(x, y) => {
                    (cx, cy, sx, sy) = (x as f64, y as f64, x as f64, y as f64);
                }
                Seg::Line(x, y) => {
                    total += dist(cx, cy, x as f64, y as f64);
                    (cx, cy) = (x as f64, y as f64);
                }
                Seg::Cubic(x1, y1, x2, y2, x, y) => {
                    let p = [
                        (cx, cy),
                        (x1 as f64, y1 as f64),
                        (x2 as f64, y2 as f64),
                        (x as f64, y as f64),
                    ];
                    total += cubic_length(p, 0);
                    (cx, cy) = (x as f64, y as f64);
                }
                Seg::Close => {
                    total += dist(cx, cy, sx, sy);
                    (cx, cy) = (sx, sy);
                }
            }
        }
        total
    }

    /// Whether every coordinate in the path is finite.
    pub fn is_finite(&self) -> bool {
        self.0.iter().all(|seg| match *seg {
            Seg::Move(x, y) | Seg::Line(x, y) => x.is_finite() && y.is_finite(),
            Seg::Cubic(x1, y1, x2, y2, x, y) => {
                x1.is_finite()
                    && y1.is_finite()
                    && x2.is_finite()
                    && y2.is_finite()
                    && x.is_finite()
                    && y.is_finite()
            }
            Seg::Close => true,
        })
    }

    /// The exact bounding box of the geometry (SVG 2 §8.10's fill box):
    /// `(x, y, width, height)`, or `None` for an empty path, a non-finite
    /// coordinate, or a span that overflows `f32`. A cubic's extremes are
    /// found where its derivative is zero, not at its control points.
    pub fn bounds(&self) -> Option<(f32, f32, f32, f32)> {
        if !self.is_finite() {
            return None;
        }
        let mut b: Option<(f64, f64, f64, f64)> = None;
        let mut add = |x: f64, y: f64| {
            b = Some(match b {
                None => (x, y, x, y),
                Some((a, c, d, e)) => (a.min(x), c.min(y), d.max(x), e.max(y)),
            });
        };
        let (mut cx, mut cy) = (0.0f64, 0.0f64);
        for seg in &self.0 {
            match *seg {
                Seg::Move(x, y) | Seg::Line(x, y) => {
                    (cx, cy) = (f64::from(x), f64::from(y));
                    add(cx, cy);
                }
                Seg::Cubic(x1, y1, x2, y2, x, y) => {
                    let (x1, y1, x2, y2, x, y) = (
                        f64::from(x1),
                        f64::from(y1),
                        f64::from(x2),
                        f64::from(y2),
                        f64::from(x),
                        f64::from(y),
                    );
                    add(x, y);
                    for t in cubic_extrema(cx, x1, x2, x)
                        .into_iter()
                        .chain(cubic_extrema(cy, y1, y2, y))
                        .flatten()
                    {
                        let at = |a: f64, b: f64, c: f64, d: f64| {
                            let u = 1.0 - t;
                            u * u * u * a
                                + 3.0 * u * u * t * b
                                + 3.0 * u * t * t * c
                                + t * t * t * d
                        };
                        let (ex, ey) = (at(cx, x1, x2, x), at(cy, y1, y2, y));
                        if !ex.is_finite() || !ey.is_finite() {
                            return None;
                        }
                        add(ex, ey);
                    }
                    (cx, cy) = (x, y);
                }
                Seg::Close => {}
            }
        }
        b.and_then(|(x0, y0, x1, y1)| {
            let (x, y, w, h) = (x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32);
            (x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite())
                .then_some((x, y, w, h))
        })
    }

    /// Every point through an affine `[a, b, c, d, e, f]`, computed in `f64`
    /// so cancelling intermediate products stay finite. Returns an empty path
    /// if `m`, an input coordinate, or any transformed coordinate leaves `f32`.
    pub fn transformed(&self, m: [f32; 6]) -> Path {
        if !m.iter().all(|v| v.is_finite()) {
            return Path::default();
        }
        let m = m.map(f64::from);
        let p = |x: f32, y: f32| -> Option<(f32, f32)> {
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
            let (x, y) = (f64::from(x), f64::from(y));
            let nx = (m[0] * x + m[2] * y + m[4]) as f32;
            let ny = (m[1] * x + m[3] * y + m[5]) as f32;
            (nx.is_finite() && ny.is_finite()).then_some((nx, ny))
        };
        let mut out = Vec::with_capacity(self.0.len());
        for seg in &self.0 {
            let next = match *seg {
                Seg::Move(x, y) => {
                    let Some((x, y)) = p(x, y) else {
                        return Path::default();
                    };
                    Seg::Move(x, y)
                }
                Seg::Line(x, y) => {
                    let Some((x, y)) = p(x, y) else {
                        return Path::default();
                    };
                    Seg::Line(x, y)
                }
                Seg::Cubic(a, b, c, d, x, y) => {
                    let (Some((a, b)), Some((c, d)), Some((x, y))) = (p(a, b), p(c, d), p(x, y))
                    else {
                        return Path::default();
                    };
                    Seg::Cubic(a, b, c, d, x, y)
                }
                Seg::Close => Seg::Close,
            };
            out.push(next);
        }
        Path(out)
    }
}

/// The parameters in (0, 1) where one coordinate of a cubic is extreme.
fn cubic_extrema(p0: f64, p1: f64, p2: f64, p3: f64) -> [Option<f64>; 2] {
    // B'(t)/3 = a t² + b t + c
    let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
    let b = 2.0 * (p0 - 2.0 * p1 + p2);
    let c = p1 - p0;
    let inside = |t: f64| (t > 0.0 && t < 1.0).then_some(t);
    if a.abs() < 1e-12 {
        if b.abs() < 1e-12 {
            return [None, None];
        }
        return [inside(-c / b), None];
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return [None, None];
    }
    let r = disc.sqrt();
    [inside((-b + r) / (2.0 * a)), inside((-b - r) / (2.0 * a))]
}

fn cubic_length(p: [(f64, f64); 4], depth: u32) -> f64 {
    let d = |a: (f64, f64), b: (f64, f64)| ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    let chord = d(p[0], p[3]);
    let poly = d(p[0], p[1]) + d(p[1], p[2]) + d(p[2], p[3]);
    if depth >= 16 || poly - chord <= 1e-6 * poly.max(1.0) {
        return (chord + poly) / 2.0;
    }
    let mid = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let ab = mid(p[0], p[1]);
    let bc = mid(p[1], p[2]);
    let cd = mid(p[2], p[3]);
    let abc = mid(ab, bc);
    let bcd = mid(bc, cd);
    let m = mid(abc, bcd);
    cubic_length([p[0], ab, abc, m], depth + 1) + cubic_length([m, bcd, cd, p[3]], depth + 1)
}
