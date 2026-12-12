//! The Canvas host's boot: the reader's window, the device and the
//! store, before the first frame.

use super::reader::monotonic_ns;
use super::{agent, colors, device, present, surface, CanvasHost, MOVES};
use crate::delivery::Opener;
use exact_runner::DataSource;
use std::path::Path;

impl<D: DataSource + Default> CanvasHost<D> {
    /// Boot `D`'s app in a window of `size` pixels at `scale` pixels per
    /// point, with the insets the reader told for it (`device.rs`). Assets
    /// use the Linux environment; the carrier directly selects its Canvas
    /// recorder and enables the reader's native motion lowering. A library
    /// whose bake has a store passes its opener and the reader's no-backup
    /// directory (LLP 1030.006 D3): the selected generation boots, and one
    /// at store `"0"` passes none.
    pub fn boot(
        plan: &'static [u8],
        compat: &'static str,
        size: (u32, u32),
        scale: f32,
        hatches: Option<crate::hatches::Install>,
        updates: Option<(Opener, &Path)>,
        fold_accents: Option<exact_runner::AccentFold>,
    ) -> Result<CanvasHost<D>, String> {
        let started = std::time::Instant::now();
        let mut launch = crate::launch_marks::LaunchMarks::new();
        launch.launch_end();
        let origin_ns = monotonic_ns();
        // Three viewports of decoded pictures bound Graphics/DMA-BUF PSS during
        // long flings while keeping visible and adjacent rows decoded.
        if std::env::var_os("EXACT_IMAGE_VIEWPORTS").is_none() {
            std::env::set_var("EXACT_IMAGE_VIEWPORTS", "3");
        }
        std::env::set_var("EXACT_SCALE", scale.to_string());
        let told = device::windowed(size, scale);
        let whole = (size.0 as f32 / scale, size.1 as f32 / scale);
        let viewport = told.map_or(whole, |told| told.inside());
        // The first frame realizes only the rows that show; the window's lead
        // follows once it is out ([`CanvasHost::frame`]).
        exact_runner::set_lead_scale(0.0);
        // A new list builds the rows the view can show before its first
        // layout, not in a second commit after it.
        exact_runner::set_bootstrap_extent(size.1.max(size.0) as f64 / scale as f64);
        // A retiring row is rebound to the next item instead of a row built
        // for it (LLP 1078), unless `EXACT_ROW_REUSE=0`.
        crate::app::row_reuse_from_env(true);
        crate::surfaces::prepare_gpu(compat);
        // The device's colours, before anything is resolved by a role (D4).
        let palette = colors::palette();
        if let Some(colors) = &palette {
            colors.roles.tell();
        }
        let services = crate::app::Services {
            fold_accents,
            ..Default::default()
        };
        let mut config = crate::app::Config::from_env_static(plan, compat, services);
        config.mark_the_persons_acts();
        let (configured, fine_pointer) = device::configured();
        config.preferences = configured.map(|d| d.launch_preferences(fine_pointer, config.agent));
        if exact_runner::Delivery::default().with_compat(compat).store != '0' {
            let (open, base) = updates.ok_or(
                "the baked store level requires the delivery adapter; regenerate the app entry",
            )?;
            match open(compat, plan, &config.assets, Some(base)) {
                Ok(store) => config.use_updates(store, plan),
                Err(e) => eprintln!("exact update: {e}"),
            }
        }
        config.page = Some(exact_runner::time::PageFacts::new(reader_page));
        let painter = crate::presenter::PainterBoot::canvas(
            crate::presenter::PainterChoice::from_baked(compat),
        )?;
        // Motion lowering reads this after the requested painter has been checked.
        std::env::set_var("EXACT_PAINTER", "canvas");
        (config.scale, config.hatches, config.clock_started) = (scale, hatches, Some(started));
        super::present::await_present();
        if config.entry.is_some() {
            crate::executor::drop_launch_preloads();
        }
        use crate::canvas::jni::jni_extensions as jni_ext;
        use crate::presenter::requests::packages;
        let (real, agent) = jni_ext::peek_bound()
            .map(|names| {
                packages::partition_extensions(
                    names.lines().filter(|n| !n.is_empty()),
                    jni_ext::agent(),
                )
            })
            .unwrap_or_default();
        let roster = packages::BootRoster {
            target: "android",
            real,
            agent,
        };
        let (mut p, error) = crate::app::boot_presenter_with_roster::<D>(
            &mut config,
            viewport,
            painter,
            Some(roster),
        )?;
        if crate::executor::take_adopted_launch_preloads() {
            if let Some(e) = p.pump(0.0) {
                eprintln!("exact: {e}");
            }
        }
        if let Some(e) = error {
            eprintln!("exact: {e}");
        }
        // The reader opens sounds, videos and pages from the generation that
        // booted (LLP 1030.006 D1); entry zero's are the APK's.
        crate::delivery::set_reader_root(config.entry.as_ref().and(config.selected_dir.clone()));
        // The reader's frame commits are its presents (LLP 1003.001 D9).
        p.presents_pictures(true);
        agent::own_time(&mut p, started);
        // A frame recorded here may still crash the reader's Kotlin: the
        // boot is good once the reader drew it (LLP 1030.006 D5).
        p.set_reader_blesses();
        // The reader's `GestureDetector` recognizes the double tap (LLP 1057.001.000 §5).
        p.set_shell_taps();
        crate::surfaces::acquire_fd();
        // Sync the presenter's cached pointer and device state with what was
        // read before or during boot (LLP 1069.000 D1, LLP 1115.001 D3.1).
        debug_assert!(
            p.host().runner().viewport().preferences.pointer != exact_runner::Pointer::None
                || p.host().runner().viewport().preferences.extra_input
                    & (exact_runner::Preferences::EXTRA_FINE
                        | exact_runner::Preferences::EXTRA_HOVER)
                    == 0
        );
        let (configured, fine_pointer) = device::configured();
        match configured {
            Some(d) => {
                if let (_, Some(e)) = p.set_device_with_pointer(&d, fine_pointer) {
                    eprintln!("exact: device: {e}");
                }
            }
            None => {
                if let (_, Some(e)) = p.set_fine_pointer(fine_pointer) {
                    eprintln!("exact: pointer: {e}");
                }
            }
        }
        // The reader takes what the presenter asks of the platform (D5),
        // and makes the top layer's windows (D10) and the bars (D11).
        p.serve_requests();
        p.serve_frame_partitions(super::frame_partitions::kept);
        surface::serve(&mut p);
        if let Some(colors) = &palette {
            p.set_reader_palette(colors);
        }
        eprintln!(
            "exact: canvas {}x{} px, scale {scale}, boot {:.1} ms",
            size.0,
            size.1,
            started.elapsed().as_secs_f64() * 1000.0
        );
        let mut host = CanvasHost {
            p,
            started,
            scale,
            viewport,
            painted: None,
            delivered: Default::default(),
            moved: 0,
            moved_at: 0.0,
            scrolled_at: 0.0,
            waiting: false,
            leftover: false,
            led: false,
            settling: false,
            force: false,
            scroll_hold: super::scroll::ScrollHold::default(),
            input_clock: Default::default(),
            prefetching: false,
            quiet: None,
            travel: crate::travel::Travel::default(),
            rows_before: Vec::new(),
            rows_after: Vec::new(),
            paint_by: None,
            move_tracks: std::env::var("EXACT_MOVE_TRACKS").is_ok_and(|v| v == "1"),
            sliced: false,
            moves: std::env::var("EXACT_MOVES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(MOVES),
            surfaces: false,
            borrowed: false,
            owed_surfaces: false,
            origin_ns,
            tracks: Default::default(),
            feed: None,
            told: None,
            told_visit: None,
            presents: Default::default(),
            primed: Default::default(),
            launch,
            lead: false,
            painted_once: false,
            gpu_waiting: false,
            responding: false,
            shell: Default::default(),
            hovering: Default::default(),
        };
        // The page's place in the window, once its root is known (D3.3).
        if let Some(told) = told {
            host.set_window(told);
        }
        Ok(host)
    }

    /// Whether this host runs, for now, on a thread that only boots it: its
    /// GPU canvases wait (see `canvas_jni!`'s `startAsync`). Clearing it
    /// owes a frame.
    pub fn set_borrowed(&mut self, borrowed: bool) {
        if self.borrowed && !borrowed {
            self.force = true;
            self.owed_surfaces = true;
        }
        self.borrowed = borrowed;
    }

    /// Its session's roles as this thread's, or (`false`) no longer: a host
    /// handed between threads (`startAsync`'s boot thread to the one that
    /// runs it) leaves one and takes the other (LLP 1121 stage 5).
    pub fn roles_here(&mut self, here: bool) {
        let runner = self.p.host_mut().runner_mut();
        if here {
            // A reload on this thread boots a runner that awaits its present too.
            present::await_present();
            runner.install_roles();
        } else {
            runner.uninstall_roles();
        }
    }
}

/// What `exactPage()` says from the reader's first settlement: its share
/// sheet takes text, a link and `app:/` files, and no element's picture (LLP
/// 1094.000 D7); whether its WebView keeps partitions (LLP 1020.002 D1).
fn reader_page(plan: &exact_plan::Plan) -> exact_runner::Page {
    let page = exact_runner::Page {
        can_share: true,
        can_share_files: true,
        picture_in_picture_enabled: std::env::var("EXACT_ANDROID_VIDEO_PIP").as_deref() == Ok("1"),
        ..Default::default()
    };
    crate::presenter::with_partitions(page, plan, super::frame_partitions::kept)
}
