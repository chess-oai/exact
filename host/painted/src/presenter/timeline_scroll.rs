//! Scroll and view timelines (LLP 1057.003 D5): before each paint and in
//! each scroll the engine is given the offset of every scroller a placed
//! timeline reads, so a scroll moves the consumers in its own frame, with
//! no action in the path. Placement itself follows each layout
//! (`Host::layout`).
//!
//! Credit: Janic Duplessis's fork (appandflow/exact 85d2bb0) gave the engine
//! view timelines' progress from this presenter's scroll path.

use super::*;

impl<D: DataSource> Presenter<D> {
    /// Give the engine each timeline scroller's offset as this presenter
    /// shows it (using staged model scroll during a deferred frame submission
    /// so paint and timelines read the same offset); whether a consumer's
    /// presentation changed.
    pub(crate) fn scroll_timelines(&mut self) -> bool {
        let staged = self.display.submitting();
        let offsets: Vec<(u64, f64, f64)> = (self.host.kernel().timeline_scrollers().iter())
            .map(|s| {
                let (x, y) = if s.page {
                    if staged {
                        self.model_page()
                    } else {
                        self.page
                    }
                } else if staged {
                    self.effective_scroll_of(s.view)
                } else {
                    self.scroll_of(s.view)
                };
                (s.node, f64::from(x), f64::from(y))
            })
            .collect();
        !offsets.is_empty() && self.host.scroll_timelines(&offsets)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{PainterChoice, Presenter};

    /// A program's scroll, a wheel and a glide each give the timeline's
    /// consumer its scroller's offset in their own turn, before any paint
    /// or shift samples it.
    #[test]
    fn each_scroll_moves_a_timeline_consumer_in_its_own_turn() {
        let plan = crate::test_plan(
            r##"keyframes progress
  from opacity=0.2
  to opacity=1

component App
  view
    box timeline-scope="--read" width=200 height=200
      box testId="bar" width=200 height=10 animation="progress 1s linear both" animation-timeline="--read"
      scroll testId="list" scroll-timeline="--read y" width=200 height=95
        box height=600 flex-shrink=0
"##,
        );
        let (mut p, error) = Presenter::boot_with(
            &plan,
            (),
            (200., 200.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        // Sampled, whatever painter `EXACT_PAINTER` boots: a lowered
        // consumer's presented opacity is its layer's base.
        p.host.pin_lowering(false);
        p.frame();
        let id = |p: &Presenter<()>, name: &str| {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        };
        let (list, bar) = (id(&p, "list"), id(&p, "bar"));
        let mut shown = p.host.presented(bar).opacity;
        let mut moved = |p: &Presenter<()>, by: &str| {
            let now = p.host.presented(bar).opacity;
            assert!((now - shown).abs() > 0.05, "{by}: {shown} to {now}");
            shown = now;
        };
        assert!(p.scroll_by(list, 100.));
        moved(&p, "scroll_by");
        p.wheel_at(30., 50., 0., 100.);
        moved(&p, "a wheel");
        let start = p.host.now();
        p.begin_glide(list, p.scroll_of(list), (0., 0.));
        p.step_glides(start + 100.);
        moved(&p, "a glide");
    }

    /// On an attached display, a programmatic `scrollTop` stages the offset
    /// until the frame acknowledges; the repaint that draws the scrolled
    /// content must sample the scroll timeline at that staged offset too.
    #[test]
    fn deferred_scroll_top_samples_timeline_at_staged_offset_for_its_paint() {
        let plan = crate::test_plan(
            r##"keyframes progress
  from opacity=0.2
  to opacity=1

component App
  state top = 0
  action jump
    top = 250
  view
    box timeline-scope="--read" width=200 height=200
      button "Jump" press=jump testId="jump" width=80 height=20
      box testId="bar" width=200 height=10 animation="progress 1s linear both" animation-timeline="--read"
      scroll testId="list" scroll-timeline="--read y" scrollTop=top width=200 height=100
        box height=600 flex-shrink=0
"##,
        );
        let (mut p, error) = Presenter::boot_with(
            &plan,
            (),
            (200., 200.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.host.pin_lowering(false);
        let initial = p.display_frame().unwrap();
        assert!(p.display_complete(&initial));
        let id = |p: &Presenter<()>, name: &str| {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        };
        let (jump, list, bar) = (id(&p, "jump"), id(&p, "list"), id(&p, "bar"));
        let before = p.host.presented(bar).opacity;
        assert!((before - 0.2).abs() < 0.02, "initial opacity {before}");

        assert!(p
            .host
            .dispatch_at(jump, exact_runner::Event::Press, 0.)
            .is_none());
        assert!(p.after_commit().is_none());
        // Before the frame submits, the acknowledged offset is still 0 while 250 is staged.
        assert_eq!(p.scroll_of(list).1, 0.);
        assert_eq!(p.effective_scroll_of(list).1, 250.);

        // The submitted frame samples the staged offset (250 / 500 = 0.5 -> opacity ~0.6).
        let jumped = p.display_frame().unwrap();
        let at_paint = p.host.presented(bar).opacity;
        assert!(
            (at_paint - 0.6).abs() < 0.05,
            "consumer must move with staged scrollTop on the same frame: {before} -> {at_paint}"
        );
        assert!(p.display_complete(&jumped));
        assert_eq!(p.scroll_of(list).1, 250.);
    }

    /// Matching Chromium, a `scroll` handler that pauses a scroll-timeline
    /// consumer freezes the animation at the new post-scroll progress rather
    /// than the stale pre-scroll offset.
    #[test]
    fn scroll_handler_pausing_consumer_holds_post_scroll_progress() {
        let plan = crate::test_plan(
            r##"keyframes progress
  from opacity=0.2
  to opacity=1

component App
  state paused = false
  action onScroll(x: number, y: number)
    paused = true
  view
    box timeline-scope="--read" width=200 height=200
      box testId="bar" width=200 height=10 animation="progress 1s linear both" animation-timeline="--read" animation-play-state=(paused ? "paused" : "running")
      scroll testId="list" scroll-timeline="--read y" scroll=onScroll width=200 height=100
        box height=600 flex-shrink=0
"##,
        );
        let (mut p, error) = Presenter::boot_with(
            &plan,
            (),
            (200., 200.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.host.pin_lowering(false);
        p.frame();
        let id = |p: &Presenter<()>, name: &str| {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        };
        let (list, bar) = (id(&p, "list"), id(&p, "bar"));
        let before = p.host.presented(bar).opacity;
        assert!((before - 0.2).abs() < 0.02, "initial opacity {before}");

        assert!(p.scroll_by(list, 250.));
        let after = p.host.presented(bar).opacity;
        assert!(
            (after - 0.6).abs() < 0.05,
            "pausing in scroll handler must hold post-scroll progress (~0.6), got {after}"
        );
    }
}
