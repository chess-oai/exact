//! A literal file an `image`, `video` or `audio` names is read from the
//! app's `assets/` (or `deck/`), the folders every host ships for them, so
//! `image "public/logo.png"` built green and drew nothing on the phone
//! (expo/exact-build#4). A `host.*.resources` tree is not one: it ships
//! separately, for native code and `fs.read bundle:/` (docs/reference.md). A
//! URL, a symbol, a host path (`/…`) or a computed source is not a file of
//! the app's; a bare word is `lower-image-source`'s warning.

use crate::LowerError;
use contract_checking::View;
use contract_syntax::{Attr, Expr, File, Node, Span};
use std::path::Path;

/// The folders the build bundles into the app.
const BUNDLED: &[&str] = &["assets", "deck"];

/// Literal bundled paths, and SVG image files checked by the native parser
/// (LLP 1011.001 D5), once per place written.
pub(crate) fn check(view: &View<'_>, root: &Path) -> (Vec<LowerError>, Vec<LowerError>) {
    let (mut out, mut warnings) = (Vec::new(), Vec::new());
    let native = crate::icons::shipped_targets(root)
        .iter()
        .any(|t| t != "web");
    let mut images = Vec::new();
    sources(
        view.walk().filter_map(|node| node.element()),
        true,
        |what, source, span| {
            if what == "drag file" {
                if let Some(e) = unshipped(root, &source, span).filter(|e| !out.contains(e)) {
                    out.push(e);
                }
                return;
            }
            if what == "image source" && !images.contains(&(source.clone(), span)) {
                images.push((source.clone(), span));
                image_svg(root, native, &source, span, &mut out, &mut warnings);
            }
            if let Some(e) = refusal(what, &source, span) {
                // A component used twice is inlined twice: one refusal for its source.
                if !out.contains(&e) {
                    out.push(e);
                }
            }
        },
    );
    (out, warnings)
}

/// Literal bundled SVG images the build may read, including files not yet
/// present. Watchers use the same path and expression rules as lowering.
pub fn image_svg_paths(file: &File) -> Vec<String> {
    if !may_name_svg(file) {
        return Vec::new();
    }
    image_svg_paths_from_view(&contract_syntax::inline(file).unwrap_or_default())
}

/// Whether expanding `file` could give an `image` a bundled SVG source,
/// without expanding it. Expansion copies elements and substitutes
/// expressions, so an `image` whose source is a literal keeps it; any other
/// source may become one.
fn may_name_svg(file: &File) -> bool {
    file.components
        .iter()
        .flat_map(|c| Node::walk(&c.view))
        .any(|node| match node {
            Node::Element {
                tag, positional, ..
            } if tag == "image" => {
                let may_be_svg = |e: &Expr| match e {
                    Expr::Str(source, _) => svg_path(source).is_some(),
                    _ => true,
                };
                // `selected-image` is a raster every host decodes, never an SVG, so it
                // neither needs the expansion nor may name one.
                positional.first().is_some_and(may_be_svg)
            }
            _ => false,
        })
}

/// Literal SVG paths from the expanded view before any branches are pruned.
pub fn image_svg_paths_from_view(view: &[Node]) -> Vec<String> {
    let mut paths = Vec::new();
    let elements = Node::walk(view).filter_map(|node| match node {
        Node::Element {
            tag,
            positional,
            attrs,
            ..
        } => Some((tag.as_str(), positional.as_slice(), attrs.as_slice())),
        _ => None,
    });
    sources(elements, false, |what, source, _| {
        if what == "image source" {
            if let Some(path) = svg_path(&source) {
                if !paths.iter().any(|p| p == path) {
                    paths.push(path.to_string());
                }
            }
        }
    });
    paths
}

fn sources<'a>(
    elements: impl IntoIterator<Item = (&'a str, &'a [Expr], &'a [Attr])>,
    selected_images: bool,
    mut visit: impl FnMut(&str, String, Span),
) {
    for (tag, positional, attrs) in elements {
        let mut sources: Vec<(&str, &Expr)> = Vec::new();
        let what = match tag {
            "image" => Some("image source"),
            "video" => Some("video source"),
            "audio" => Some("audio source"),
            _ => None,
        };
        if let Some(what) = what {
            sources.extend(positional.first().map(|e| (what, e)));
        }
        // A tab's selected picture is a file the app ships as its unselected one is,
        // but a raster the platform decodes, never an SVG the bake parses.
        if selected_images && tag == "image" {
            sources.extend(
                attrs
                    .iter()
                    .filter(|a| a.name == "selected-image")
                    .map(|a| ("selected image", &a.value)),
            );
        }
        if matches!(tag, "video" | "audio") {
            for a in attrs {
                match a.name.as_str() {
                    "src" => sources.push((what.unwrap_or_default(), &a.value)),
                    "poster" => sources.push(("video poster", &a.value)),
                    _ => {}
                }
            }
        }
        // @ref LLP 1094.000 D2 — a drag's literal files, `dataTransfer=DataTransfer(files=[…])`.
        for a in attrs.iter().filter(|a| a.name == "dataTransfer") {
            if let Expr::Call(_, args, _) = &a.value {
                for arg in args {
                    if let Expr::NamedArg(name, files, _) = arg {
                        if name == "files" {
                            if let Expr::List(items, _) = files.as_ref() {
                                sources.extend(items.iter().map(|e| ("drag file", e)));
                            }
                        }
                    }
                }
            }
        }
        for (what, e) in sources {
            let mut found = Vec::new();
            literals(e, &mut found);
            for (source, span) in found {
                visit(what, source, span);
            }
        }
    }
}

fn svg_path(source: &str) -> Option<&str> {
    let mut path = source;
    while let Some(relative) = path.strip_prefix("./") {
        path = relative;
    }
    (exact_plan::is_portable_asset_path(path)
        && path.to_ascii_lowercase().ends_with(".svg")
        && path
            .split_once('/')
            .is_some_and(|(dir, _)| BUNDLED.contains(&dir)))
    .then_some(path)
}

/// A literal SVG under a bundled folder; remote, mutable and computed
/// sources and files unavailable at build are the host's to check at run time.
fn image_svg(
    root: &Path,
    native: bool,
    source: &str,
    span: Span,
    errors: &mut Vec<LowerError>,
    warnings: &mut Vec<LowerError>,
) {
    let Some(path) = svg_path(source) else {
        return;
    };
    let full = root.join(path);
    crate::inputs::observe(&full, crate::inputs::InputRead::Bytes);
    let Ok(bytes) = std::fs::read(&full) else {
        return;
    };
    // Native loaders identify raster formats by bytes, regardless of the suffix.
    if raster(&bytes) {
        return;
    }
    let parsed = String::from_utf8(bytes)
        .map_err(|e| e.to_string())
        .and_then(|text| exact_svg_file::parse(&text).map_err(|e| e.to_string()));
    let diagnostic = |reason: &str, fix: &str| LowerError {
        id: "lower-image-svg",
        message: format!("image source `{source}` on native hosts: {reason}. To fix it, {fix}"),
        span,
    };
    match parsed {
        Ok(document) => {
            for reason in document.warnings {
                warnings.push(diagnostic(
                    &reason,
                    "rewrite the named construct as static SVG shapes or use a raster image; use inline SVG for animation",
                ));
            }
        }
        Err(reason) => {
            let error = diagnostic(
                &format!("the SVG parser refuses this file: {reason}"),
                "correct the SVG or use a raster image",
            );
            if native {
                errors.push(error);
            } else {
                warnings.push(error);
            }
        }
    }
}

/// The refusal for a `selected-image` literal that is not a bundled raster: the
/// bar decodes a picture, so a symbol, a `data:` URL, an SVG and a remote URL
/// name none. A computed source may name any raster; every string leaf it can
/// take is checked.
pub(crate) fn selected_image_refusal(name: &str, value: &Expr) -> Option<LowerError> {
    let mut leaves = Vec::new();
    literals(value, &mut leaves);
    let (source, at) = leaves.into_iter().find(|(source, _)| {
        let lower = source.to_ascii_lowercase();
        source.starts_with("symbol:")
            || lower.starts_with("data:")
            || source.contains("://")
            || lower
                .split(|c| c == '?' || c == '#')
                .next()
                .unwrap_or("")
                .ends_with(".svg")
    })?;
    let why = if source.starts_with("symbol:") {
        "a symbol is UIKit's own glyph, not a bundled raster"
    } else if source.to_ascii_lowercase().starts_with("data:") {
        "a `data:` URL is not a file bundled with the app"
    } else if source.contains("://") {
        "a remote URL is not bundled with the app"
    } else {
        "an SVG is not a raster the bar decodes; write a PNG, JPEG, GIF, WebP or HEIC file"
    };
    Some(LowerError {
        id: "lower-selected-image",
        message: format!(
            "`{name}=\"{source}\"` on `image`: {why}. Drop `selected-image` to draw the one picture in both states"
        ),
        span: at,
    })
}

/// A literal shipped file a drag names that the app does not ship.
fn unshipped(root: &Path, source: &str, span: Span) -> Option<LowerError> {
    if !exact_plan::is_shipped_drag_file(source) {
        return None;
    }
    let full = root.join(source);
    crate::inputs::observe(&full, crate::inputs::InputRead::Bytes);
    (!full.is_file()).then(|| LowerError {
        id: "lower-draggable-unreadable",
        message: format!(
            "`{source}` is not a file this app ships. Name a file under `assets/`, as an `image` would"
        ),
        span,
    })
}

fn raster(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
        || bytes.starts_with(b"BM")
        || bytes.starts_with(b"II*\0")
        || bytes.starts_with(b"MM\0*")
        || bytes.starts_with(b"\0\0\x01\0")
        || (bytes.get(4..8) == Some(b"ftyp")
            && matches!(
                bytes.get(8..12),
                Some(b"avif" | b"avis" | b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1")
            ))
}

/// The literal strings `e` can be: a string, a template of literals, either
/// arm of a choice.
fn literals(e: &Expr, out: &mut Vec<(String, Span)>) {
    for leaf in contract_checking::value_leaves(e) {
        match leaf {
            Expr::Str(s, at) => out.push((s.clone(), *at)),
            Expr::Template(parts, at) => {
                if let Some(s) = crate::symbols::constant(parts) {
                    out.push((s, *at));
                }
            }
            _ => {}
        }
    }
}

/// The refusal for one literal source, when it is a relative file path
/// whose first folder is not one the build bundles.
fn refusal(what: &str, source: &str, span: Span) -> Option<LowerError> {
    if !is_outside(source) {
        return None;
    }
    let name = source.rsplit(['/', '\\']).next().unwrap_or(source);
    // `Assets/` resolves on a Mac's case-insensitive volume and nowhere
    // case-sensitive (Linux, a web server): the folder's own spelling.
    let first = source.split('/').find(|s| !s.is_empty() && *s != ".");
    let message = match first.and_then(|f| BUNDLED.iter().find(|b| b.eq_ignore_ascii_case(f) && **b != f)) {
        Some(folder) => format!(
            "{what} `{source}` spells the {folder}/ folder in another case, which a case-sensitive file system (Linux, a web server) does not find; write it \"{folder}/…\" in lowercase"
        ),
        None => format!(
            "{what} `{source}` is outside assets/, the folder every host ships the app's pictures and media from; move the file under assets/ and write \"assets/{name}\""
        ),
    };
    Some(LowerError {
        id: "lower-asset-path",
        message,
        span,
    })
}

/// A relative file path (it has a folder or an extension) that leaves the
/// app or starts outside [`BUNDLED`]. A scheme (`https:`, `symbol:`,
/// `data:`, a package's), a host path (`/…`) and a bare word are not. Folders
/// are `/`-separated on every host, as for fonts and sounds
/// (`exact_plan::is_portable_asset_path`), so a backslash is outside.
fn is_outside(source: &str) -> bool {
    let scheme = source.split_once(':').is_some_and(|(s, _)| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    });
    if source.is_empty() || scheme || source.starts_with('/') || !source.contains(['/', '.', '\\'])
    {
        return false;
    }
    if source.contains('\\') || source.split('/').any(|s| s == "..") {
        return true;
    }
    let mut folders = source.split('/').filter(|s| !s.is_empty() && *s != ".");
    let first = folders.next();
    // `assets/` itself, with no file under it, names nothing either.
    !(first.is_some_and(|f| BUNDLED.contains(&f)) && folders.next().is_some())
}

#[cfg(test)]
mod tests {
    use super::{image_svg_paths, is_outside, may_name_svg};

    #[test]
    fn only_an_image_that_may_name_a_bundled_svg_is_expanded_for_one() {
        let parse = |src: &str| contract_syntax::parse(src).unwrap();
        let passed = parse(
            "component App\n  view\n    Frame()\n      Badge(icon=\"./assets/brand.SVG\")\n      image \"assets/portrait.png\"\ncomponent Frame\n  slot\n  view\n    column\n      children\ncomponent Badge\n  props\n    icon: string\n  view\n    if true\n      image icon\n",
        );
        assert!(may_name_svg(&passed));
        assert_eq!(image_svg_paths(&passed), ["assets/brand.SVG"]);
        let literal = parse(
            "component App\n  view\n    column\n      text \"assets/unused.svg\"\n      image \"assets/portrait.png\"\n      image \"symbol:heart\"\n      image \"https://example.test/remote.svg\"\n",
        );
        assert!(!may_name_svg(&literal));
        let named = parse("component App\n  view\n    image \"./deck/slide.svg\"\n");
        assert!(may_name_svg(&named));
        assert_eq!(image_svg_paths(&named), ["deck/slide.svg"]);
        // A tab's selected picture is a raster every host decodes, so it never
        // makes the bake read or link an SVG.
        let selected = parse(
            "component App\n  view\n    image \"assets/portrait.png\" selected-image=\"assets/filled.svg\"\n",
        );
        assert!(!may_name_svg(&selected));
        assert!(image_svg_paths(&selected).is_empty());
    }

    #[test]
    fn a_literal_file_outside_assets_is_refused_and_urls_and_bundled_paths_are_not() {
        for outside in [
            "public/logo.png",
            "logo.png",
            "./public/logo.png",
            "images/a/b.jpg",
            "assets/../public/logo.png",
            "../logo.png",
            "src/assets/logo.png",
            "public/clip.mp4",
            "assets\\logo.png",
            "assets/..",
        ] {
            assert!(is_outside(outside), "{outside} ships");
        }
        for fine in [
            "assets/logo.png",
            "./assets/logo.png",
            "assets/icons/star.svg",
            "deck/slide.png",
            "https://example.com/logo.png",
            "http://example.com/a.png",
            "symbol:heart",
            "symbol:sf/heart.text.square",
            "data:image/png;base64,iVBORw0",
            "app:/tmp/frame.jpg",
            "blob:abc",
            "/assets/photo.jpg",
            "gear",
            "",
        ] {
            assert!(!is_outside(fine), "{fine} is refused");
        }
    }
}
