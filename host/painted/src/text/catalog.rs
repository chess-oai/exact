//! Font/raster state retained by immutable sources; no cache back-reference.
//!
//! A catalog owns a copy of the installed faces' fontique collection (its
//! generic families and per-script fallbacks set for this plan and
//! language), Parley's layout scratch, swash's scaler and the glyph images.
use super::fonts::{self, Registry};
use super::*;
#[cfg(test)]
use fontique::Blob;
use fontique::{
    Attributes, FontStyle, FontWeight, FontWidth, GenericFamily, QueryFamily, QueryStatus,
    SourceInfo, SourceKind,
};
use parley::{FontContext, FontData, LayoutContext};
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Angle, Format, Transform as ZenoTransform, Vector};

pub(super) type Lease = Rc<RefCell<Catalog>>;

/// A face as text names it: its blob (one per file or byte buffer) and its
/// index in a collection file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceId {
    /// The face's blob id.
    pub blob: u64,
    /// Its index in the file.
    pub index: u32,
}

impl FaceId {
    pub(super) fn of(font: &FontData) -> Self {
        Self {
            blob: font.data.id(),
            index: font.index,
        }
    }
}

/// A face as one painter draws it: the face, its variation coordinates,
/// and whether its oblique is synthesized. Interned per catalog into the
/// slot a glyph cache key names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct FaceKey {
    pub face: FaceId,
    pub coords: Arc<[i16]>,
    pub skew: bool,
}

/// A rasterized glyph's identity: its face slot, glyph, size and subpixel
/// phase (four in x, as cosmic-text's `CacheKey` had; y is whole pixels).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct GlyphKey {
    pub slot: u32,
    pub glyph: u16,
    pub size_bits: u32,
    pub x_bin: u8,
    pub y_bin: u8,
}

/// A position's whole pixel and its quarter-pixel bin, as cosmic-text's
/// `SubpixelBin::new` split it (the CPU raster places glyphs the same way).
pub(super) fn subpixel(pos: f32) -> (i32, u8) {
    let trunc = pos as i32;
    let fract = pos - trunc as f32;
    if pos.is_sign_negative() {
        if fract > -0.125 {
            (trunc, 0)
        } else if fract > -0.375 {
            (trunc - 1, 3)
        } else if fract > -0.625 {
            (trunc - 1, 2)
        } else if fract > -0.875 {
            (trunc - 1, 1)
        } else {
            (trunc - 1, 0)
        }
    } else if fract < 0.125 {
        (trunc, 0)
    } else if fract < 0.375 {
        (trunc, 1)
    } else if fract < 0.625 {
        (trunc, 2)
    } else if fract < 0.875 {
        (trunc, 3)
    } else {
        (trunc + 1, 0)
    }
}

/// A raster image's placement, as swash's: left and top from the pen.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placement {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

use exact_ink::hash::FxMap;

pub(super) const DEFAULT_FAMILY: &[FamilyChoice] = &[FamilyChoice::SansSerif];

#[inline]
pub(super) fn family_slice(families: &[Vec<FamilyChoice>], family: u16) -> &[FamilyChoice] {
    families
        .get(family as usize)
        .map_or(DEFAULT_FAMILY, Vec::as_slice)
}

pub(super) struct Catalog {
    pub(super) fonts: FontContext,
    pub(super) layout: LayoutContext<u32>,
    /// Each file-backed blob's path (LLP 1076 §3.3).
    pub(super) files: Arc<HashMap<u64, Arc<str>>>,
    /// In-memory blobs (declared APK/OTA app fonts) materialized once under `$HOME/.exact-fonts/`.
    materialized: FxMap<u64, Option<Arc<str>>>,
    pub(super) locale: String,
    #[cfg(target_os = "android")]
    pub(super) density: f32,
    scale: ScaleContext,
    pub(super) ink_catalog: Rc<()>,
    pub(super) envelopes: ink::Envelopes,
    glyphs: FxMap<(GlyphKey, u32), Option<Rc<Glyph>>>,
    placements: FxMap<GlyphKey, Option<Placement>>,
    normal: FxMap<(u16, u32, u16, bool, u32), FontMetrics>,
    raw: FxMap<FaceId, Option<shaping::RawFontMetrics>>,
    slots: FxMap<FaceKey, u32>,
    faces: Vec<(FontData, FaceKey)>,
    pub(super) families: Vec<Vec<FamilyChoice>>,
    /// The stacks besides stack 0 (`system-ui`) that are the device's
    /// default family: a compiled `-apple-system` alone, and a run-time
    /// list that is either name alone.
    pub(super) system_alone: Vec<u16>,
    pub(super) declared_faces: FxMap<(u16, u16, bool), FaceId>,
    pub(super) sans: String,
}

impl Catalog {
    pub(super) fn install_runtime(
        &mut self,
        compiled: usize,
        lists: &[String],
    ) -> std::ops::Range<u16> {
        let first = self.families.len() as u16;
        for list in lists
            .iter()
            .skip(self.families.len().saturating_sub(compiled))
        {
            let members = exact_runner::bridge::runtime_family_members(list);
            if let [one] = members.as_slice() {
                let kind = StackMemberKind::generic(&one.name).filter(|_| !one.quoted);
                if kind.map(StackMemberKind::native) == Some(StackMemberKind::SystemUi) {
                    self.system_alone.push(self.families.len() as u16);
                }
            }
            let chosen = self.installed_stack(members.into_iter().map(|m| (m.quoted, m.name)));
            self.families.push(chosen);
        }
        let end = self.families.len() as u16;
        self.normal
            .retain(|(family, ..), _| !(*family >= first && *family < end));
        first..end
    }
    pub(super) fn for_picture(&self, lists: &[Vec<(bool, String)>]) -> Self {
        let mut catalog = Self::with_collection(
            self.fonts.collection.clone(),
            self.files.clone(),
            &self.locale,
        );
        #[cfg(target_os = "android")]
        catalog.use_density(self.density);
        catalog.sans = self.sans.clone();
        catalog.install_picture(lists);
        catalog
    }

    pub(super) fn install_picture(&mut self, lists: &[Vec<(bool, String)>]) {
        for list in lists {
            let chosen = self.installed_stack(list.iter().cloned());
            self.families.push(chosen);
        }
    }

    fn installed_stack(
        &mut self,
        members: impl IntoIterator<Item = (bool, String)>,
    ) -> Vec<FamilyChoice> {
        let mut choices = Vec::new();
        for (installed, name) in members {
            let generic = match name.to_ascii_lowercase().as_str() {
                "serif" | "ui-serif" => Some(FamilyChoice::Serif),
                "monospace" | "ui-monospace" => Some(FamilyChoice::Monospace),
                "system-ui" | "-apple-system" | "ui-sans-serif" | "sans-serif" | "ui-rounded" => {
                    Some(FamilyChoice::SansSerif)
                }
                _ => None,
            };
            if let Some(generic) = generic.filter(|_| !installed) {
                choices.push(generic);
            } else if fonts::installed_family(&mut self.fonts.collection, &name) {
                choices.push(FamilyChoice::Declared(name));
            }
        }
        if choices.is_empty() {
            choices.push(FamilyChoice::SansSerif);
        }
        choices
    }

    /// The installed faces, with `sans-serif`, `serif` and `monospace` settled
    /// as the host settles them.
    pub(super) fn new() -> Self {
        let installed = fonts::installed();
        let mut catalog = Self::with_collection(
            installed.collection.clone(),
            Arc::new(installed.files.clone()),
            "en-US",
        );
        catalog.settle_generics(&installed.generics);
        catalog
    }

    /// A catalog over `collection`, its fallbacks set for `locale`; generic
    /// families as the collection has them.
    pub(super) fn with_collection(
        mut collection: fontique::Collection,
        files: Arc<HashMap<u64, Arc<str>>>,
        locale: &str,
    ) -> Self {
        super::fallback::configure(&mut collection, locale);
        #[cfg(target_os = "android")]
        fonts::installed()
            .symbols
            .configure(&mut collection, locale);
        Self::attach(
            FontContext {
                collection,
                source_cache: fontique::SourceCache::default(),
            },
            files,
            locale,
        )
    }

    /// A catalog over faces already configured (another catalog's copy).
    pub(super) fn attach(
        fonts: FontContext,
        files: Arc<HashMap<u64, Arc<str>>>,
        locale: &str,
    ) -> Self {
        #[cfg(target_os = "android")]
        let density = crate::fields::hosting().map_or(1., |h| h.scale);
        #[cfg(target_os = "android")]
        let layout = super::android_advances::context(&files, density, locale);
        #[cfg(not(target_os = "android"))]
        let layout = super::sa_breaks::layout_context(locale);
        Self {
            fonts,
            layout,
            #[cfg(target_os = "android")]
            density,
            files,
            locale: locale.to_owned(),
            scale: ScaleContext::new(),
            ink_catalog: Rc::new(()),
            envelopes: ink::Envelopes::default(),
            glyphs: FxMap::default(),
            placements: FxMap::default(),
            normal: FxMap::default(),
            raw: FxMap::default(),
            slots: FxMap::default(),
            faces: Vec::new(),
            sans: String::new(),
            families: vec![
                vec![FamilyChoice::SansSerif],
                vec![FamilyChoice::SansSerif],
                vec![FamilyChoice::SansSerif],
                vec![FamilyChoice::Serif],
                vec![FamilyChoice::Serif],
                vec![FamilyChoice::Monospace],
                vec![FamilyChoice::Monospace],
                vec![FamilyChoice::SansSerif],
            ],
            system_alone: Vec::new(),
            declared_faces: FxMap::default(),
            materialized: FxMap::default(),
        }
    }

    /// A catalog of exactly these font files' bytes, `sans` its sans-serif
    /// (fixtures: the pinned faces, nothing from the system).
    #[cfg(test)]
    pub(super) fn from_bytes(fonts: &[&[u8]], sans: &str) -> Self {
        let mut collection = fonts::empty_collection();
        for bytes in fonts {
            collection.register_fonts(Blob::new(Arc::new(bytes.to_vec())), None);
        }
        let mut catalog = Self::with_collection(collection, Arc::default(), "en-US");
        let generics = fonts::Generics {
            sans: sans.into(),
            ..fonts::Generics::default()
        };
        catalog.settle_generics(&generics);
        catalog
    }

    /// A catalog of exactly these font files, each face a lazily mapped
    /// blob as installed faces are (fixtures).
    #[cfg(test)]
    pub(super) fn from_files(paths: &[&std::path::Path], sans: &str) -> Self {
        let mut registry = Registry::default();
        for path in paths {
            registry.add(super::font_cache::scan([path]).0);
        }
        let mut catalog =
            Self::with_collection(registry.collection, Arc::new(registry.files), "en-US");
        let generics = fonts::Generics {
            sans: sans.into(),
            ..fonts::Generics::default()
        };
        catalog.settle_generics(&generics);
        catalog
    }

    /// Whether a glyph actually rendered from a colour bitmap strike.
    #[cfg(test)]
    pub(super) fn renders_color_bitmap(&mut self, key: GlyphKey) -> bool {
        self.render(key).is_some_and(|i| {
            matches!(i.source, Source::ColorBitmap(_))
                && i.content == swash::scale::image::Content::Color
        })
    }

    /// The same faces and plan families for another document language: its
    /// fallbacks (the Han face) follow the language.
    pub(super) fn with_locale(&self, locale: &str) -> Self {
        let mut next =
            Self::with_collection(self.fonts.collection.clone(), self.files.clone(), locale);
        #[cfg(target_os = "android")]
        next.use_density(self.density);
        next.families = self.families.clone();
        next.system_alone = self.system_alone.clone();
        next.declared_faces = self.declared_faces.clone();
        next.materialized = self.materialized.clone();
        next.sans = self.sans.clone();
        next
    }

    /// `sans-serif`: `EXACT_FONT`, else the configured family when it is
    /// installed, else the first installed of fontconfig's preference list
    /// (60-latin.conf) with the platform's own after it — the answer a
    /// browser gets from `fc-match sans-serif`. `monospace`: an installed
    /// fixed-pitch configured family, else a list, else any fixed-pitch
    /// upright family. `serif`: the configured one, else a list.
    fn settle_generics(&mut self, generics: &fonts::Generics) {
        let c = &mut self.fonts.collection;
        let sans = sans_family(c, &generics.sans, sans_preference(std::env::consts::OS));
        if let Some(name) = &sans {
            fonts::set_generic(c, GenericFamily::SansSerif, name);
            fonts::set_generic(c, GenericFamily::SystemUi, name);
            fonts::set_generic(c, GenericFamily::UiSansSerif, name);
            fonts::set_generic(c, GenericFamily::UiRounded, name);
        }
        if let Some(name) = monospace_family(
            c,
            &generics.mono,
            monospace_preference(std::env::consts::OS),
        ) {
            fonts::set_generic(c, GenericFamily::Monospace, &name);
            fonts::set_generic(c, GenericFamily::UiMonospace, &name);
        }
        let serif = if fonts::installed_family(c, &generics.serif) {
            Some(generics.serif.clone())
        } else {
            [
                "Times New Roman",
                "Noto Serif",
                "DejaVu Serif",
                "Liberation Serif",
                "Times",
                "Georgia",
            ]
            .into_iter()
            .find(|n| fonts::installed_family(c, n))
            .map(str::to_owned)
        };
        if let Some(name) = serif {
            fonts::set_generic(c, GenericFamily::Serif, &name);
            fonts::set_generic(c, GenericFamily::UiSerif, &name);
        }
        if let Some(name) = [
            "Noto Color Emoji",
            "Apple Color Emoji",
            "Segoe UI Emoji",
            "Twemoji",
        ]
        .into_iter()
        .find(|n| fonts::installed_family(c, n))
        {
            fonts::set_generic(c, GenericFamily::Emoji, name);
        }
        self.sans = sans.unwrap_or_default();
    }

    pub(super) fn for_assets(plan: &Plan, assets: &Assets) -> Self {
        Self::new().with_assets(plan, assets)
    }

    pub(super) fn with_assets(self, plan: &Plan, assets: &Assets) -> Self {
        let mut next = self;
        next.families = vec![Vec::new(); plan.stacks.len()];
        next.system_alone.clear();
        let mut registry = Registry::default();
        // Each declared family: its stack, alias, and faces (weight, italic).
        type Staged = Vec<(u16, bool, fontique::FontInfo)>;
        let mut declared: Vec<(usize, bool, String, Staged)> = Vec::new();
        // A file read whole (a selected generation's, an APK's) is read, and
        // decoded when WOFF2, once however many stacks name it.
        type Read = Option<Result<SourceInfo, exact_woff2::Error>>;
        let mut read: HashMap<&str, Read> = HashMap::new();
        for (stack_index, stack) in plan.stacks.iter().enumerate() {
            for member_id in stack.members.iter() {
                let member = plan.stack_member(member_id);
                if member.kind != StackMemberKind::Family {
                    next.families[stack_index].push(generic_choice(member.kind));
                    if member.kind == StackMemberKind::AppleSystem && stack.members.len == 1 {
                        next.system_alone.push(stack_index as u16);
                    }
                    continue;
                }
                let family_id = member.family.expect("validated family member");
                let family = plan.familie(family_id);
                if family.faces.len == 0 {
                    let name = plan.str(family.name);
                    if fonts::installed_family(&mut next.fonts.collection, name) {
                        next.families[stack_index].push(FamilyChoice::Declared(name.into()));
                    }
                    continue;
                }
                let alias = declared_alias(stack_index, family_id);
                let mut staged = Vec::new();
                let mut failed = false;
                for face_id in family.faces.iter() {
                    let face = plan.face(face_id);
                    let name = plan.str(face.source);
                    // A bundled file is mapped when it shapes, not read whole
                    // at boot; a selected generation's bytes are as verified.
                    // A WOFF2 file is read and decoded (LLP 1019 D5).
                    let source = match assets.path(name) {
                        Some(path) => registry.declared(&Arc::from(path.as_path())),
                        None => match read
                            .entry(name)
                            .or_insert_with(|| assets.read(name).map(fonts::bytes_source))
                        {
                            Some(source) => source.clone(),
                            None => {
                                failed = true;
                                break;
                            }
                        },
                    };
                    let source = match source {
                        Ok(source) => source,
                        Err(e) => {
                            eprintln!("[Fonts] font source `{name}` is refused: {e}");
                            failed = true;
                            break;
                        }
                    };
                    // One face per declared file; fontique admits it or not
                    // (a face no engine can scale is refused, LLP 1085.000 G2).
                    let Some(parsed) = fontique::FontInfo::from_source(source.clone(), 0) else {
                        failed = true;
                        break;
                    };
                    if face_count(&source) != Some(1) {
                        failed = true;
                        break;
                    }
                    let style = if face.italic {
                        FontStyle::Italic
                    } else {
                        FontStyle::Normal
                    };
                    // The face's `@font-face` descriptors (LLP 1019 D2): one
                    // weight pins `wght`, a range draws each request on it,
                    // and a width range does the same on `wdth`.
                    let stretch = |tenths: u16| f32::from(tenths) / 10.0;
                    let info = fontique::FontInfo::from_parts(
                        source,
                        0,
                        FontWidth::from_percentage(stretch(face.stretch_min)),
                        style,
                        FontWeight::new(f32::from(face.weight)),
                        parsed.axes(),
                        parsed.charmap_index(),
                    )
                    .with_declared_ranges(
                        (f32::from(face.weight), f32::from(face.weight_max)),
                        (stretch(face.stretch_min), stretch(face.stretch_max)),
                    );
                    staged.push((face.weight, face.italic, info));
                }
                if failed || staged.len() != family.faces.len as usize {
                    eprintln!(
                        "[Fonts] font.registration.failed: stack={stack_index} family={}",
                        family_id.0
                    );
                    continue;
                }
                let primary = next.families[stack_index].is_empty();
                next.families[stack_index].push(FamilyChoice::Declared(alias.clone()));
                declared.push((stack_index, primary, alias, staged));
            }
            if next.families[stack_index].is_empty() {
                next.families[stack_index].push(FamilyChoice::SansSerif);
            }
        }
        if !declared.is_empty() {
            let mut files = (*next.files).clone();
            files.extend(registry.files.drain());
            next.files = Arc::new(files);
            #[cfg(target_os = "android")]
            {
                next.layout =
                    super::android_advances::context(&next.files, next.density, &next.locale);
            }
            for (stack_index, primary, alias, staged) in declared {
                for (weight, italic, info) in staged.iter().filter(|_| primary) {
                    let face = match info.source().kind() {
                        SourceKind::Memory(blob) => FaceId {
                            blob: blob.id(),
                            index: info.index(),
                        },
                        _ => continue,
                    };
                    next.declared_faces
                        .insert((stack_index as u16, *weight, *italic), face);
                }
                next.fonts.collection.register_described(
                    &alias,
                    staged.into_iter().map(|(_, _, info)| info).collect(),
                );
            }
            // The plan's families join the last resort of every fallback list.
            super::fallback::configure(&mut next.fonts.collection, &next.locale.clone());
        }
        next
    }

    /// The face CSS font matching picks for a run's family, weight and
    /// style, as font data.
    pub(super) fn resolved_face(
        &mut self,
        family: u16,
        weight: u16,
        italic: bool,
        stretch: f32,
    ) -> Option<FontData> {
        let choices = self.choice(family);
        FamilyChoice::first_available(
            &choices,
            &mut self.fonts,
            Attributes::new(
                FontWidth::from_percentage(stretch),
                if italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                FontWeight::new(f32::from(weight)),
            ),
        )
    }

    /// The file and collection index for `family`/`weight`/`italic`/`stretch`,
    /// materializing in-memory app fonts once under `$HOME/.exact-fonts/` so
    /// native fields (`EditText`) and painted text open the same file (#2684).
    pub(super) fn resolved_face_file(
        &mut self,
        family: u16,
        weight: u16,
        italic: bool,
        stretch: f32,
    ) -> Option<(Arc<str>, u32)> {
        let font = self.resolved_face(family, weight, italic, stretch)?;
        self.materialize_file(&font)
    }

    /// The face CSS font matching picks for a run's family, weight and style.
    pub(super) fn resolved_face_id(
        &mut self,
        family: u16,
        weight: u16,
        italic: bool,
    ) -> Option<FaceId> {
        self.resolved_face(family, weight, italic, 100.0)
            .map(|f| FaceId::of(&f))
    }
    pub(super) fn declared_face_id(
        &self,
        family: u16,
        weight: u16,
        italic: bool,
    ) -> Option<FaceId> {
        self.declared_faces.get(&(family, weight, italic)).copied()
    }
    pub(super) fn face_count(&mut self) -> usize {
        let names = fonts::family_names(&mut self.fonts.collection);
        names
            .iter()
            .filter_map(|n| self.fonts.collection.family_by_name(n))
            .map(|f| f.fonts().len())
            .sum()
    }
    pub(super) fn normal_line_height(&mut self, run: &Run) -> f32 {
        let (ascent, descent, leading) = self.font_metrics(run);
        ascent + descent + leading
    }
    /// The first available face supplies the strut even when it has no Latin glyphs.
    pub(super) fn font_metrics(&mut self, run: &Run) -> FontMetrics {
        let key = (
            run.family,
            run.size.to_bits(),
            run.weight,
            run.italic,
            run.stretch.to_bits(),
        );
        if let Some(h) = self.normal.get(&key) {
            return *h;
        }
        let mut height = (run.size * 0.9, run.size * 0.3, 0.0);
        let font = self.resolved_face(run.family, run.weight, run.italic, run.stretch);
        if let Some(m) = font.and_then(|f| self.raw_metrics(&f)) {
            if m.units_per_em > 0 {
                let scale = run.size / m.units_per_em as f32;
                height = (m.ascent * scale, m.descent.abs() * scale, m.leading * scale);
            }
        }
        self.normal.insert(key, height);
        height
    }
    /// The run's own font's ascent, cap height, x-height and descent, in
    /// points: the root inline box's metrics `text-box-trim` cuts to (Inline
    /// Layout 3 §4.2), never a fallback's or an inline child's.
    /// The face is the one CSS font matching picks for the run, whatever
    /// characters it covers: a face with no Latin `x` is still its own root.
    pub(super) fn edge_metrics(&mut self, run: &Run) -> [f32; 4] {
        let font = self.resolved_face(run.family, run.weight, run.italic, run.stretch);
        match font.and_then(|f| self.raw_metrics(&f)) {
            Some(m) if m.units_per_em > 0 => {
                let scale = run.size / m.units_per_em as f32;
                [m.ascent, m.cap_height, m.x_height, m.descent.abs()].map(|v| v * scale)
            }
            _ => [
                run.size * 0.9,
                run.size * 0.7,
                run.size * 0.5,
                run.size * 0.3,
            ],
        }
    }
    /// Font decoration metrics in points: `(underline_below, stroke_size, strikeout_above)`.
    /// Zero for any metric the font omits so callers apply their fallback.
    pub(super) fn decoration_metrics(&mut self, run: &Run) -> (f32, f32, f32) {
        let font = self.resolved_face(run.family, run.weight, run.italic, run.stretch);
        match font.and_then(|f| self.raw_metrics(&f)) {
            Some(m) if m.units_per_em > 0 => {
                let scale = run.size / m.units_per_em as f32;
                let underline = if m.underline_offset < 0.0 {
                    -m.underline_offset * scale
                } else {
                    0.0
                };
                let stroke = if m.stroke_size > 0.0 {
                    m.stroke_size * scale
                } else {
                    0.0
                };
                let strike = if m.strikeout_offset > 0.0 {
                    m.strikeout_offset * scale
                } else if m.x_height > 0.0 {
                    m.x_height * scale * 0.5
                } else {
                    0.0
                };
                (underline, stroke, strike)
            }
            _ => (0.0, 0.0, 0.0),
        }
    }
    pub(super) fn choice(&self, family: u16) -> Vec<FamilyChoice> {
        self.families
            .get(family as usize)
            .cloned()
            .unwrap_or_else(|| vec![FamilyChoice::SansSerif])
    }
    /// `text` shaped alone in `run`'s style, unbroken (a probe, or a
    /// symbol text paints in a run's own face: an ellipsis, a hyphen).
    pub(super) fn shape_one(
        &mut self,
        run: &Run,
        text: &str,
        family: &[FamilyChoice],
    ) -> parley::Layout<u32> {
        let mut builder = self
            .layout
            .ranged_builder(&mut self.fonts, text, 1.0, false);
        shaping::push_style(&mut builder, run, 0..text.len(), 0, family);
        let mut layout = builder.build(text);
        layout.break_all_lines(None);
        layout
    }
    /// A face's own vertical metrics, unscaled (swash's, as cosmic-text
    /// read them), once per face. Negative line gaps clamp to zero, as Chrome does.
    pub(super) fn raw_metrics(&mut self, font: &FontData) -> Option<shaping::RawFontMetrics> {
        let id = FaceId::of(font);
        if let Some(m) = self.raw.get(&id) {
            return *m;
        }
        #[cfg(test)]
        shaping::count_font_lookup();
        let m = swash::FontRef::from_index(font.data.data(), font.index as usize).map(|f| {
            let m = f.metrics(&[]);
            shaping::RawFontMetrics {
                units_per_em: m.units_per_em,
                ascent: m.ascent,
                descent: m.descent,
                leading: m.leading.max(0.0),
                cap_height: m.cap_height,
                x_height: m.x_height,
                underline_offset: m.underline_offset,
                strikeout_offset: m.strikeout_offset,
                stroke_size: m.stroke_size,
            }
        });
        // An older OS/2 table has no cap or x height: the top of `H` and of
        // `x`, as browsers read them then.
        let m = m.map(|mut m| {
            let top = |ch| glyph_top(font.data.data(), font.index, ch);
            if m.cap_height <= 0.0 {
                m.cap_height = top('H').unwrap_or(m.ascent);
            }
            if m.x_height <= 0.0 {
                m.x_height = top('x').unwrap_or(m.units_per_em as f32 / 2.0);
            }
            m
        });
        self.raw.insert(id, m);
        m
    }
    /// The slot that names `key`'s face in glyph cache keys.
    pub(super) fn slot(&mut self, font: &FontData, key: &FaceKey) -> u32 {
        if let Some(slot) = self.slots.get(key) {
            return *slot;
        }
        let slot = self.faces.len() as u32;
        self.faces.push((font.clone(), key.clone()));
        self.slots.insert(key.clone(), slot);
        slot
    }
    fn render(&mut self, key: GlyphKey) -> Option<swash::scale::image::Image> {
        let (font, face) = self.faces.get(key.slot as usize)?;
        let font_ref = swash::FontRef::from_index(font.data.data(), font.index as usize)?;
        // Named by the face, not by `from_index`'s fresh key: swash keeps a
        // face's scaler state and hinting instance under the id it is given,
        // and a new key per glyph built both again (the font's hinting
        // programs run again) for every glyph rasterized.
        let mut scaler = self
            .scale
            .builder_with_id(font_ref, scaler_id(font))
            .size(f32::from_bits(key.size_bits))
            .hint(true)
            .normalized_coords(face.coords.iter().copied())
            .build();
        let bin = |b: u8| f32::from(b) * 0.25;
        Render::new(&[
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Outline,
        ])
        .format(Format::Alpha)
        .offset(Vector::new(bin(key.x_bin), bin(key.y_bin)))
        .transform(
            face.skew
                .then(|| ZenoTransform::skew(Angle::from_degrees(14.0), Angle::from_degrees(0.0))),
        )
        .render(&mut scaler, key.glyph)
    }
    /// A glyph image's placement, rendered once per key and kept.
    pub(super) fn placement(&mut self, key: GlyphKey) -> Option<Placement> {
        if let Some(p) = self.placements.get(&key) {
            return *p;
        }
        let p = self.render(key).map(|img| Placement {
            left: img.placement.left,
            top: img.placement.top,
            width: img.placement.width,
            height: img.placement.height,
        });
        if self.placements.len() > 8192 {
            self.placements.clear();
        }
        self.placements.insert(key, p);
        p
    }
    /// A placement rendered and not kept (the ink index's extra phases).
    pub(super) fn placement_uncached(&mut self, key: GlyphKey) -> Option<Placement> {
        if let Some(p) = self.placements.get(&key) {
            return *p;
        }
        self.render(key).map(|img| Placement {
            left: img.placement.left,
            top: img.placement.top,
            width: img.placement.width,
            height: img.placement.height,
        })
    }
    /// A placement rendered fresh, never kept or read from the kept ones.
    #[cfg(test)]
    pub(super) fn render_placement(&mut self, key: GlyphKey) -> Option<Placement> {
        self.render(key).map(|img| Placement {
            left: img.placement.left,
            top: img.placement.top,
            width: img.placement.width,
            height: img.placement.height,
        })
    }
    /// The kept placements (test inspection).
    #[cfg(test)]
    pub(super) fn placements(&mut self) -> &mut FxMap<GlyphKey, Option<Placement>> {
        &mut self.placements
    }
    pub(super) fn has_placement(&self, key: &GlyphKey) -> bool {
        self.placements.contains_key(key)
    }
    pub(super) fn glyph(&mut self, key: GlyphKey, color: [u8; 4]) -> Option<Rc<Glyph>> {
        let color_bits = u32::from_be_bytes(color);
        if let Some(g) = self.glyphs.get(&(key, color_bits)) {
            return g.clone();
        }
        if self.glyphs.len() > 8192 {
            self.glyphs.clear();
        }
        let image = self.render(key);
        // A drawn glyph's placement is the ink index's too.
        if self.placements.len() > 8192 {
            self.placements.clear();
        }
        self.placements.insert(
            key,
            image.as_ref().map(|img| Placement {
                left: img.placement.left,
                top: img.placement.top,
                width: img.placement.width,
                height: img.placement.height,
            }),
        );
        let glyph = image.and_then(|img| {
            let (w, h) = (img.placement.width, img.placement.height);
            if w == 0 || h == 0 {
                return None;
            }
            let [r, g, b, a] = color;
            let mut data = Vec::with_capacity((w * h * 4) as usize);
            use swash::scale::image::Content;
            match img.content {
                Content::Mask => {
                    for &m in &img.data {
                        let alpha = (m as u32 * a as u32 / 255) as u8;
                        data.extend_from_slice(&premultiply(r, g, b, alpha));
                    }
                }
                Content::SubpixelMask => {
                    for px in img.data.as_chunks::<4>().0 {
                        let m = px[0].max(px[1]).max(px[2]);
                        let alpha = (m as u32 * a as u32 / 255) as u8;
                        data.extend_from_slice(&premultiply(r, g, b, alpha));
                    }
                }
                Content::Color => {
                    for px in img.data.as_chunks::<4>().0 {
                        let alpha = (px[3] as u32 * a as u32 / 255) as u8;
                        data.extend_from_slice(&premultiply(px[0], px[1], px[2], alpha));
                    }
                }
            }
            let pixmap = Pixmap::from_vec(data, IntSize::from_wh(w, h)?)?;
            Some(Rc::new(Glyph {
                pixmap,
                left: img.placement.left,
                top: img.placement.top,
            }))
        });
        self.glyphs.insert((key, color_bits), glyph.clone());
        glyph
    }
    /// The file and collection index a face was registered from (a platform
    /// painter loads it by path; LLP 1076 §3.3).
    pub(super) fn file(&self, font: &FontData) -> Option<(Arc<str>, u32)> {
        self.files
            .get(&font.data.id())
            .map(|p| (p.clone(), font.index))
    }

    /// Like [`Self::file`], materializing an in-memory font blob (e.g. an
    /// Android APK/OTA app font) once to `$HOME/.exact-fonts/<hash>.ttf` so
    /// both Canvas text and native `EditText` fields can load it by path (#2684).
    pub(super) fn materialize_file(&mut self, font: &FontData) -> Option<(Arc<str>, u32)> {
        let blob = font.data.id();
        if let Some(path) = self.files.get(&blob) {
            return Some((path.clone(), font.index));
        }
        if let Some(path) = self.materialized.get(&blob) {
            return path.clone().map(|p| (p, font.index));
        }
        let bytes = font.data.data();
        let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
        });
        let dir = std::path::Path::new(&std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
            .join(".exact-fonts");
        let path = dir.join(format!("{hash:016x}.ttf"));
        let ok = path.exists() || {
            let tmp = dir.join(format!("{hash:016x}.{}.tmp", std::process::id()));
            std::fs::create_dir_all(&dir).is_ok()
                && std::fs::write(&tmp, bytes).is_ok()
                && (std::fs::rename(&tmp, &path).is_ok() || {
                    let _ = std::fs::remove_file(&tmp);
                    path.exists()
                })
        };
        let path: Option<Arc<str>> = ok.then(|| Arc::from(path.to_string_lossy().as_ref()));
        self.materialized.insert(blob, path.clone());
        path.map(|p| (p, font.index))
    }
    /// Drop Parley's scratch after a giant paragraph: it keeps its high-water
    /// allocations (about 50 MiB after a 1 MiB paragraph; the storage
    /// spike), and a new one costs about 60 µs.
    pub(super) fn release_scratch(&mut self, text_bytes: usize) {
        if text_bytes >= 256 * 1024 {
            #[cfg(target_os = "android")]
            {
                self.layout =
                    super::android_advances::context(&self.files, self.density, &self.locale);
            }
            #[cfg(not(target_os = "android"))]
            {
                self.layout = super::sa_breaks::layout_context(&self.locale);
            }
        }
    }
}

/// The id swash's scale context keeps a face's scaler state under: its
/// blob (one per file or byte buffer) and its index in a collection.
pub(crate) fn scaler_id(font: &FontData) -> [u64; 2] {
    [font.data.id(), u64::from(font.index)]
}

/// The installed face a generic member is drawn in (a family member is
/// chosen by its name, before this).
fn generic_choice(kind: StackMemberKind) -> FamilyChoice {
    match kind {
        StackMemberKind::UiSerif | StackMemberKind::Serif => FamilyChoice::Serif,
        StackMemberKind::UiMonospace | StackMemberKind::Monospace => FamilyChoice::Monospace,
        StackMemberKind::SystemUi
        | StackMemberKind::AppleSystem
        | StackMemberKind::UiSansSerif
        | StackMemberKind::SansSerif
        | StackMemberKind::UiRounded
        | StackMemberKind::Family => FamilyChoice::SansSerif,
    }
}

/// How many faces a declared file holds (one is what a declaration names).
fn face_count(source: &SourceInfo) -> Option<usize> {
    let SourceKind::Memory(blob) = source.kind() else {
        return None;
    };
    Some(swash::FontDataRef::new(blob.data())?.len())
}

/// The installed family `sans-serif` should mean: `EXACT_FONT`, else the
/// configured default when it is installed, else the first present of
/// `preferred`.
fn sans_family(
    c: &mut fontique::Collection,
    configured: &str,
    preferred: &[&str],
) -> Option<String> {
    if let Ok(name) = std::env::var("EXACT_FONT") {
        if fonts::installed_family(c, &name) {
            return Some(name);
        }
        eprintln!("exact: EXACT_FONT {name} is not an installed family");
    }
    if fonts::installed_family(c, configured) {
        return Some(configured.to_owned());
    }
    preferred
        .iter()
        .find(|n| fonts::installed_family(c, n))
        .map(|n| n.to_string())
}

/// The families `sans-serif` prefers on `os` (`std::env::consts::OS`), first
/// present wins. Windows: its UI font, Segoe UI Variable on Windows 11 and
/// Segoe UI on Windows 10 (LLP 1115.004 D6.1), whose `opsz` then follows the
/// size as for any face with the axis (`shaping.rs`). The file's typographic
/// family is "Segoe UI Variable"; "Segoe UI Variable Text" is its text
/// instance's legacy family, should a face carry only that. Elsewhere,
/// fontconfig's preference list for `sans-serif` (60-latin.conf) with the
/// platform's own families after it.
fn sans_preference(os: &str) -> &'static [&'static str] {
    match os {
        "windows" => &[
            "Segoe UI Variable",
            "Segoe UI Variable Text",
            "Segoe UI",
            "Arial",
            "Verdana",
        ],
        "macos" => &["Helvetica Neue", "Helvetica", "Arial", "Verdana"],
        _ => &[
            "Noto Sans",
            "DejaVu Sans",
            "Verdana",
            "Arial",
            "Liberation Sans",
            "Nimbus Sans",
            "Cantarell",
            "Ubuntu",
            "Roboto",
            "Segoe UI",
        ],
    }
}

/// Keep a configured monospace generic when installed and fixed-pitch.
/// Otherwise choose a real monospace family before fallback: an absent
/// `Courier New` on a minimal Linux image could select an oblique face even
/// for normal code. Font matching within the family then owns style/weight.
fn monospace_family(
    c: &mut fontique::Collection,
    configured: &str,
    preferred: &[&str],
) -> Option<String> {
    if fonts::monospaced(c, configured) {
        return Some(configured.to_owned());
    }
    preferred
        .iter()
        .find(|name| fonts::monospaced(c, name))
        .map(|name| name.to_string())
        .or_else(|| {
            fonts::family_names(c)
                .into_iter()
                .find(|name| fonts::monospaced(c, name))
        })
}

/// The families `monospace` prefers on `os` (`std::env::consts::OS`), first
/// fixed-pitch one present wins. Android's is Droid Sans Mono, the face its
/// `fonts.xml` names `monospace` (`Typeface.MONOSPACE`); without it the scan
/// of every family finds Cutive Mono, its `serif-monospace`, first.
fn monospace_preference(os: &str) -> &'static [&'static str] {
    match os {
        "windows" => &[
            "Cascadia Mono",
            "Consolas",
            "Noto Sans Mono",
            "DejaVu Sans Mono",
            "Liberation Mono",
            "Menlo",
            "Monaco",
            "Courier New",
        ],
        "android" => &["Droid Sans Mono", "Noto Sans Mono"],
        _ => &[
            "Noto Sans Mono",
            "DejaVu Sans Mono",
            "Liberation Mono",
            "Menlo",
            "Monaco",
            "Courier New",
        ],
    }
}

impl FamilyChoice {
    pub(crate) fn first_available(
        families: &[Self],
        fonts: &mut FontContext,
        attributes: Attributes,
    ) -> Option<FontData> {
        let mut query = fonts.collection.query(&mut fonts.source_cache);
        query.set_families(families.iter().map(Self::family_query));
        query.set_attributes(attributes);
        let mut found = None;
        query.matches_with(|font| {
            found = Some(FontData::new(font.blob.clone(), font.index));
            QueryStatus::Stop
        });
        found
    }

    /// The authored families in Parley's shaping order.
    pub(crate) fn stack(families: &[Self]) -> parley::FontFamily<'_> {
        match families {
            [family] => parley::FontFamily::Single(family.family_name()),
            _ => parley::FontFamily::List(families.iter().map(Self::family_name).collect()),
        }
    }
    fn family_name(&self) -> parley::FontFamilyName<'_> {
        use parley::FontFamilyName;
        match self {
            FamilyChoice::SansSerif => FontFamilyName::Generic(GenericFamily::SansSerif),
            FamilyChoice::Serif => FontFamilyName::Generic(GenericFamily::Serif),
            FamilyChoice::Monospace => FontFamilyName::Generic(GenericFamily::Monospace),
            FamilyChoice::Declared(name) => FontFamilyName::named(name),
        }
    }
    /// The family as a fontique query names it.
    pub(crate) fn family_query(&self) -> QueryFamily<'_> {
        match self {
            FamilyChoice::SansSerif => QueryFamily::Generic(GenericFamily::SansSerif),
            FamilyChoice::Serif => QueryFamily::Generic(GenericFamily::Serif),
            FamilyChoice::Monospace => QueryFamily::Generic(GenericFamily::Monospace),
            FamilyChoice::Declared(name) => QueryFamily::Named(name),
        }
    }
}

pub(super) fn declared_alias(stack: usize, family: exact_plan::FamiliesId) -> String {
    format!("ExactPlanStack{stack}Family{}", family.0)
}

/// The top of a character's glyph above the baseline, in font units.
fn glyph_top(data: &[u8], index: u32, ch: char) -> Option<f32> {
    use skrifa::MetadataProvider;
    let font = skrifa::FontRef::from_index(data, index).ok()?;
    let glyph = font.charmap().map(ch)?;
    let metrics = font.glyph_metrics(
        skrifa::instance::Size::unscaled(),
        skrifa::instance::LocationRef::default(),
    );
    metrics.bounds(glyph).map(|b| b.y_max).filter(|y| *y > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTER: &[u8] = include_bytes!("../../tests/fonts/Inter-Regular.ttf");
    const MONO: &[u8] = include_bytes!("../../tests/fonts/JetBrainsMono-Regular.ttf");

    #[test]
    fn windows_sans_is_its_ui_font_before_arial() {
        let windows = sans_preference("windows");
        let at = |name| windows.iter().position(|n| *n == name).unwrap();
        assert_eq!(windows[0], "Segoe UI Variable");
        assert!(at("Segoe UI") < at("Arial"));
        assert_eq!(sans_preference("linux")[0], "Noto Sans");
    }

    #[test]
    fn sans_is_the_first_installed_preference_when_none_is_configured() {
        let mut c = fonts::empty_collection();
        c.register_fonts(Blob::new(Arc::new(INTER.to_vec())), None);
        let sans = sans_family(&mut c, "", &["Segoe UI Variable", "Inter", "Arial"]);
        assert_eq!(sans.as_deref(), Some("Inter"));
    }

    #[test]
    fn android_monospace_is_its_system_monospace() {
        assert_eq!(monospace_preference("android")[0], "Droid Sans Mono");
        assert_eq!(monospace_preference("windows")[0], "Cascadia Mono");
        assert_eq!(monospace_preference("linux")[0], "Noto Sans Mono");
    }

    #[test]
    fn monospace_is_the_first_fixed_pitch_preference() {
        let mut c = fonts::empty_collection();
        c.register_fonts(Blob::new(Arc::new(INTER.to_vec())), None);
        c.register_fonts(Blob::new(Arc::new(MONO.to_vec())), None);
        let mono = monospace_family(&mut c, "", &["Inter", "JetBrains Mono"]);
        assert_eq!(mono.as_deref(), Some("JetBrains Mono"));
    }
}
