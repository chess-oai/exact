//! Pointing capabilities for a Linux desktop window: Wayland `wl_seat`
//! capabilities when reported by the compositor, falling back to an evdev
//! startup probe and observed `WindowEvent::Touch` on X11 (LLP 1069.000 D1).
use exact_painted::presenter::desktop_pointing_input;
use exact_runner::{Hover, Pointer, Preferences};

/// Aggregate `(has_touch, has_pointer)` across Wayland seats that have
/// reported capabilities, or `None` when no seat is bound.
pub(crate) fn aggregate_seats<I>(seats: I) -> Option<(bool, bool)>
where
    I: IntoIterator<Item = (bool, bool)>,
{
    let mut any = false;
    let mut touch = false;
    let mut pointer = false;
    for (seat_touch, seat_pointer) in seats {
        any = true;
        touch |= seat_touch;
        pointer |= seat_pointer;
    }
    any.then_some((touch, pointer))
}

/// Pointing capabilities tracked across a desktop window session.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PointingState {
    /// Authoritative aggregate `(touch, pointer)` from Wayland `wl_seat` events.
    seats: Option<(bool, bool)>,
    /// Optional startup evdev reading when no Wayland seat capabilities exist.
    probed: Option<(Pointer, Hover, u8)>,
    /// Whether winit delivered a touch event on a backend without `wl_seat` data.
    observed_touch: bool,
}

impl PointingState {
    /// Record the startup evdev probe when readable devices were found.
    pub(crate) fn set_probed(&mut self, probed: Option<(Pointer, Hover, u8)>) {
        self.probed = probed;
    }

    /// Record updated Wayland seat capabilities (or `None` when no seats remain).
    pub(crate) fn set_seats(&mut self, seats: Option<(bool, bool)>) {
        self.seats = seats;
    }

    /// Note a touch event on a window backend without `wl_seat` capability reports.
    pub(crate) fn note_touch(&mut self) {
        self.observed_touch = true;
    }

    /// Effective `(pointer, hover, extra_input)` from the strongest available source.
    pub(crate) fn resolve(&self) -> (Pointer, Hover, u8) {
        if let Some((touch, pointer)) = self.seats {
            return desktop_pointing_input(touch, pointer);
        }
        if let Some((pointer, hover, extra)) = self.probed {
            let extra = if self.observed_touch && pointer == Pointer::Fine {
                extra | Preferences::EXTRA_COARSE
            } else {
                extra
            };
            return (pointer, hover, extra);
        }
        if self.observed_touch {
            return (Pointer::Fine, Hover::Hover, Preferences::EXTRA_COARSE);
        }
        (Pointer::Fine, Hover::Hover, 0)
    }

    /// Apply resolved pointing capabilities to `preferences` unless under an
    /// agent drive. Returns `true` when any field changed.
    pub(crate) fn apply_to(&self, preferences: &mut Preferences, agent: bool) -> bool {
        if agent {
            return false;
        }
        let (pointer, hover, extra_input) = self.resolve();
        if (
            preferences.pointer,
            preferences.hover,
            preferences.extra_input,
        ) == (pointer, hover, extra_input)
        {
            return false;
        }
        preferences.pointer = pointer;
        preferences.hover = hover;
        preferences.extra_input = extra_input;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_seats_drive_primary_and_secondary_pointing_capabilities() {
        let mut state = PointingState::default();
        assert_eq!(state.resolve(), (Pointer::Fine, Hover::Hover, 0));

        // Hybrid laptop seat: pointer + touch.
        state.set_seats(aggregate_seats([(true, true)]));
        assert_eq!(
            state.resolve(),
            (Pointer::Fine, Hover::Hover, Preferences::EXTRA_COARSE)
        );

        // Two seats: one pointer-only, one touch-only -> combined hybrid.
        state.set_seats(aggregate_seats([(false, true), (true, false)]));
        assert_eq!(
            state.resolve(),
            (Pointer::Fine, Hover::Hover, Preferences::EXTRA_COARSE)
        );

        // Mouse unplugged: touch-only tablet.
        state.set_seats(aggregate_seats([(true, false)]));
        assert_eq!(state.resolve(), (Pointer::Coarse, Hover::None, 0));

        // Touch removed, mouse plugged in: mouse-only desktop.
        state.set_seats(aggregate_seats([(false, true)]));
        assert_eq!(state.resolve(), (Pointer::Fine, Hover::Hover, 0));

        // All seats removed falls back cleanly to desktop default.
        state.set_seats(aggregate_seats(std::iter::empty()));
        assert_eq!(state.resolve(), (Pointer::Fine, Hover::Hover, 0));
    }

    #[test]
    fn x11_probe_and_touch_fallback_preserve_agent_isolation() {
        let mut state = PointingState::default();
        state.set_probed(Some((Pointer::Fine, Hover::Hover, 0)));
        assert_eq!(state.resolve(), (Pointer::Fine, Hover::Hover, 0));

        // A live touch event on X11 adds coarse capability beside the fine cursor.
        state.note_touch();
        assert_eq!(
            state.resolve(),
            (Pointer::Fine, Hover::Hover, Preferences::EXTRA_COARSE)
        );

        // Agent drives never apply hardware capabilities over launch/prefer state.
        let mut prefs = Preferences::default();
        assert!(!state.apply_to(&mut prefs, true));
        assert_eq!(prefs.extra_input, 0);

        // Live session applies them and is idempotent on repeat calls.
        assert!(state.apply_to(&mut prefs, false));
        assert_eq!(prefs.extra_input, Preferences::EXTRA_COARSE);
        assert!(!state.apply_to(&mut prefs, false));

        // Authoritative Wayland seat update supersedes X11 touch fallback.
        state.set_seats(Some((false, true)));
        assert!(state.apply_to(&mut prefs, false));
        assert_eq!(prefs.extra_input, 0);
    }
}
