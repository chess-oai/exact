//! The page's facts that are not media features: whether any of it can be
//! seen (the Page Visibility API), whether the device believes it is online
//! (`navigator.onLine`), whether a share sheet exists
//! (`navigator.share`), whether it takes files and an element's picture
//! (LLP 1125 D12), and whether the document pickers do
//! (`showOpenFilePicker`: studio diary R31, where a picker that closes with
//! nothing cannot say whether the person cancelled or the browser has
//! none), whether the page's window has the system's focus
//! (`document.hasFocus()`, #114), how the browser loaded the page
//! (Navigation Timing's `type`), and whether the page is put away in, and
//! how often it came back from, the back/forward cache (`pagehide` and
//! `pageshow` with `persisted`), the window's name (`window.name`,
//! fixed at launch: [`crate::time::Launch`]), whether a picture of the page has
//! been presented (`presented`, kept apart from the wire's bits, which are all
//! taken), and the document's language and writing direction (`lang`, `dir`:
//! HTML's `<html lang dir>`). The host observes them; the app reads them
//! by field name from one reserved source. The word also carries the
//! device's GPU tier, which an app reads as `exactViewport().gpuTier`.
//! @ref LLP 1069.000 D2, D6; LLP 1003.001 D9; LLP 1069.003 D5; LLP 1069.010 D2, D8; LLP 1125 D12; LLP 1139.003 D2

use exact_plan::Value;

/// Reserved resource source, answered before the app data seam.
pub const SOURCE: &str = "exactPage";
/// Fields an app may declare, filled by name.
pub const FIELDS: &[&str] = &[
    "platform",
    "visibilityState",
    "frozen",
    "onLine",
    "canShare",
    "canShareFiles",
    "canSharePictures",
    "canOpenFiles",
    "pictureInPictureEnabled",
    "hasFocus",
    "navigationType",
    "persisted",
    "restores",
    "iframePartition",
    "name",
    "presented",
    "lang",
    "dir",
];

/// The executor that owns the page. A renderer producing a web document runs
/// as Web even when its process is native.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Platform {
    /// The Android reader.
    Android,
    /// An iOS app, including one running in a simulator.
    Ios,
    /// The Linux painted host, including its headless driver.
    Linux,
    /// An AppKit app.
    Macos,
    /// The terminal presenter on any operating system.
    Terminal,
    /// An Apple TV app.
    Tvos,
    /// A web page, including its server render.
    Web,
    /// The Windows painted host.
    Windows,
    /// A watchOS app.
    Watchos,
    /// A bare runner, as used by the Contract bake.
    Headless,
}

/// The keyboard notation used by a reader. A server has no keyboard.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keyboard {
    /// Rendering before the reader is known.
    #[default]
    Unknown,
    /// Apple modifier and key glyphs.
    Apple,
    /// Windows key names.
    Windows,
    /// Linux desktop key names.
    Linux,
    /// Android hardware keyboard key names.
    Android,
}

impl Keyboard {
    /// The browser supplies this code at launch. A server has no keyboard.
    pub fn from_code(code: u32) -> Self {
        match code {
            1 => Self::Apple,
            2 => Self::Windows,
            3 => Self::Linux,
            4 => Self::Android,
            _ => Self::Unknown,
        }
    }
}

impl Platform {
    pub(crate) fn keyboard(self) -> Keyboard {
        match self {
            Self::Ios | Self::Macos | Self::Tvos | Self::Watchos => Keyboard::Apple,
            Self::Android => Keyboard::Android,
            Self::Windows => Keyboard::Windows,
            Self::Linux => Keyboard::Linux,
            Self::Terminal if cfg!(target_vendor = "apple") => Keyboard::Apple,
            Self::Terminal if cfg!(windows) => Keyboard::Windows,
            Self::Terminal => Keyboard::Linux,
            Self::Web => crate::time::launch_keyboard(),
            Self::Headless => Keyboard::Unknown,
        }
    }

    /// The Contract value of `exactPage().platform`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Terminal => "terminal",
            Self::Tvos => "tvos",
            Self::Web => "web",
            Self::Windows => "windows",
            Self::Watchos => "watchos",
            Self::Headless => "headless",
        }
    }

    /// Parse a platform name as `exactPage().platform` reports it.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "android" => Some(Self::Android),
            "ios" => Some(Self::Ios),
            "linux" => Some(Self::Linux),
            "macos" => Some(Self::Macos),
            "terminal" => Some(Self::Terminal),
            "tvos" => Some(Self::Tvos),
            "web" => Some(Self::Web),
            "windows" => Some(Self::Windows),
            "watchos" => Some(Self::Watchos),
            "headless" => Some(Self::Headless),
            _ => None,
        }
    }

    /// Supply the executor before the runner evaluates its first resource.
    pub fn boot<T>(self, boot: impl FnOnce() -> T) -> T {
        struct Restore(Platform);
        impl Drop for Restore {
            fn drop(&mut self) {
                BOOT_PLATFORM.set(self.0);
            }
        }
        let _restore = Restore(BOOT_PLATFORM.replace(self));
        boot()
    }

    pub(crate) fn at_boot() -> Self {
        BOOT_PLATFORM.get()
    }
}

/// The real host executor and the platform reported to Contract code (`exactPage().platform` and `formatShortcut`).
/// Under `prefer platform` they differ while host-side behavior (`drag_files`, native tab navigation) stays on `host`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BootPlatform {
    pub(crate) host: Platform,
    pub(crate) page: Platform,
}

impl BootPlatform {
    pub(crate) fn resolve() -> Result<Self, crate::RunnerError> {
        let host = Platform::at_boot();
        let preferred = match crate::time::launch_platform() {
            Some(platform) => Some(platform),
            None => agent_platform().map_err(crate::RunnerError::InvalidPlatform)?,
        };
        Ok(Self {
            host,
            page: preferred.unwrap_or(host),
        })
    }

    pub(crate) fn effective_keyboard() -> Keyboard {
        let platform = crate::time::launch_platform()
            .or_else(|| agent_platform().ok().flatten())
            .unwrap_or_else(Platform::at_boot);
        platform.keyboard()
    }
}

pub(crate) fn agent_platform() -> Result<Option<Platform>, String> {
    if !crate::agent::carried() {
        return Ok(None);
    }
    let Ok(value) = std::env::var("EXACT_AGENT_PLATFORM") else {
        return Ok(None);
    };
    if value.is_empty() {
        return Ok(None);
    }
    Platform::from_name(&value).map(Some).ok_or_else(|| {
        format!(
            "EXACT_AGENT_PLATFORM: unknown platform {value:?}; choose from android, ios, linux, macos, terminal, tvos, web, windows, watchos, headless"
        )
    })
}

std::thread_local! {
    static BOOT_PLATFORM: std::cell::Cell<Platform> = const { std::cell::Cell::new(Platform::Headless) };
    static AWAITS_PRESENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DEFER_COVERED_ROUTES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DEFER_MEDIA: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Defer covered route subtrees on boots run inside `boot` (LLP 1038: `render=build`
/// builds only routes visible at the launch location and marks covered routes unbuilt).
pub fn defer_covered_routes<R>(on: bool, boot: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            DEFER_COVERED_ROUTES.set(self.0);
        }
    }
    let _restore = Restore(DEFER_COVERED_ROUTES.replace(on));
    boot()
}

pub(crate) fn defer_covered_routes_at_boot() -> bool {
    DEFER_COVERED_ROUTES.get()
}

/// Skip `Plan.media` style evaluation on boots run inside `boot` when the page's
/// stylesheet carries `@media` rules selected by `data-exact-media`.
pub fn defer_media<R>(on: bool, boot: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            DEFER_MEDIA.set(self.0);
        }
    }
    let _restore = Restore(DEFER_MEDIA.replace(on));
    boot()
}

pub(crate) fn defer_media_at_boot() -> bool {
    DEFER_MEDIA.get()
}

/// Whether the runners this thread makes from now on are a host's that
/// presents pictures: their page's `presented` is false until the host hears
/// the present of its first picture ([`crate::Runner::page_presented`]). Not
/// (the default: the agent's clock, headless Linux, the render host, a
/// test), nothing will ever present, and it is true from the first commit.
/// Returns what it was, for a host that sets it around one boot.
pub fn set_awaits_present(on: bool) -> bool {
    AWAITS_PRESENT.with(|a| a.replace(on))
}

/// `exactPage().presented`: whether the host heard the present of the
/// page's first picture, and what `prefer presented` holds it at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Presented {
    /// The latch: set once a world, never cleared within it.
    pub seen: bool,
    /// `prefer presented` (LLP 1069.000 D6): stands in for the latch.
    pub preferred: Option<bool>,
}

impl Presented {
    /// A new runner's: false where its host presents, else true.
    pub(crate) fn at_boot() -> Self {
        Self {
            seen: !AWAITS_PRESENT.with(std::cell::Cell::get),
            preferred: None,
        }
    }

    /// What the app reads.
    pub fn value(self) -> bool {
        self.preferred.unwrap_or(self.seen)
    }
}

/// `navigationType`'s words, by their wire code (bits 5–6): the web's
/// `PerformanceNavigationTiming.type`, or none where the app is no page a
/// browser loaded (a native app's launch).
pub const NAVIGATION_TYPES: [&str; 4] = ["", "navigate", "reload", "back_forward"];

/// The GPU tier's words, by their wire code (bits 11–12; 3 reads `low`).
pub const GPU_TIERS: [&str; 4] = ["high", "mid", "low", "low"];

/// What the host last said. The default is the bake's answer: a visible,
/// online page with focus and no share sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    /// `document.visibilityState == "hidden"`: nothing of the page can be
    /// seen. A window behind another is still visible.
    pub hidden: bool,
    /// Whether the app runs in the background, where the host says so
    /// apart from `hidden` (LLP 1133.025 D11 item 7): a desktop host tells
    /// `false` for a window that is not showing while the person is at the
    /// machine (a menu-bar app, a window closed to the Dock), and `true`
    /// only for a wake or a headless session. `None` where the host does
    /// not tell them apart (iOS, Android, the web), which reads `hidden`.
    pub background: Option<bool>,
    /// `navigator.onLine`: says as little as the web's; `true` promises no
    /// origin can be reached.
    pub on_line: bool,
    /// `typeof navigator.share === "function"` (LLP 1069.003 D5).
    pub can_share: bool,
    /// `share(files=[…])` takes `app:/` files: Apple's sheets, and a
    /// browser whose `navigator.canShare({files})` is true (LLP 1125 D12).
    pub can_share_files: bool,
    /// `share(files=["#id"])` takes an element's picture: iOS and macOS,
    /// never the web (LLP 1125 D12).
    pub can_share_pictures: bool,
    /// `typeof showOpenFilePicker === "function"`: `showOpenFilePicker` and
    /// `showDirectoryPicker` open a document in place, where without them
    /// they refuse with `cancel` (LLP 1069.010 D2; a Mac and an iPhone
    /// have them, Linux, Firefox and Safari do not). Save always works: a
    /// browser without its picker downloads.
    pub can_open_files: bool,
    /// The native reader offers the URL video PiP command (LLP 1042 §9.3).
    /// Android supplies this at boot, outside the packed page transition bits.
    pub picture_in_picture_enabled: bool,
    /// An `iframe`'s `partition` is honoured: its guest is a top-level page
    /// with that partition's storage, so the app chooses its fallback before
    /// a frame mounts (Apple; never the web, LLP 1020.002 D1).
    pub iframe_partition: bool,
    /// `document.hasFocus()`: the page's window is the one the system's
    /// keyboard focus is in (window `focus` and `blur` move it). A visible
    /// window behind another's has no focus; a hidden page never has it.
    pub has_focus: bool,
    /// How the browser loaded the page, for its whole life, as an index
    /// into [`NAVIGATION_TYPES`] (0 where no browser loaded it).
    pub navigation: u8,
    /// The host has backgrounded the app and will stop its ordinary work,
    /// until execution resumes. Gated resources and sequences stop in the
    /// transition commit (LLP 1069.000 D2; LLP 1125 D4).
    pub frozen: bool,
    /// The page is put away, kept whole, as the back/forward cache keeps
    /// one: from its `pagehide` with `persisted` true until its `pageshow`.
    /// A Mac window hidden by its close (LLP 1069.010 D8); a minimized or
    /// covered one is only hidden.
    pub persisted: bool,
    /// How many times this launch the page came back from being put away:
    /// its `pageshow` events with `persisted` true. Counted modulo 2^16.
    pub restores: u16,
    /// The device's GPU tier as an index into [`GPU_TIERS`]: chosen once,
    /// before the GPU device is made, from the adapter's facts or the
    /// screen's class; `high` (0) under the agent until `prefer gpu-tier`
    /// (LLP 1139.003 D2). Read as `exactViewport().gpuTier`.
    pub gpu_tier: u8,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            hidden: false,
            background: None,
            on_line: true,
            can_share: false,
            can_share_files: false,
            can_share_pictures: false,
            can_open_files: false,
            picture_in_picture_enabled: false,
            iframe_partition: false,
            has_focus: true,
            navigation: 0,
            frozen: false,
            persisted: false,
            restores: 0,
            gpu_tier: 0,
        }
    }
}

impl Page {
    /// The hosts' wire form: bit 0 hidden, bit 1 offline, bit 2 can share,
    /// bit 3 can open files, bit 4 without focus, bits 5–6 the navigation
    /// type, bit 7 frozen, bit 8 shares files, bit 9 shares
    /// an element's picture, bit 10 put away (`persisted`), bits 11–12 the
    /// GPU tier (0 high, 1 mid, 2 low), bit 13 an `iframe`'s `partition`
    /// honoured, bit 14 the host tells `background` and bit 15 its value,
    /// bits 16–31 the restores; other bits
    /// are ignored. Zero is visible, online, focused, no share sheet, no
    /// pickers, no navigation, never put away, a `high` GPU tier.
    pub fn from_bits(bits: u32) -> Self {
        Self {
            hidden: bits & 1 != 0,
            background: (bits & (1 << 14) != 0).then_some(bits & (1 << 15) != 0),
            on_line: bits & 2 == 0,
            can_share: bits & 4 != 0,
            can_open_files: bits & 8 != 0,
            picture_in_picture_enabled: false,
            has_focus: bits & 16 == 0,
            navigation: ((bits >> 5) & 3) as u8,
            frozen: bits & 128 != 0,
            can_share_files: bits & 256 != 0,
            can_share_pictures: bits & 512 != 0,
            persisted: bits & 1024 != 0,
            gpu_tier: ((bits >> 11) & 3) as u8,
            iframe_partition: bits & (1 << 13) != 0,
            restores: (bits >> 16) as u16,
        }
    }

    /// The inverse of [`Page::from_bits`].
    pub fn bits(self) -> u32 {
        u32::from(self.hidden)
            | (u32::from(!self.on_line) << 1)
            | (u32::from(self.can_share) << 2)
            | (u32::from(self.can_open_files) << 3)
            | (u32::from(!self.has_focus) << 4)
            | (u32::from(self.navigation & 3) << 5)
            | (u32::from(self.frozen) << 7)
            | (u32::from(self.can_share_files) << 8)
            | (u32::from(self.can_share_pictures) << 9)
            | (u32::from(self.persisted) << 10)
            | (u32::from(self.gpu_tier & 3) << 11)
            | (u32::from(self.iframe_partition) << 13)
            | self.background.map_or(0, |b| 1 << 14 | u32::from(b) << 15)
            | (u32::from(self.restores) << 16)
    }

    /// Whether the app runs in the background: what the host told, else
    /// whether the page is hidden. Admission's `"foreground"`, the package
    /// context's `foreground` and the sampled sources' pause read it; Page
    /// Visibility reads `hidden` (LLP 1133.025 D11 item 7).
    pub fn in_background(self) -> bool {
        self.background.unwrap_or(self.hidden)
    }

    /// The GPU tier's word: `low`, `mid` or `high`.
    pub fn gpu_tier(&self) -> &'static str {
        GPU_TIERS[usize::from(self.gpu_tier & 3)]
    }

    /// How the browser loaded the page, the web's word, or `""` in a
    /// native app.
    pub fn navigation_type(&self) -> &'static str {
        NAVIGATION_TYPES[usize::from(self.navigation & 3)]
    }

    /// `"visible"` or `"hidden"`, the web's words.
    pub fn visibility_state(self) -> &'static str {
        if self.hidden {
            "hidden"
        } else {
            "visible"
        }
    }

    /// Fill a declared field; unknown names are refused.
    pub fn field(self, name: &str) -> Option<Value> {
        match name {
            "visibilityState" => Some(Value::str(self.visibility_state())),
            "frozen" => Some(Value::Bool(self.frozen)),
            "onLine" => Some(Value::Bool(self.on_line)),
            "canShare" => Some(Value::Bool(self.can_share)),
            "canShareFiles" => Some(Value::Bool(self.can_share_files)),
            "canSharePictures" => Some(Value::Bool(self.can_share_pictures)),
            "pictureInPictureEnabled" => Some(Value::Bool(self.picture_in_picture_enabled)),
            "canOpenFiles" => Some(Value::Bool(self.can_open_files)),
            "hasFocus" => Some(Value::Bool(self.has_focus)),
            "navigationType" => Some(Value::str(self.navigation_type())),
            "persisted" => Some(Value::Bool(self.persisted)),
            "restores" => Some(Value::Number(f64::from(self.restores))),
            "iframePartition" => Some(Value::Bool(self.iframe_partition)),
            _ => None,
        }
    }
}

/// Closed sets of host answers for `exactPage()` string fields.
pub fn field_answers(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "platform" => &[
            "android", "ios", "linux", "macos", "terminal", "tvos", "web", "windows", "watchos",
            "headless",
        ],
        "visibilityState" => &["visible", "hidden"],
        "navigationType" => &NAVIGATION_TYPES,
        "dir" => &["ltr", "rtl"],
        _ => return None,
    })
}

/// Validate an `exactPage()` resource's arguments, field types, and enum
/// coverage before boot, including gated (`when`) readers.
pub fn validate_resource(
    plan: &exact_plan::Plan,
    row: &exact_plan::ResourcesRow,
) -> Result<(), crate::RunnerError> {
    use crate::{DataError, RunnerError};
    use exact_plan::TypeKind;
    let resource = plan.str(row.name).to_string();
    if row.args.len > 0 {
        return Err(RunnerError::Data {
            resource,
            error: DataError::BadArguments(format!("{SOURCE} takes no arguments")),
        });
    }
    let ty = plan.type_(row.ty);
    if ty.kind != TypeKind::Record {
        return Err(RunnerError::Shape {
            resource,
            why: format!(
                "{SOURCE} answers a record; this one is declared `{}`",
                plan.str(ty.name)
            ),
        });
    }
    crate::conform::check_enum_answers(plan, &resource, SOURCE, row.ty, |name| {
        field_answers(name).map(|answers| (false, answers))
    })?;
    let page = Page::default();
    let sample = ty
        .fields
        .iter()
        .map(|f| {
            let name = plan.str(plan.field(f).name);
            let value = match name {
                "platform" => Some(Value::str(Platform::Headless.name())),
                "name" => Some(Value::str("")),
                "presented" => Some(Value::Bool(false)),
                "lang" => Some(Value::str("en")),
                "dir" => Some(Value::str("ltr")),
                _ => page.field(name),
            };
            value.ok_or_else(|| RunnerError::Shape {
                resource: resource.clone(),
                why: format!("{SOURCE} has no field `{name}`"),
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Value::record)?;
    if sample.conforms(plan, row.ty) {
        Ok(())
    } else {
        Err(RunnerError::Shape {
            resource,
            why: crate::conform::mismatch(plan, &sample, row.ty),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Page;

    #[test]
    fn bits_round_trip_and_zero_is_the_default() {
        assert_eq!(Page::from_bits(0), Page::default());
        for bits in (0..2048).chain([1 << 16, 3 << 16 | 1024, 1 << 13, !0xC000, !0x8000, !0]) {
            assert_eq!(Page::from_bits(bits).bits(), bits);
        }
        // LLP 1133.025 D11 item 7: background follows hidden unless told.
        assert!(Page::from_bits(1).in_background());
        assert!(!Page::from_bits(1 | 1 << 14).in_background());
        assert!(Page::from_bits(1 << 14 | 1 << 15).in_background());
        assert!(!Page::from_bits(1 << 14 | 1 << 15).hidden);
        // Put away, then back once: bit 10 and the count above bit 16.
        assert_eq!(
            Page::default().field("frozen"),
            Some(exact_plan::Value::Bool(false))
        );
        assert_eq!(
            Page::from_bits(128).field("frozen"),
            Some(exact_plan::Value::Bool(true))
        );
        let away = Page::from_bits(1024);
        assert!(away.persisted && away.restores == 0);
        assert_eq!(
            Page::from_bits(2 << 16).field("restores"),
            Some(exact_plan::Value::Number(2.0))
        );
        assert_eq!(away.field("persisted"), Some(exact_plan::Value::Bool(true)));
        assert_eq!(
            Page::default().field("restores"),
            Some(exact_plan::Value::Number(0.0))
        );
        // LLP 1139.003 D2: bits 11–12, zero `high`, beside `persisted` (bit 10).
        assert_eq!(Page::default().gpu_tier(), "high");
        assert_eq!(Page::from_bits(1 << 11).gpu_tier(), "mid");
        assert_eq!(Page::from_bits(2 << 11 | 1024).gpu_tier(), "low");
        assert!(Page::from_bits(2 << 11 | 1024).persisted);
        for bits in [1 << 11, 2 << 11 | 1024 | 5 << 16] {
            assert_eq!(Page::from_bits(bits).bits(), bits);
        }
        let page = Page::from_bits(0b1111);
        assert!(page.hidden && !page.on_line && page.can_share && page.can_open_files);
        assert!(!Page::from_bits(0b111).can_open_files);
        let files = Page::from_bits(256);
        assert!(files.can_share_files && !files.can_share_pictures && !files.can_share);
        assert!(Page::from_bits(512).can_share_pictures);
        // LLP 1020.002 D1: bit 13, the web's zero `false`.
        assert!(Page::from_bits(1 << 13).iframe_partition && !Page::default().iframe_partition);
        assert_eq!(
            Page::from_bits(1 << 13).field("iframePartition"),
            Some(exact_plan::Value::Bool(true))
        );
        assert_eq!(
            Page::from_bits(2 << 5).field("navigationType"),
            Some(exact_plan::Value::str("reload"))
        );
        assert_eq!(
            Page::default().field("navigationType"),
            Some(exact_plan::Value::str(""))
        );
        assert_eq!(page.visibility_state(), "hidden");
        // Bit 4 says the page has no focus, so zero (the bake's) has it.
        assert!(page.has_focus && Page::default().has_focus);
        assert!(!Page::from_bits(16).has_focus);
        assert_eq!(
            Page::from_bits(16).field("hasFocus"),
            Some(exact_plan::Value::Bool(false))
        );
    }

    #[test]
    fn validate_resource_refuses_narrow_enums_and_accepts_full_enums() {
        use exact_plan::builder::PlanBuilder;
        for field in ["platform", "visibilityState", "navigationType", "dir"] {
            let answers = super::field_answers(field).unwrap();
            let full_members: Vec<String> = answers.iter().map(|s| (*s).into()).collect();
            let mut full = PlanBuilder::new(0, 1);
            let ety = full.string_enum(&full_members);
            let pg = full.record("Page", &[(field, ety)]);
            full.resource("page", super::SOURCE, &[], pg, None);
            let plan = full.finish().unwrap();
            super::validate_resource(&plan, &plan.resources[0]).unwrap();

            let mut narrow = PlanBuilder::new(0, 1);
            let ety = narrow.string_enum(&[answers[0].into()]);
            let pg = narrow.record("Page", &[(field, ety)]);
            narrow.resource("page", super::SOURCE, &[], pg, None);
            let plan = narrow.finish().unwrap();
            match super::validate_resource(&plan, &plan.resources[0]) {
                Err(crate::RunnerError::Shape { resource, why }) => {
                    assert_eq!(resource, "page");
                    assert!(
                        why.contains(&format!("Page.{field}"))
                            && why.contains(&format!("{:?}", answers[1])),
                        "{field}: {why}"
                    );
                }
                other => panic!("{field}: expected Shape refusal, got {other:?}"),
            }
        }
    }
}
