//! One session's boots from the input buffer: prepare, then commit.

use super::*;
use crate::launch_preloads::StoreWatch;
use exact_runner::DataSource;
use std::sync::Arc;

/// Decode an optional UTF-8 asset root path passed across the C ABI.
pub fn asset_root_from_bytes(bytes: &[u8]) -> Option<std::path::PathBuf> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TreeBase {
    Empty,
    Live,
}

pub(super) struct PreparedHost<D: DataSource> {
    pub(super) host: crate::host::Host<D>,
    pub(super) batch: String,
    pub(super) binary: Option<Vec<u8>>,
    pub(super) bindings: Option<ibex2::host::Bindings>,
    pub(super) presence: Option<(exact_runner::presence::Backend, Option<String>)>,
    pub(super) hooks: Hooks,
    pub(super) module: bool,
    pub(super) let_go: bool,
    pub(super) carried_from: Option<exact_runner::Carried>,
    pub(super) booted_faults: Option<exact_runner::FaultSnapshot>,
    pub(super) geometry: crate::host::LaunchGeometry,
    pub(super) preferences: exact_runner::Preferences,
    pub(super) tree_base: TreeBase,
}

impl<D: DataSource> Bridge<D> {
    /// A pre-boot location; a live session receives dispatch kind 14 or 72 instead.
    /// A leading U+0001 marks the manifest's `start_url`, which the routes'
    /// `launch=` may replace (LLP 1038 D5); a leading NUL an internal launch
    /// (a named window); any other location is an external entry (LLP 1038 D8).
    pub fn set_launch_location(&mut self, len: usize) {
        if self.host.is_some() {
            return;
        }
        let raw = String::from_utf8_lossy(&self.input[..len.min(self.input.len())]);
        if let Some(start) = raw.strip_prefix('\u{1}') {
            self.start = Some(start.to_owned());
        } else if self.launch.is_none() {
            let (loc, external) = match raw.strip_prefix('\0') {
                Some(s) => (s.to_owned(), false),
                None => (raw.into_owned(), true),
            };
            self.launch = Some(loc);
            self.launch_facts.external_launch = external;
        }
    }

    /// Where a boot launches: the location a link or window gave, else the
    /// start (LLP 1038 D5).
    pub(super) fn launch_location(&self) -> &str {
        self.launch
            .as_deref()
            .or(self.start.as_deref())
            .unwrap_or("/")
    }

    pub(super) fn install_presence(
        &self,
        host: &mut crate::host::Host<D>,
        bindings: Option<&ibex2::host::Bindings>,
        presence: Option<(exact_runner::presence::Backend, Option<String>)>,
    ) {
        let presence = presence.or_else(|| {
            self.links.io.and_then(|io| {
                let grants = host.grants();
                let app_id = host.runner().data_ref().app_id();
                (io.presence)(bindings, &grants, app_id)
            })
        });
        if let Some((backend, keystore)) = presence {
            host.runner_mut().install_presence(backend, keystore);
        }
    }

    pub(super) fn replace_host(&mut self, host: crate::host::Host<D>, batch: String) -> String {
        if self.host.is_some() {
            // Bump generation under the lock and signal on the same main-queue
            // path as reads so no outgoing worker can enqueue behind the reset.
            self.app_module.replaced(self.bound.is_some());
        }
        self.clear_view_bindings();
        let batch = crate::host::Host::ending(self.host.replace(host), batch);
        self.rebind();
        // As the session stands now: the app's module may have been prepared
        // while this candidate waited to commit.
        let hold = self.should_hold_modules();
        if let Some(host) = self.host.as_mut() {
            if hold {
                host.runner_mut().hold_modules();
            } else {
                host.runner_mut().release_modules();
            }
        }
        batch
    }

    pub(super) fn commit_candidate_boot(&mut self, candidate: &mut PreparedHost<D>) {
        if let Some(old) = self.host.as_mut() {
            if candidate
                .carried_from
                .as_ref()
                .is_some_and(|c| !c.fresh_state)
            {
                candidate.host.carry_pending_store_writes(old);
            }
        }
        candidate.host.commit_boot();
    }

    pub(super) fn replace_host_plan(
        &mut self,
        mut host: crate::host::Host<D>,
        batch: String,
        carried_from: Option<&exact_runner::Carried>,
    ) -> String {
        if self.host.is_some() && carried_from.is_none_or(|c| c.fresh_state) {
            self.cold_share = None;
            self.launch_facts.shared.clear();
            self.launch_facts.share_id_tokens.clear();
            self.launch_facts.share_ids.clear();
            self.launch_facts.claims = None;
        } else if let Some((claimed, _)) = &self.cold_share {
            // If a carried reload replaced the route table incompatibly and dropped
            // the visit holding a pending acknowledged share, release `cold_share`
            // so `reconcile` frees the inbox lock for redelivery.
            if let Some(id_token) = claimed.share_id_token.as_deref() {
                if !exact_runner::share_ack::has_visit(host.runner(), id_token) {
                    for (tok, _) in &claimed.tokens {
                        host.runner_mut().clear_shared(tok);
                    }
                    exact_runner::share_ack::clear_token(host.runner_mut(), id_token);
                    self.cold_share = None;
                    self.launch_facts.shared.clear();
                    self.launch_facts.share_id_tokens.clear();
                    self.launch_facts.share_ids.clear();
                    self.launch_facts.claims = None;
                }
            }
        }
        self.launch_facts.cold_entry = None;
        self.replace_host(host, batch)
    }

    /// Boot from the input buffer's first `len` bytes (a plan the app
    /// fetched — the dev loop's restart).
    pub fn prepare_plan(
        &mut self,
        len: usize,
        data: D,
        hooks: Hooks,
        width: f32,
        height: f32,
    ) -> u32 {
        self.prepare_plan_with_delivery(len, data, hooks, width, height, None)
    }

    /// Where bundled assets resolve on disk, for admission sniffing (`link::missing_in`).
    pub fn set_asset_root(&mut self, root: Option<std::path::PathBuf>) {
        self.asset_root = root;
    }

    /// Prepare with candidate delivery facts, without publishing them globally.
    pub fn prepare_plan_with_delivery(
        &mut self,
        len: usize,
        data: D,
        hooks: Hooks,
        width: f32,
        height: f32,
        delivery: Option<exact_runner::Delivery>,
    ) -> u32 {
        self.prepare_plan_carried(
            len,
            data,
            hooks,
            width,
            height,
            delivery,
            None,
            None,
            TreeBase::Live,
        )
    }

    /// A boot returns a complete first frame, including when its runner carries state.
    pub fn boot_plan(&mut self, len: usize, data: D, hooks: Hooks, width: f32, height: f32) -> u32 {
        let len = self.prepare_plan_carried(
            len,
            data,
            hooks,
            width,
            height,
            None,
            None,
            None,
            TreeBase::Empty,
        );
        if self.prepared.is_some() {
            self.commit_plan()
        } else {
            len
        }
    }

    /// Commit the already-accepted candidate, without decoding or laying it
    /// out again. The app calls this only after every session prepared.
    pub fn commit_plan(&mut self) -> u32 {
        if let Some(refusal) = self.preparation_refusal() {
            return refusal;
        }
        let Some(mut candidate) = self.prepared.take() else {
            return self.prepare_error("no prepared plan");
        };
        self.install_presence(
            &mut candidate.host,
            candidate.bindings.as_ref(),
            candidate.presence.take(),
        );
        self.commit_candidate_boot(&mut candidate);
        if let Some(live) = &self.host {
            match candidate.booted_faults.as_ref() {
                Some(snap) => candidate
                    .host
                    .runner_mut()
                    .share_faults_spent(live.runner().faults(), snap),
                None => candidate
                    .host
                    .runner_mut()
                    .share_faults(live.runner().faults()),
            }
        }
        // The old executor lets go of everything, then says which uploads had
        // begun to go out; the rest never left (LLP 1016.000 D10).
        if let Some(old) = self.executor.as_deref() {
            old.forget(&|_| false, false);
            let started = old.let_go_started(&|_| false);
            candidate.host.runner_mut().uploads_started(&started);
        }
        let executor = self.links.io.map(|io| {
            (io.start)(
                candidate.bindings,
                &candidate.host.grants(),
                candidate.hooks.wake.map(|w| (w, candidate.hooks.wake_ctx)),
            )
        });
        if let Some(executor) = &executor {
            if let Some(preloads) = &candidate.host.preloads {
                preloads.adopt(&**executor);
            }
            if let Some(roots) = candidate.host.app_roots() {
                executor.set_app_roots(roots);
            }
            candidate.host.listen_io(&**executor, self.document_owner);
            self.no_io_waker = None;
        } else {
            self.listen_without_io(&mut candidate.host, &candidate.hooks);
        }
        self.presenter_hooks(&mut candidate.host, &candidate.hooks);
        self.wake = candidate.hooks.wake.map(|w| (w, candidate.hooks.wake_ctx));
        self.executor = executor;
        self.restore_window.clear();
        let _mode = crate::batch::bind_wire_mode_only(candidate.binary.is_some());
        if let Some(bin) = candidate.binary {
            crate::batch::put_binary_wire(bin);
        }
        let batch = self.replace_host_plan(
            candidate.host,
            candidate.batch,
            candidate.carried_from.as_ref(),
        );
        self.launch_layout.clear_geometry();
        self.adopt_app_module();
        self.parked.clear();
        self.emit(batch)
    }
    /// Gallery refresh uses a fresh data seam and an empty, disposable store.
    /// Host activation would reset the running app's picked-file roots.
    /// The previewed configuration's JSON is the input buffer's first
    /// `configuration` bytes, none when zero.
    pub fn refresh_entry(&mut self, mut data: D, now: f64, configuration: usize) -> u32 {
        use exact_runner::{Answer, Store};
        if !now.is_finite() {
            return self.refuse("entry refresh date must be finite");
        }
        if configuration > self.input.len() {
            return self.refuse("entry input truncated");
        }
        let Some(host) = &self.host else {
            return self.emit(super::not_booted());
        };
        let plan = host.runner().plan().clone();
        let Some(source) = plan.snapshot_refresh else {
            return self.refuse("not a snapshot entry");
        };
        let signature = plan.source(source);
        let chosen = (configuration > 0).then(|| &self.input[..configuration]);
        let args = match exact_runner::entry::refresh_args(&plan, now, chosen) {
            Ok(args) => args,
            Err(reason) => return self.refuse(&reason),
        };
        data.bind(&plan);
        let mut store = Store::new_linked(data.grants(), [], self.links.runner.grants);
        store.set_web_callback(host.runner().delivery().web_callback.clone());
        let answer = exact_runner::time::launching_with(self.launch_facts.clone(), || {
            data.activate()?;
            data.answer(&mut store, plan.str(signature.name), &args)
        });
        let result = match answer {
            Ok(Answer::Now(value)) if value.conforms(&plan, signature.ty) => {
                let mut json = String::new();
                exact_runner::json::typed_json(&plan, signature.ty, &value, &mut json);
                serde_json::json!({"entryRefresh":"timeline", "timeline":serde_json::from_str::<serde_json::Value>(&json).unwrap()})
            }
            Ok(Answer::Now(_)) => {
                return self.refuse("entry refresh does not conform to its timeline type");
            }
            Ok(Answer::Later(request)) => {
                if let Some(token) = request.continuation {
                    data.discard(token);
                }
                serde_json::json!({"entryRefresh":"pending"})
            }
            Err(error) => {
                serde_json::json!({"entryRefresh":"unavailable", "reason":error.to_string()})
            }
        };
        self.emit(result.to_string())
    }
}

impl<D: DataSource> Bridge<D> {
    pub(super) fn boot_fresh(
        &mut self,
        plan: PlanBytes<'_>,
        mut data: D,
        hooks: Hooks,
        width: f32,
        height: f32,
        sniff_assets: bool,
    ) -> Result<String, String> {
        data.set_document_owner(self.document_owner);
        if let Some(compat) = self.compat {
            exact_runner::delivery::refuse_analysis(compat).map_err(str::to_string)?;
        }
        let (measurer, renewed_measures) = self.measurer(&hooks);
        // The app's bindings, once (LLP 1016 D6; LLP 1018 D6): the secrets it
        // kept are read into a snapshot before the runner boots, so the first
        // frame is a returning user's; the executor thread takes the same
        // bindings for its requests. Build beside any running host: the dev
        // menu may use this fresh-state path to reload the baked plan.
        // An archive that links no I/O binds nothing (LLP 1047.001).
        let (launch_store, endowed) = self.endow_boot(&data, true, &|| false)?;
        let crate::store::Endowed {
            bindings,
            snapshot,
            unread_kept,
            secrets,
            unbound,
            presence,
            ..
        } = endowed;
        let mut snapshot = snapshot;
        self.seed_window_state(&mut snapshot);
        let fonts = self.fonts;
        let fonts_ctx = self.fonts_ctx;
        let control_text = self.control_text;
        let native_timers = self.native_timers;
        let wall = self.live_clock;
        let ctx = hooks.ctx;
        let mut launch = self.launch();
        // A reboot spends a copy of the live fault table; only its commit spends the live one.
        let booted_on = self
            .host
            .as_ref()
            .map(|live| live.runner().faults().snapshot());
        if self.host.is_some() {
            launch.faults = booted_on.as_ref().map(|s| s.spec().to_string());
            // A fresh reboot of an already-booted host starts without any prior
            // launch's unlanded cold share tokens or claims.
            launch.shared.clear();
            launch.share_id_tokens.clear();
            launch.share_ids.clear();
            launch.claims = None;
        }
        let sequence = self
            .host
            .as_ref()
            .map(|host| host.runner().reboot_sequence());
        let hold_modules = self.should_hold_modules() || self.bound.is_some();
        let asset_root = sniff_assets.then_some(()).and(self.asset_root.as_deref());
        match exact_runner::time::launching_with(launch, || {
            Host::boot_stored_after_decode_mode(
                plan,
                data,
                measurer,
                self.launch_layout.clone(),
                self.boot_viewport(width, height),
                sequence.as_ref(),
                snapshot,
                secrets,
                self.compat,
                self.delivery,
                None,
                self.launch_location(),
                self.start_on_frame,
                self.region,
                None,
                None,
                self.links.clone(),
                fonts.map(|callback| (callback, fonts_ctx)),
                asset_root,
                move |runner| {
                    if hold_modules {
                        runner.hold_modules();
                    }
                    if native_timers {
                        runner.use_native_timers(true);
                        runner.set_live_clock(wall.map(preferences::sampler));
                    }
                    if let Some(callback) = fonts {
                        let stacks = runner.runtime_font_stacks();
                        install_fonts(runner.plan(), &stacks, callback, fonts_ctx);
                    }
                    control_text::prepare(runner, control_text, ctx)
                },
            )
        }) {
            Ok((mut host, batch)) => {
                if let (Some(live), Some(snap)) = (&self.host, &booted_on) {
                    host.runner_mut()
                        .share_faults_spent(live.runner().faults(), snap);
                }
                host.renewed_measures = Some(renewed_measures);
                host.launch_store = launch_store;
                if let Some(why) = unbound {
                    host.log(&format!("{why}; every request is refused"));
                }
                host.runner_mut().forget_unread_kept(&unread_kept);
                self.install_presence(&mut host, bindings.as_ref(), presence);
                host.commit_boot();
                let executor = self.links.io.map(|io| {
                    (io.start)(
                        bindings,
                        &host.grants(),
                        hooks.wake.map(|w| (w, hooks.wake_ctx)),
                    )
                });
                if let Some(executor) = &executor {
                    if let Some(preloads) = &host.preloads {
                        preloads.adopt(&**executor);
                    }
                    if let Some(roots) = host.app_roots() {
                        executor.set_app_roots(roots);
                    }
                    host.listen_io(&**executor, self.document_owner);
                    self.no_io_waker = None;
                } else {
                    self.listen_without_io(&mut host, &hooks);
                }
                self.presenter_hooks(&mut host, &hooks);
                self.wake = hooks.wake.map(|w| (w, hooks.wake_ctx));
                self.executor = executor;
                self.restore_window.clear();
                if self.host.is_some() {
                    self.cold_share = None;
                    self.launch_facts.shared.clear();
                    self.launch_facts.share_id_tokens.clear();
                    self.launch_facts.share_ids.clear();
                    self.launch_facts.claims = None;
                }
                let batch = self.replace_host(host, batch);
                self.launch_facts.cold_entry = None;
                self.launch_layout.clear_geometry();
                self.parked.clear();
                Ok(batch)
            }
            Err(e) => Err(format!("{e:?}")),
        }
    }

    /// The app's bindings and what its stores hold, for a boot, and the watch on
    /// the launch's store writes, marked from the start when `pending` says so. A
    /// fresh boot takes the read made while UIKit finished launching
    /// ([`crate::launch_preloads::LaunchPreloads::take_store`]); every boot
    /// spends it. A fresh named drive empties leftover secrets before a read.
    pub(super) fn endow_boot(
        &self,
        data: &D,
        fresh: bool,
        pending: &dyn Fn() -> bool,
    ) -> Result<(Option<Arc<StoreWatch>>, crate::store::Endowed), String> {
        let launch = self.links.io.and_then(|io| (io.preloads)());
        let early = launch
            .as_ref()
            .and_then(|l| l.take_store(data.grants(), data.app_id()));
        if let Some((watch, endowed)) = early.filter(|_| fresh) {
            return Ok((Some(watch), endowed));
        }
        crate::watch_sync::startup(data.grants(), data.app_id())?;
        let watch = launch.map(|launch| launch.watch_store(pending));
        let endowed = match self.links.io {
            Some(io) => (io.endow)(data.grants(), data.app_id(), fresh),
            None => crate::store::Endowed::none(),
        };
        Ok((watch, endowed))
    }
}
