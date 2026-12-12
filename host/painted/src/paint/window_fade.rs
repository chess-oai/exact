//! `startViewTransition()` on the painted hosts (LLP 1013.003): the action's
//! commit cross-fades the whole window from how it looked before, as the
//! web's root view transition does with its default animation, over 0.25 s
//! with CSS `ease`.
//!
//! The runner applies a commit to the tree before its commands reach the
//! host, so the window's look before the commit is gone by the time the
//! command is read. A plan that can start one therefore keeps the drawing
//! of each presented frame ([`Painter::keep_window`]), walking it a second
//! time into a tape as the stage keeps a route's (`stage.rs`), with the
//! page's colour under it and the stage's sheets and crossings in it. A
//! plan that names no `startViewTransition` keeps nothing and pays nothing.
//!
//! The fade draws the kept look over everything the new frame paints, its
//! opacity falling from 1 to 0: each pixel is the old look's share plus the
//! new look's, as the web's two images cross with `plus-lighter`. A frame
//! painted while one fades keeps that blend, so a second transition that
//! starts during the first starts from what showed. The blend is kept as
//! flat drawings with their shares, not as a drawing nested in the next,
//! and holds at most [`LOOK_DRAWINGS`]. A fading frame repaints the whole
//! window (`damage.rs`).
use super::tape::Tape;
use super::*;

/// The web's default root view transition: 0.25 s.
const FADE_MS: f64 = 250.0;

/// The most drawings a kept look blends. A transition started during the
/// fade of one that holds as many lets the smallest share go.
const LOOK_DRAWINGS: usize = 3;

/// A look: flat drawings, each with its share of every pixel, the shares
/// adding up to 1.
type Look = Rc<[(Rc<Tape>, f32)]>;

/// The kept look and the one fading.
#[derive(Default)]
pub(crate) struct WindowFade {
    /// Whether the plan can start a view transition, read once.
    plan: Option<bool>,
    /// The last presented frame's look.
    last: Option<Look>,
    /// The look fading over the window, when it began, and its opacity at
    /// this paint.
    fading: Option<(Look, f64, f32)>,
}

impl WindowFade {
    /// Read whether the plan can start one, the first time it is asked.
    pub(crate) fn know(&mut self, plan: impl FnOnce() -> bool) {
        self.plan.get_or_insert_with(plan);
    }

    /// Whether each presented frame keeps its look.
    fn keeps(&self) -> bool {
        self.plan == Some(true)
    }

    /// The last presented frame's look starts to fade out at `now`. False
    /// when there is no such frame, as before the first one.
    pub(crate) fn begin(&mut self, now: f64) -> bool {
        let Some(last) = self.last.clone() else {
            return false;
        };
        self.fading = Some((last, now, 1.0));
        true
    }

    /// The fade's opacity at `now`, ending it once 0.25 s have passed, or
    /// at once while the person asks for less motion (`still`), as the
    /// stage lands a crossing then.
    pub(crate) fn at(&mut self, now: f64, still: bool) {
        let Some((_, start, opacity)) = &mut self.fading else {
            return;
        };
        let t = (now - *start) / FADE_MS;
        if t >= 1.0 || still {
            self.fading = None;
        } else {
            *opacity = (1.0 - exact_motion::Easing::Ease.progress(t)) as f32;
        }
    }

    /// Whether a look fades over the window: every frame is owed.
    pub(crate) fn fading(&self) -> bool {
        self.fading.is_some()
    }

    /// When the fade ends.
    pub(crate) fn ends(&self) -> Option<f64> {
        (self.fading.as_ref()).map(|(_, start, _)| start + FADE_MS)
    }

    /// Keep `frame`, a presented frame's drawing, as the look that shows:
    /// the fading look's share at its opacity, and the frame's the rest.
    fn keep(&mut self, frame: Tape) {
        let frame = Rc::new(frame);
        let Some((look, _, opacity)) = &self.fading else {
            self.last = Some(Rc::new([(frame, 1.0)]));
            return;
        };
        let mut blend: Vec<_> = (look.iter())
            .map(|(tape, share)| (tape.clone(), share * opacity))
            .chain([(frame, 1.0 - opacity)])
            .collect();
        while blend.len() > LOOK_DRAWINGS {
            let least = (0..blend.len())
                .min_by(|a, b| blend[*a].1.total_cmp(&blend[*b].1))
                .expect("a blend holds drawings");
            let (_, gone) = blend.remove(least);
            let rest = 1.0 - gone;
            blend.iter_mut().for_each(|(_, share)| *share /= rest);
        }
        self.last = Some(blend.into());
    }

    /// The deepest nesting of opacity layers in the fading look's drawings.
    #[cfg(test)]
    pub(crate) fn fading_depth(&self) -> usize {
        (self.fading.iter())
            .flat_map(|(look, ..)| look.iter())
            .map(|(tape, _)| tape.opacity_depth())
            .max()
            .unwrap_or(0)
    }
}

impl Painter {
    /// After the walk has drawn the roots, the stage, sheets and alert:
    /// keep a presented frame's look, then draw the one fading over it.
    pub(super) fn window_fade(
        &mut self,
        walk: &mut Walk<'_, '_>,
        page: (f64, f64),
        last: Option<ViewId>,
        presented: bool,
    ) {
        if presented && self.window.keeps() {
            self.keep_window(walk, page, last);
        }
        if self.window.fading() {
            self.draw_fading();
            self.damage.unsupported = true;
        }
    }

    /// This frame as a drawing of its own, as the walk drew it: the page's
    /// colour, each root with the kept drawings among them and its stage,
    /// then the sheets, the alert and a dragged ghost.
    fn keep_window(&mut self, walk: &mut Walk<'_, '_>, page: (f64, f64), last: Option<ViewId>) {
        let refer = self.backend.rows_through();
        let roots = walk.scene.roots.to_vec();
        let ground = Shape::rect((0.0, 0.0, self.viewport.0, self.viewport.1));
        let color = page_color(self.dark);
        let space = Transform::from_translate(-page.0 as f32, -page.1 as f32);
        let tape = self.record_with(walk, refer, |painter, walk| {
            painter.kept.window = true;
            painter.backend.fill(&ground, color, Transform::identity());
            let kept = painter.kept_places(walk, None, &roots);
            for (at, root) in roots.iter().enumerate() {
                painter.replay_kept(walk, &kept, at, space);
                painter.node(walk, *root, Transform::identity(), page, None);
                painter.paint_stage(walk, *root, Some(*root) == last);
            }
            painter.replay_kept(walk, &kept, roots.len(), space);
            painter.flush_fixed(walk);
            painter.paint_sheets(walk);
            painter.paint_alert(walk);
            painter.paint_ghost(walk);
        });
        self.window.keep(tape);
    }

    /// The fading look over what is drawn, at the fade's opacity: its
    /// drawings in turn, each over the frame and those before it at the
    /// opacity that leaves every drawing its share.
    fn draw_fading(&mut self) {
        let Some((look, _, opacity)) = self.window.fading.clone() else {
            return;
        };
        let mut drawn = 1.0 - opacity;
        for (tape, share) in look.iter() {
            let share = share * opacity;
            drawn += share;
            if share <= 0.0 {
                continue;
            }
            self.backend.push_opacity((share / drawn).min(1.0));
            tape.replay(
                self.backend.as_mut(),
                &mut self.text.borrow_mut(),
                Transform::identity(),
            );
            self.backend.pop_opacity();
        }
    }
}
