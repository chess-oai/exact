//! The `animation` row's bytes (grammar: `schema.json` `_animations`).
//!
//! @ref LLP 1055 D5 — each entry travels with its resolved keyframes, so a
//! decoded row is complete without the plan.
//! @ref LLP 1003.003 D4, LLP 1055.000 D5 — list-valued keyframes (`clip-path`,
//! tag 31; `transform`, tag 32) travel as bounds-checked typed binary payloads
//! alongside the 4-float values.

use super::codec::{Reader, Writer};
use crate::error::DecodeError;
use exact_motion::animation::{Keyframe, ListValue};
use exact_motion::{
    Animation, Animations, ClipLength, ClipRadius, ClipValue, Direction, FillMode, Keyframes,
    PathCommand, PathValue, Property, TimingFunction, TransformFn, TransformValue, Value,
    MAX_ANIMATIONS, MAX_KEYFRAMES, MAX_PATH_COMMANDS, MAX_POLYGON_POINTS, MAX_TRANSFORM_FUNCTIONS,
    MAX_VALUES,
};

const CLIP_TAG: u8 = Property::ClipPath as u8;
const TRANSFORM_TAG: u8 = Property::Transform as u8;

const TRANSFORM_KIND_MATRIX: u8 = 0;
const TRANSFORM_KIND_TRANSLATE: u8 = 1;
const TRANSFORM_KIND_SCALE: u8 = 2;
const TRANSFORM_KIND_ROTATE: u8 = 3;
const TRANSFORM_KIND_SKEW_X: u8 = 4;
const TRANSFORM_KIND_SKEW_Y: u8 = 5;
const TRANSFORM_KIND_SKEW: u8 = 6;

const CLIP_KIND_NONE: u8 = 0;
const CLIP_KIND_PATH: u8 = 1;
const CLIP_KIND_POLYGON: u8 = 2;
const CLIP_KIND_INSET: u8 = 3;
const CLIP_KIND_CIRCLE: u8 = 4;
const CLIP_KIND_ELLIPSE: u8 = 5;

const RADIUS_CLOSEST: u8 = 0;
const RADIUS_FARTHEST: u8 = 1;
const RADIUS_LENGTH: u8 = 2;

impl Reader<'_> {
    fn clip_bool(&mut self) -> Result<bool, DecodeError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(DecodeError::BadAnimation),
        }
    }

    fn clip_length(&mut self) -> Result<ClipLength, DecodeError> {
        let px = f64::from(self.f32()?);
        let pct = f64::from(self.f32()?);
        if !px.is_finite() || !pct.is_finite() {
            return Err(DecodeError::BadAnimation);
        }
        Ok(ClipLength {
            px: if px == 0.0 { 0.0 } else { px },
            pct: if pct == 0.0 { 0.0 } else { pct },
        })
    }

    fn clip_radius(&mut self) -> Result<ClipRadius, DecodeError> {
        match self.u8()? {
            RADIUS_CLOSEST => Ok(ClipRadius::Closest),
            RADIUS_FARTHEST => Ok(ClipRadius::Farthest),
            RADIUS_LENGTH => Ok(ClipRadius::Length(self.clip_length()?)),
            _ => Err(DecodeError::BadAnimation),
        }
    }

    fn clip_value(&mut self) -> Result<ClipValue, DecodeError> {
        match self.u8()? {
            CLIP_KIND_NONE => Ok(ClipValue::None),
            CLIP_KIND_PATH => {
                let even_odd = self.clip_bool()?;
                let len = usize::from(self.u16()?);
                if len == 0 || len > MAX_PATH_COMMANDS {
                    return Err(DecodeError::BadAnimation);
                }
                let mut cmds = Vec::with_capacity(len);
                for _ in 0..len {
                    let verb = self.u8()?;
                    let arity = exact_motion::path::arity(verb).ok_or(DecodeError::BadAnimation)?;
                    let mut args = [0.0f64; 7];
                    for (i, slot) in args.iter_mut().take(arity).enumerate() {
                        if verb == b'A' && (i == 3 || i == 4) {
                            *slot = if self.clip_bool()? { 1.0 } else { 0.0 };
                        } else {
                            let v = f64::from(self.f32()?);
                            if !v.is_finite() {
                                return Err(DecodeError::BadAnimation);
                            }
                            *slot = v;
                        }
                    }
                    cmds.push(PathCommand { verb, args });
                }
                Ok(ClipValue::Path {
                    even_odd,
                    path: PathValue(cmds),
                })
            }
            CLIP_KIND_POLYGON => {
                let even_odd = self.clip_bool()?;
                let len = usize::from(self.u16()?);
                if len == 0 || len > MAX_POLYGON_POINTS {
                    return Err(DecodeError::BadAnimation);
                }
                let mut points = Vec::with_capacity(len);
                for _ in 0..len {
                    points.push([self.clip_length()?, self.clip_length()?]);
                }
                Ok(ClipValue::Polygon { even_odd, points })
            }
            CLIP_KIND_INSET => {
                let mut edges = [ClipLength::ZERO; 4];
                let mut rx = [ClipLength::ZERO; 4];
                let mut ry = [ClipLength::ZERO; 4];
                for slot in &mut edges {
                    *slot = self.clip_length()?;
                }
                for slot in &mut rx {
                    *slot = self.clip_length()?;
                }
                for slot in &mut ry {
                    *slot = self.clip_length()?;
                }
                Ok(ClipValue::Inset { edges, rx, ry })
            }
            CLIP_KIND_CIRCLE => {
                let center = [self.clip_length()?, self.clip_length()?];
                let radius = self.clip_radius()?;
                Ok(ClipValue::Circle { center, radius })
            }
            CLIP_KIND_ELLIPSE => {
                let center = [self.clip_length()?, self.clip_length()?];
                let radii = [self.clip_radius()?, self.clip_radius()?];
                Ok(ClipValue::Ellipse { center, radii })
            }
            _ => Err(DecodeError::BadAnimation),
        }
    }

    fn finite_f64(&mut self) -> Result<f64, DecodeError> {
        let v = f64::from(self.f32()?);
        if !v.is_finite() {
            return Err(DecodeError::BadAnimation);
        }
        Ok(if v == 0.0 { 0.0 } else { v })
    }

    fn transform_value(&mut self) -> Result<TransformValue, DecodeError> {
        let len = usize::from(self.u8()?);
        if len > MAX_TRANSFORM_FUNCTIONS {
            return Err(DecodeError::BadAnimation);
        }
        let mut fns = Vec::with_capacity(len);
        for _ in 0..len {
            let f = match self.u8()? {
                TRANSFORM_KIND_MATRIX => TransformFn::Matrix([
                    self.finite_f64()?,
                    self.finite_f64()?,
                    self.finite_f64()?,
                    self.finite_f64()?,
                    self.finite_f64()?,
                    self.finite_f64()?,
                ]),
                TRANSFORM_KIND_TRANSLATE => {
                    TransformFn::Translate(self.finite_f64()?, self.finite_f64()?)
                }
                TRANSFORM_KIND_SCALE => TransformFn::Scale(self.finite_f64()?, self.finite_f64()?),
                TRANSFORM_KIND_ROTATE => TransformFn::Rotate(self.finite_f64()?),
                TRANSFORM_KIND_SKEW_X => TransformFn::SkewX(self.finite_f64()?),
                TRANSFORM_KIND_SKEW_Y => TransformFn::SkewY(self.finite_f64()?),
                TRANSFORM_KIND_SKEW => TransformFn::Skew(self.finite_f64()?, self.finite_f64()?),
                _ => return Err(DecodeError::BadAnimation),
            };
            fns.push(f);
        }
        Ok(TransformValue(fns))
    }

    /// Read an `animation` row and validate it as the sampler will.
    #[inline(never)]
    pub fn animations(&mut self) -> Result<Animations, DecodeError> {
        let count = self.u8()? as usize;
        if count > MAX_ANIMATIONS {
            return Err(DecodeError::BadAnimation);
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let name = self.string()?.to_string();
            let duration = self.f32()? as f64;
            let delay = self.f32()? as f64;
            let TimingFunction::Easing(easing) = self.timing_function()? else {
                return Err(DecodeError::BadAnimation);
            };
            let iterations = self.f32()? as f64;
            let direction = Direction::from_wire(self.u8()?).ok_or(DecodeError::BadAnimation)?;
            let fill = FillMode::from_wire(self.u8()?).ok_or(DecodeError::BadAnimation)?;
            let paused = self.u8()? != 0;
            let frames = self.u8()? as usize;
            if frames > MAX_KEYFRAMES {
                return Err(DecodeError::BadAnimation);
            }
            let mut keyframes = Vec::with_capacity(frames);
            for _ in 0..frames {
                let offset = self.f32()? as f64;
                let easing = match self.u8()? {
                    0 => None,
                    1 => match self.timing_function()? {
                        TimingFunction::Easing(e) => Some(e),
                        TimingFunction::Spring(_) => return Err(DecodeError::BadAnimation),
                    },
                    _ => return Err(DecodeError::BadAnimation),
                };
                let n = self.u8()? as usize;
                if n > MAX_VALUES {
                    return Err(DecodeError::BadAnimation);
                }
                let mut values = Vec::with_capacity(n);
                let mut dark = Vec::new();
                let mut lists = Vec::new();
                for _ in 0..n {
                    let tag = self.u8()?;
                    if tag == CLIP_TAG {
                        lists.push(ListValue::Clip(self.clip_value()?));
                        continue;
                    }
                    if tag == TRANSFORM_TAG {
                        lists.push(ListValue::Transform(self.transform_value()?));
                        continue;
                    }
                    let p = Property::from_wire(tag).ok_or(DecodeError::BadAnimation)?;
                    // Each value carries its property's components: one, two for scale,
                    // four for `translate` (lengths, then percentages),
                    // four for a colour.
                    let mut c = [0.0f64; 4];
                    for slot in c.iter_mut().take(p.components()) {
                        *slot = self.f32()? as f64;
                    }
                    values.push((p, Value::four(c[0], c[1], c[2], c[3])));
                    // A colour then says whether a `light-dark()` pair's dark
                    // value follows (LLP 1062 D9).
                    if p.is_color() {
                        match self.u8()? {
                            0 => {}
                            1 => {
                                let mut d = [0.0f64; 4];
                                for slot in &mut d {
                                    *slot = self.f32()? as f64;
                                }
                                dark.push((p, Value::four(d[0], d[1], d[2], d[3])));
                            }
                            _ => return Err(DecodeError::BadAnimation),
                        }
                    }
                }
                keyframes.push(Keyframe {
                    offset,
                    easing,
                    values,
                    dark,
                    lists,
                });
            }
            out.push(Animation {
                name,
                duration,
                delay,
                easing,
                iterations,
                direction,
                fill,
                paused,
                keyframes: Keyframes(keyframes.into()),
            });
        }
        let animations = Animations(out);
        animations
            .validate_linked()
            .map_err(DecodeError::InvalidAnimation)?;
        Ok(animations)
    }
}

impl Writer {
    fn clip_length(&mut self, l: ClipLength) {
        self.f32(l.px as f32);
        self.f32(l.pct as f32);
    }

    fn clip_radius(&mut self, r: ClipRadius) {
        match r {
            ClipRadius::Closest => self.u8(RADIUS_CLOSEST),
            ClipRadius::Farthest => self.u8(RADIUS_FARTHEST),
            ClipRadius::Length(l) => {
                self.u8(RADIUS_LENGTH);
                self.clip_length(l);
            }
        }
    }

    fn clip_value(&mut self, clip: &ClipValue) {
        match clip {
            ClipValue::None => self.u8(CLIP_KIND_NONE),
            ClipValue::Path { even_odd, path } => {
                debug_assert!(!path.0.is_empty() && path.0.len() <= MAX_PATH_COMMANDS);
                self.u8(CLIP_KIND_PATH);
                self.u8(u8::from(*even_odd));
                self.u16(path.0.len() as u16);
                for c in &path.0 {
                    self.u8(c.verb);
                    let arity = exact_motion::path::arity(c.verb).unwrap_or(0);
                    for (i, &a) in c.args[..arity].iter().enumerate() {
                        if c.verb == b'A' && (i == 3 || i == 4) {
                            self.u8(u8::from(a != 0.0));
                        } else {
                            self.f32(a as f32);
                        }
                    }
                }
            }
            ClipValue::Polygon { even_odd, points } => {
                debug_assert!(!points.is_empty() && points.len() <= MAX_POLYGON_POINTS);
                self.u8(CLIP_KIND_POLYGON);
                self.u8(u8::from(*even_odd));
                self.u16(points.len() as u16);
                for p in points {
                    self.clip_length(p[0]);
                    self.clip_length(p[1]);
                }
            }
            ClipValue::Inset { edges, rx, ry } => {
                self.u8(CLIP_KIND_INSET);
                for &l in edges.iter().chain(rx).chain(ry) {
                    self.clip_length(l);
                }
            }
            ClipValue::Circle { center, radius } => {
                self.u8(CLIP_KIND_CIRCLE);
                self.clip_length(center[0]);
                self.clip_length(center[1]);
                self.clip_radius(*radius);
            }
            ClipValue::Ellipse { center, radii } => {
                self.u8(CLIP_KIND_ELLIPSE);
                self.clip_length(center[0]);
                self.clip_length(center[1]);
                self.clip_radius(radii[0]);
                self.clip_radius(radii[1]);
            }
        }
    }

    fn transform_value(&mut self, value: &TransformValue) {
        debug_assert!(value.0.len() <= MAX_TRANSFORM_FUNCTIONS);
        self.u8(value.0.len() as u8);
        for f in &value.0 {
            match *f {
                TransformFn::Matrix(m) => {
                    self.u8(TRANSFORM_KIND_MATRIX);
                    for v in m {
                        self.f32(v as f32);
                    }
                }
                TransformFn::Translate(x, y) => {
                    self.u8(TRANSFORM_KIND_TRANSLATE);
                    self.f32(x as f32);
                    self.f32(y as f32);
                }
                TransformFn::Scale(x, y) => {
                    self.u8(TRANSFORM_KIND_SCALE);
                    self.f32(x as f32);
                    self.f32(y as f32);
                }
                TransformFn::Rotate(deg) => {
                    self.u8(TRANSFORM_KIND_ROTATE);
                    self.f32(deg as f32);
                }
                TransformFn::SkewX(deg) => {
                    self.u8(TRANSFORM_KIND_SKEW_X);
                    self.f32(deg as f32);
                }
                TransformFn::SkewY(deg) => {
                    self.u8(TRANSFORM_KIND_SKEW_Y);
                    self.f32(deg as f32);
                }
                TransformFn::Skew(ax, ay) => {
                    self.u8(TRANSFORM_KIND_SKEW);
                    self.f32(ax as f32);
                    self.f32(ay as f32);
                }
            }
        }
    }

    /// Append an `animation` row.
    #[inline(never)]
    pub fn animations(&mut self, a: &Animations) {
        debug_assert!(a.0.len() <= MAX_ANIMATIONS);
        self.u8(a.0.len() as u8);
        for entry in &a.0 {
            self.string(&entry.name);
            self.f32(entry.duration as f32);
            self.f32(entry.delay as f32);
            self.timing_function(&TimingFunction::Easing(entry.easing.clone()));
            self.f32(entry.iterations as f32);
            self.u8(entry.direction as u8);
            self.u8(entry.fill as u8);
            self.u8(entry.paused as u8);
            self.u8(entry.keyframes.0.len() as u8);
            for frame in entry.keyframes.0.iter() {
                self.f32(frame.offset as f32);
                match &frame.easing {
                    None => self.u8(0),
                    Some(e) => {
                        self.u8(1);
                        self.timing_function(&TimingFunction::Easing(e.clone()));
                    }
                }
                let total = frame.values.len() + frame.lists.len();
                debug_assert!(total <= MAX_VALUES);
                self.u8(total as u8);
                for (p, v) in &frame.values {
                    self.u8(*p as u8);
                    for c in [v.x, v.y, v.z, v.w].into_iter().take(p.components()) {
                        self.f32(c as f32);
                    }
                    if p.is_color() {
                        match frame.dark.iter().find(|(q, _)| q == p) {
                            Some((_, night)) => {
                                self.u8(1);
                                for c in night.components() {
                                    self.f32(c as f32);
                                }
                            }
                            None => self.u8(0),
                        }
                    }
                }
                for list in &frame.lists {
                    match list {
                        ListValue::Clip(clip) => {
                            self.u8(CLIP_TAG);
                            self.clip_value(clip);
                        }
                        ListValue::Transform(transform) => {
                            self.u8(TRANSFORM_TAG);
                            self.transform_value(transform);
                        }
                    }
                }
            }
        }
    }
}
