//! The system's theme, contrast, screen reader and animation effects as the
//! presenter's preferences.
use super::*;

pub(super) fn system_theme<D: DataSource>(p: &mut Presenter<D>, theme: Theme, agent: bool) {
    let dark = theme == Theme::Dark;
    p.set_system_scheme(dark);
    let contrast = crate::appearance::contrast();
    p.set_contrast_palette(contrast);
    let mut preferences = p.host().runner().viewport().preferences;
    let (screen_reader, reduced_motion, (pointer, hover, extra_input)) = if agent {
        (
            preferences.screen_reader,
            preferences.reduced_motion,
            (
                preferences.pointer,
                preferences.hover,
                preferences.extra_input,
            ),
        )
    } else {
        (
            crate::appearance::screen_reader(),
            crate::appearance::reduced_motion(),
            crate::pointing::read().pointing_input(),
        )
    };
    let custom = if contrast.is_some() {
        exact_runner::Contrast::Custom
    } else {
        exact_runner::Contrast::NoPreference
    };
    if preferences.dark != dark
        || preferences.contrast != custom
        || preferences.screen_reader != screen_reader
        || preferences.reduced_motion != reduced_motion
        || (
            preferences.pointer,
            preferences.hover,
            preferences.extra_input,
        ) != (pointer, hover, extra_input)
    {
        preferences.screen_reader = screen_reader;
        preferences.reduced_motion = reduced_motion;
        preferences.contrast = custom;
        preferences.dark = dark;
        preferences.pointer = pointer;
        preferences.hover = hover;
        preferences.extra_input = extra_input;
        if let Some(error) = p.set_preferences(preferences) {
            eprintln!("exact-windows: appearance: {error}");
        }
    }
}
