//! A `markup="markdown"` text's source into the paragraph's runs (LLP 1045
//! D3, D4): `exact_markdown::pieces`, the expansion every host measures and
//! paints, so the measured paragraph is the painted one. Headings are bigger
//! and bolder, code is `ui-monospace`, a list item's runs carry its indent
//! and hung marker (`shaping`'s line insets), and links keep a target the
//! presenter follows.
use super::Run;
use exact_kernel::LineHeight;
use exact_markdown::Role;

/// `ui-monospace`: one of the eight generic stacks at fixed ids (`Plan`).
const MONOSPACE: u16 = 5;
/// A marker's or a quote's ink: the web's `opacity: 0.62`.
pub const QUIET: u8 = 1;
/// A followed link's underline.
pub const UNDERLINE: u8 = 2;
/// `~~strike~~`.
pub const STRIKE: u8 = 4;

/// A link's target as the reader follows it: an absolute path is a location
/// in the app (no document base is needed for it), and `http`, `https`,
/// `mailto` and `tel` leave it; anything else is inert, as on the web and
/// Apple.
pub fn target(href: &str) -> Option<&str> {
    let href = href.trim();
    if href.starts_with('/') && !href.starts_with("//") {
        return Some(href);
    }
    let scheme = href.split_once(':')?.0;
    ["http", "https", "mailto", "tel"]
        .iter()
        .any(|s| s.eq_ignore_ascii_case(scheme))
        .then_some(href)
}

/// Register the Markdown text reader with `exact-kernel` so `read_runs`,
/// `spoken_runs`, and `press_face` match [`expand`].
pub(crate) fn link_reader() {
    exact_kernel::text::link_markup_reader(read_markup);
}

fn read_markup(source: &str, markdown: bool, _kinds: &str, _faces: &str, spoken: bool) -> String {
    if !markdown {
        return source.to_owned();
    }
    let pieces = exact_markdown::pieces(source);
    if spoken {
        exact_markdown::spoken(&pieces)
    } else {
        pieces.iter().map(|p| p.text.as_str()).collect()
    }
}

/// Expand `source`, the node's one run of Markdown, over its own style.
pub fn expand(source: &Run, line_height: LineHeight) -> Vec<Run> {
    exact_markdown::pieces(&source.text)
        .into_iter()
        .map(|p| {
            let href = target(&p.href).unwrap_or_default().to_string();
            let flag = |on: bool, bit: u8| if on { bit } else { 0 };
            let mark = flag(matches!(p.role, Role::Marker | Role::Quote), QUIET)
                | flag(p.role == Role::Link && !href.is_empty(), UNDERLINE)
                | flag(p.strike, STRIKE);
            // A short line between blocks keeps the node's line height from
            // stretching it back to a full line (as Apple's runs).
            let gap = p.scale < 1.0 && p.text == "\n";
            let size = source.size * p.scale;
            Run {
                size,
                // A piece's own weight (bold) is stepped as its run's was.
                weight: match p.weight {
                    0 => source.weight,
                    w if source.bold_text => exact_kernel::bolder(w),
                    w => w,
                },
                family: if p.mono { MONOSPACE } else { source.family },
                italic: source.italic || p.italic,
                stretch: source.stretch,
                variations: source.variations,
                optical_sizing: source.optical_sizing,
                line_height: if gap { None } else { line_height.resolve(size) },
                letter_spacing: source.letter_spacing,
                font_variant_numeric: source.font_variant_numeric,
                font_variant_ligatures: source.font_variant_ligatures,
                font_features: source.font_features,
                indent: p.indent,
                hang: p.hang,
                mark,
                href,
                bold_text: source.bold_text,
                text: p.text,
                inline: None,
                edges: exact_kernel::InlineEdges::default(),
                clone_edges: exact_kernel::InlineCloneEdges::default(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::Presenter;
    use std::path::PathBuf;

    #[test]
    fn markdown_button_face_and_menu_row_title_strip_source_syntax() {
        let source = r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=300 height=200
      button appearance="none" testId="save" press=go
        text "**Save**" markup="markdown"
      button appearance="none" testId="wrapped" press=go
        row
          text "**Save**" markup="markdown"
      column id="menu" popover="auto" role="menu"
        button appearance="none" testId="menu-row" press=go
          text "**Save**" markup="markdown"
"##;
        let (p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (300., 200.),
            1.,
            PathBuf::new(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let kernel = p.host().kernel();
        let node_id = |name: &str| {
            kernel
                .node_by_key(kernel.find_by_test_id(name)[0])
                .unwrap()
                .id
        };
        let save = kernel.press_face(node_id("save")).unwrap();
        assert!(save.fits);
        assert_eq!(save.title.as_deref(), Some("Save"));

        let menu_row = kernel.press_face(node_id("menu-row")).unwrap();
        assert!(menu_row.fits);
        assert_eq!(menu_row.title.as_deref(), Some("Save"));
    }
}
