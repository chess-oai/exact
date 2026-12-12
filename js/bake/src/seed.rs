//! What the development producer knows about the Rust half of a mixed app,
//! which it cannot run (LLP 1027.002 §5 step 0).
use contract::DataSource;
use exact_js::Module;
use exact_plan::Value;
use exact_runner::{Answer, DataError, InFlight, Outcome, Overlaid, Store, Target, Write};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone)]
enum SeedValue {
    Baked {
        value: Value,
        args: Vec<Value>,
        reader: bool,
    },
    OmittedReader,
}

type SeedEntry = Result<SeedValue, String>;

/// What the development producer knows about the Rust half it cannot run:
/// the previous generation's plan and the sources Rust owns (from the last
/// Cargo bake's receipt). A Rust-owned resource keeps its previous
/// first-frame value for the same arguments (or intentional reader omission)
/// until the next Cargo bake; one the bake omits (LLP 1133 D7) shows its
/// placeholder, as at launch; any other that has none refuses by name.
#[derive(Clone)]
pub struct Seed {
    values: BTreeMap<String, SeedEntry>,
    sites: BTreeMap<(String, String), SeedEntry>,
    pub(crate) rust_sources: Vec<String>,
}

impl Seed {
    /// From the previous plan's bytes and the receipt's `rustSources`.
    pub fn new(plan: &[u8], rust_sources: &[String]) -> Result<Seed, String> {
        let plan = exact_plan::Plan::decode(plan).map_err(|e| format!("previous plan: {e:?}"))?;
        let prev_tainted = exact_runner::plan_tainted_for_bake(&plan);
        let mut values: BTreeMap<String, SeedEntry> = BTreeMap::new();
        let mut sites: BTreeMap<(String, String), SeedEntry> = BTreeMap::new();
        for (i, row) in plan.resources.iter().enumerate() {
            let source = plan.str(row.source).to_string();
            if !rust_sources.contains(&source) {
                continue;
            }
            let name = plan.str(row.name).to_string();
            let entry = if row.initial.len > 0 {
                let v = Value::from_bytes(plan.bytes(row.initial))
                    .map_err(|e| format!("`{name}`: previous value: {e:?}"));
                match (v, Value::from_bytes(plan.bytes(row.initial_args))) {
                    (Ok(value), Ok(Value::List(args))) => Ok(SeedValue::Baked {
                        value,
                        args: args.to_vec(),
                        reader: row.reader,
                    }),
                    (Ok(_), other) => Err(format!("`{name}`: previous initial_args: {other:?}")),
                    (Err(e), _) => Err(e),
                }
            } else if row.reader && !prev_tainted[i] {
                Ok(SeedValue::OmittedReader)
            } else {
                Err(format!(
                    "`{name}` has no baked value; a Cargo bake supplies it"
                ))
            };
            sites
                .entry((source.clone(), name.clone()))
                .and_modify(|v| {
                    *v = Err(format!(
                        "`{name}` shares its site with another resource; a Cargo bake resolves it"
                    ))
                })
                .or_insert_with(|| entry.clone());
            values
                .entry(source)
                .and_modify(|v| match (v, &entry) {
                    (Ok(SeedValue::OmittedReader), Ok(SeedValue::OmittedReader)) => {}
                    (v, _) => {
                        *v = Err(format!(
                            "`{name}` shares its Rust source with another resource; a Cargo bake resolves it"
                        ))
                    }
                })
                .or_insert(entry);
        }
        for source in rust_sources {
            values.entry(source.clone()).or_insert_with(|| {
                Err(format!(
                    "`{source}` has no seeded resource; checked by its source declaration"
                ))
            });
        }
        Ok(Seed {
            values,
            sites,
            rust_sources: rust_sources.to_vec(),
        })
    }

    fn lookup(
        entry: Option<&SeedEntry>,
        store: Option<&mut Store>,
        label: &str,
        args: &[Value],
    ) -> Result<Value, DataError> {
        match entry {
            Some(Ok(SeedValue::Baked {
                value,
                args: baked_args,
                reader,
            })) if baked_args.as_slice() == args => {
                if *reader {
                    if let Some(store) = store {
                        store.observe_external_read();
                    }
                }
                Ok(value.clone())
            }
            Some(Ok(SeedValue::Baked { .. })) => Err(DataError::Unavailable(format!(
                "`{label}`'s arguments changed; a Cargo bake supplies it"
            ))),
            Some(Ok(SeedValue::OmittedReader)) => {
                if let Some(store) = store {
                    store.observe_fact();
                }
                Err(DataError::DeferredAtBake {
                    message: format!("`{label}` is deferred until launch"),
                    warning: false,
                    fact: true,
                })
            }
            Some(Err(message)) => Err(DataError::Unavailable(message.clone())),
            None => Err(DataError::Unavailable(format!(
                "`{label}` has no baked value; a Cargo bake supplies it"
            ))),
        }
    }

    /// From the files on disk, when both exist; `None` otherwise.
    pub fn read(plan: Option<&Path>, receipt: Option<&Path>) -> Result<Option<Seed>, String> {
        let (Some(plan), Some(receipt)) = (plan, receipt) else {
            return Ok(None);
        };
        let (Ok(plan), Ok(receipt)) = (std::fs::read(plan), std::fs::read(receipt)) else {
            return Ok(None);
        };
        let receipt: serde_json::Value =
            serde_json::from_slice(&receipt).map_err(|e| format!("previous receipt: {e}"))?;
        let rust_sources: Vec<String> = receipt["rustSources"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if rust_sources.is_empty() {
            return Ok(None);
        }
        Seed::new(&plan, &rust_sources).map(Some)
    }
}

/// The bake's module beside the seed: Rust-owned sources answer from the
/// previous plan; everything else is the module's.
pub(crate) struct Seeded {
    module: Module,
    seed: std::rc::Rc<Seed>,
    /// The bound plan's declared sites.
    sites: Vec<Site>,
    /// Rows asked with no seed for their arguments: `(site, name, why)`.
    deferred: BTreeMap<usize, (usize, String, String)>,
    /// Rows that answered from their site's seed, by row: the site.
    matched: BTreeMap<usize, usize>,
}

/// A declared resource of the bound plan, as a seed answers it.
struct Site {
    name: String,
    /// An `else source()` row, which the bake answers for every launch.
    placeholder: bool,
    /// The plan alone keeps its answer out of the bake (`plan_tainted_for_bake`).
    tainted: bool,
    /// The only site of its source, which a renamed site's seed may answer.
    alone: bool,
}

impl Seeded {
    pub(crate) fn new(module: Module, seed: std::rc::Rc<Seed>) -> Self {
        Self {
            module,
            seed,
            sites: Vec::new(),
            deferred: BTreeMap::new(),
            matched: BTreeMap::new(),
        }
    }

    fn seeds(&self, source: &str) -> bool {
        self.seed.values.contains_key(source)
    }
}

impl exact_runner::DataSourceWrapper for Seeded {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        if self.seeds(source) {
            Seed::lookup(self.seed.values.get(source), None, source, args)
        } else {
            self.module.query(source, args)
        }
    }
    fn ambient_taint(&self, source: &str) -> (bool, bool) {
        if self.seeds(source) {
            (false, false)
        } else {
            self.module.ambient_taint(source)
        }
    }
    fn dropped_reply(&mut self, store: &mut Store, outcome: &Outcome) {
        self.module.dropped_reply(store, outcome);
    }
    fn abandoned_work_in_flight(&self) -> bool {
        self.module.abandoned_work_in_flight()
    }
    fn sequence_advanced(&mut self, key: &str, order: &str) -> bool {
        self.module.sequence_advanced(key, order)
    }
    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        if self.seeds(source) {
            return Seed::lookup(self.seed.values.get(source), Some(store), source, args)
                .map(Answer::Now);
        }
        self.module.answer(store, source, args)
    }
    fn answer_for(
        &mut self,
        target: Target,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        if self.seeds(source) {
            return Seed::lookup(self.seed.values.get(source), Some(store), source, args)
                .map(Answer::Now);
        }
        self.module.answer_for(target, store, source, args)
    }
    fn answer_for_site(
        &mut self,
        target: Target,
        site: Option<usize>,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        if !self.seeds(source) {
            return self
                .module
                .answer_for_site(target, site, store, source, args);
        }
        let declared = site.and_then(|i| self.sites.get(i).map(|s| (i, s)));
        let (Target::Resource(row), Some((site, s))) = (target, declared) else {
            return Seed::lookup(self.seed.values.get(source), Some(store), source, args)
                .map(Answer::Now);
        };
        // A site the plan keeps out of every bake has no seed, whatever an older plan
        // compiled for it: each generation defers it alike, as the Cargo bake omits it.
        if s.tainted {
            return Err(DataError::DeferredAtBake {
                message: format!("`{}` is the device's to answer", s.name),
                warning: false,
                fact: false,
            });
        }
        let entry = (self.seed.sites.get(&(source.to_owned(), s.name.clone())))
            .or_else(|| s.alone.then(|| self.seed.values.get(source)).flatten());
        match Seed::lookup(entry, Some(store), &s.name, args) {
            Ok(value) => {
                self.deferred.remove(&row);
                self.matched.insert(row, site);
                Ok(Answer::Now(value))
            }
            Err(DataError::Unavailable(message)) if !s.placeholder => {
                self.matched.remove(&row);
                self.deferred
                    .insert(row, (site, s.name.clone(), message.clone()));
                Err(DataError::DeferredAtBake {
                    message,
                    warning: false,
                    fact: false,
                })
            }
            Err(err) => Err(err),
        }
    }
    /// A deferred row passes when the bake omits its site, or when another instance of
    /// the site answered from the seed: the plan compiles one answer per site, and a
    /// launch asks for the others as this bake leaves them.
    fn check_bake(&mut self, tainted: &[bool]) -> Result<(), (String, DataError)> {
        for &(site, ref resource, ref message) in self.deferred.values() {
            let sibling = self.matched.values().any(|&s| s == site);
            if tainted.get(site) != Some(&true) && !sibling {
                return Err((resource.clone(), DataError::Unavailable(message.clone())));
            }
        }
        Ok(())
    }
    fn overlay(
        &mut self,
        source: &str,
        args: &[Value],
        answer: &Value,
        writes: &[Write<'_>],
    ) -> Result<Option<Overlaid>, DataError> {
        if self.seeds(source) {
            return Ok(None);
        }
        self.module.overlay(source, args, answer, writes)
    }
    fn adopt(&mut self, source: &str, args: &[Value], value: &Value) {
        if !self.seeds(source) {
            self.module.adopt(source, args, value);
        }
    }
    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        self.module.parse(store, source, args, outcome)
    }
    fn more_for(&mut self, target: Target) -> Vec<exact_runner::Request> {
        self.module.more_for(target)
    }
    fn parse_fetch_for(
        &mut self,
        target: Target,
        fetch: Option<u64>,
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Option<Answer>, DataError> {
        self.module
            .parse_fetch_for(target, fetch, store, source, args, outcome)
    }
    fn parse_for(
        &mut self,
        target: Target,
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        self.module.parse_for(target, store, source, args, outcome)
    }
    fn app_id(&self) -> &str {
        self.module.app_id()
    }
    fn launch(&self) -> Option<exact_runner::request::Launch> {
        self.module.launch()
    }
    fn preloads(&self) -> &[exact_runner::request::Preload] {
        self.module.preloads()
    }

    fn grants(&self) -> &str {
        self.module.grants()
    }
    fn revision(&self) -> Option<&str> {
        self.module.revision()
    }
    fn bind(&mut self, plan: &exact_plan::Plan) {
        self.module.bind(plan);
        let mut sites_of: BTreeMap<&str, usize> = BTreeMap::new();
        for r in plan.resources.iter() {
            *sites_of.entry(plan.str(r.source)).or_default() += 1;
        }
        let tainted = exact_runner::plan_tainted_for_bake(plan);
        self.sites = (plan.resources.iter().zip(tainted))
            .map(|(r, tainted)| Site {
                name: plan.str(r.name).to_owned(),
                placeholder: false,
                tainted,
                alone: sites_of[plan.str(r.source)] == 1,
            })
            .collect();
        for r in plan.resources.iter() {
            if let Some(s) = r.placeholder.and_then(|p| self.sites.get_mut(p.0 as usize)) {
                s.placeholder = true;
            }
        }
        self.deferred.clear();
        self.matched.clear();
    }
    fn ready(&self) -> bool {
        self.module.ready()
    }
    fn canvas_surfaces(&self) -> Vec<(String, usize)> {
        self.module.canvas_surfaces()
    }
    fn prepare_snapshot(
        &mut self,
        module: Option<exact_runner::SnapshotModule<'_>>,
        deadline: std::time::Instant,
    ) -> Result<(), DataError> {
        self.module.prepare_snapshot(module, deadline)
    }
    fn take_storage_changed(&mut self) -> bool {
        self.module.take_storage_changed()
    }
    fn note_storage_changed(&mut self) {
        self.module.note_storage_changed()
    }
    fn set_document_owner(&mut self, owner: u64) {
        self.module.set_document_owner(owner)
    }
    fn rendering_document(&self) -> bool {
        self.module.rendering_document()
    }

    fn render_web(&mut self, render: Option<std::sync::Arc<exact_runner::RenderWeb>>) {
        self.module.render_web(render)
    }
    fn configure_storage(
        &mut self,
        data: std::path::PathBuf,
        cache: std::path::PathBuf,
        temporary: std::path::PathBuf,
    ) -> Result<(), DataError> {
        self.module.configure_storage(data, cache, temporary)
    }
    fn configure_secrets(
        &mut self,
        secrets: std::sync::Arc<dyn exact_runner::SharedSecrets>,
    ) -> Result<(), DataError> {
        self.module.configure_secrets(secrets)
    }
    fn continuation(&mut self, token: u64) -> Option<Box<dyn FnOnce() -> Outcome + Send>> {
        self.module.continuation(token)
    }
    fn host_continuation(&self, token: u64) -> bool {
        self.module.host_continuation(token)
    }
    fn placement(&self) -> exact_runner::Placement {
        self.module.placement()
    }
    fn dispatch(&mut self, token: u64, store: &Store) -> exact_runner::Dispatch {
        self.module.dispatch(token, store)
    }
    fn release(&mut self, store: &Store) -> Vec<(u64, exact_runner::Dispatch)> {
        self.module.release(store)
    }
    fn discard(&mut self, token: u64) {
        self.module.discard(token)
    }
    fn keeps_sent(&self, fetch: u64) -> bool {
        self.module.keeps_sent(fetch)
    }
    fn module_delivery(
        &mut self,
        store: &mut Store,
        token: u64,
        outcome: Outcome,
    ) -> Result<Option<exact_runner::Request>, DataError> {
        self.module.module_delivery(store, token, outcome)
    }
    fn background(&mut self, store: &Store) -> Option<exact_runner::Request> {
        self.module.background(store)
    }
    fn background_landed(
        &mut self,
        store: &Store,
        outcome: Outcome,
    ) -> Result<Option<exact_runner::Request>, DataError> {
        self.module.background_landed(store, outcome)
    }
    fn keep_sent(
        &mut self,
        store: &Store,
        let_go: &[InFlight<'_>],
        refused: bool,
    ) -> Vec<Option<u64>> {
        self.module.keep_sent(store, let_go, refused)
    }
    fn timer_before_reply(
        &mut self,
        store: &Store,
        in_flight: InFlight<'_>,
        fetch: Option<u64>,
    ) -> Option<(u64, exact_runner::Request)> {
        self.module.timer_before_reply(store, in_flight, fetch)
    }
    fn module_landed(
        &mut self,
        store: &mut Store,
        token: u64,
        outcome: Outcome,
    ) -> Result<(), DataError> {
        self.module.module_landed(store, token, outcome)
    }
    fn take_reports(&mut self) -> Vec<exact_runner::Report> {
        self.module.take_reports()
    }
    fn background_state(&self) -> Option<exact_runner::BackgroundState> {
        self.module.background_state()
    }
    fn take_logs(&mut self) -> Vec<String> {
        self.module.take_logs()
    }
    fn parse_tool(
        &mut self,
        fetch: Option<u64>,
        continuation: Option<u64>,
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        self.module
            .parse_tool(fetch, continuation, store, source, args, outcome)
    }

    fn module_identity(&self, source: &str) -> Option<exact_runner::ModuleIdentity> {
        self.module.module_identity(source)
    }

    fn take_aborted(&mut self) -> Vec<u64> {
        self.module.take_aborted()
    }
    fn abort_wake(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.module.abort_wake(wake)
    }
    fn changes(&mut self, changed: exact_runner::Changed) {
        self.module.changes(changed)
    }
    fn activate(&mut self) -> Result<(), DataError> {
        self.module.activate()
    }
    fn activate_for_validation(&mut self) -> Result<(), DataError> {
        self.module.activate_for_validation()
    }
    fn preload(&self) -> Result<bool, DataError> {
        self.module.preload()
    }
    fn when_preloaded(&self, wake: Box<dyn FnOnce() + Send>) {
        self.module.when_preloaded(wake)
    }
    fn replacement(&self, plan: &[u8], receipt: &str, module: Vec<u8>) -> Result<Self, DataError> {
        let module = self.module.replacement(plan, receipt, module)?;
        Ok(Seeded::new(module, self.seed.clone()))
    }
    fn forgotten(&mut self, store: &Store, in_flight: &[InFlight<'_>]) {
        self.module.forgotten(store, in_flight)
    }
    fn interrupt(&self) -> Option<exact_runner::Interrupt> {
        self.module.interrupt()
    }
    fn native(&self) -> Option<exact_runner::Native> {
        self.module.native()
    }
    fn draw_2d(
        &mut self,
        surface: &str,
        args: &[Value],
        ctx: &exact_runner::exact_canvas::Context2d,
        frame: &exact_runner::exact_canvas::Frame,
    ) -> Result<bool, exact_runner::exact_canvas::DrawError> {
        self.module.draw_2d(surface, args, ctx, frame)
    }
    fn draw(
        &mut self,
        request: &exact_runner::DrawRequest<'_>,
        ctx: &exact_runner::exact_canvas::Context2d,
    ) -> exact_runner::Drawn {
        self.module.draw(request, ctx)
    }
    fn canvases_retired(&mut self, retired: &[(u64, u32)]) {
        self.module.canvases_retired(retired)
    }
}

#[cfg(test)]
mod tests {
    use super::Seed;
    use crate::{bake_in, BakeMode, Composer, MixedSource, Producer, Scratch, Tools};
    use exact_runner::{Answer, DataError, DataSource, Store, Value};
    use std::path::{Path, PathBuf};

    /// A mixed-app Cargo bake intentionally leaves a Rust
    /// device-fact reader (and its downstream dependents / `else` placeholder) with
    /// an empty `initial`; the TypeScript development producer seeded from that
    /// plan must preserve those intentional omissions rather than failing.
    #[test]
    fn mixed_dev_producer_preserves_unbaked_rust_fact_reader_and_else_placeholder() {
        if !exact_js::ENGINE_LINKED {
            return;
        }
        struct RustFact;
        impl DataSource for RustFact {
            fn app_id(&self) -> &str {
                "test.mixed.fact"
            }
            fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
                Err(DataError::UnknownSource(source.into()))
            }
            fn answer(
                &mut self,
                store: &mut Store,
                source: &str,
                _: &[Value],
            ) -> Result<Answer, DataError> {
                match source {
                    "rustFact" | "rustElseFact" => {
                        let id = exact_data::crypto::process_identity(store);
                        Ok(Answer::Now(Value::str(&format!("{source}:{id}"))))
                    }
                    other => Err(DataError::UnknownSource(other.into())),
                }
            }
        }
        let app = Scratch::new(&std::env::temp_dir()).unwrap();
        let stage = Scratch::new(&std::env::temp_dir()).unwrap();
        std::fs::write(
            app.0.join("app.contract"),
            "component App\n  resource r = rustFact() as shape string\n  resource copy = tsCopy(r) as shape string\n  resource slow = tsSlow() as shape string else rustElseFact()\n  view\n    column\n      text r\n      text copy\n      text slow\n",
        )
        .unwrap();
        std::fs::write(
            app.0.join("app.ts"),
            "import type { TypeScriptSources, TypeScriptAnswer } from './app.contract.d.ts';\nexport const appId = 'test.mixed.fact';\nexport const grants = 'net.fetch https://example.test';\nconst sources: TypeScriptSources = {\n  tsCopy: ([x]) => `copy:${x}`,\n  tsSlow: () => fetch('https://example.test/slow').then(r => r.text()),\n};\nexport const answer: TypeScriptAnswer = (source, args, store, storage, native) => sources[source](args, store, storage, native);\n",
        )
        .unwrap();
        let rust_sources = vec!["rustFact".into(), "rustElseFact".into()];
        let composer = Composer {
            rust_sources: rust_sources.clone(),
            compose: Box::new(|module| {
                Box::new(
                    exact_data::Mixed::new(
                        module,
                        RustFact,
                        &["tsCopy", "tsSlow"],
                        &["rustFact", "rustElseFact"],
                    )
                    .unwrap(),
                )
            }),
        };
        let tools = Tools::default();
        let baked = bake_in(
            &app.0,
            &tools,
            &stage.0,
            &mut Default::default(),
            BakeMode::Production(None),
            Some(MixedSource {
                rust: &RustFact,
                composer: Some(composer),
            }),
            None,
        )
        .unwrap();
        let output = app.0.join("dist");
        baked.write_new(&output).unwrap();
        let mut seed = Seed::read(
            Some(&output.join("app.plan")),
            Some(&output.join("app.module.json")),
        )
        .unwrap()
        .unwrap();
        let mut producer = Producer::new(tools).unwrap();
        for round in 0..2 {
            let dev = producer
                .bake(&app.0, Some(&seed))
                .unwrap_or_else(|e| panic!("dev bake round {round} failed: {e}"));
            assert!(
                dev.warnings.is_empty(),
                "dev bake round {round} emitted unexpected warnings: {:?}",
                dev.warnings
            );
            assert_eq!(
                dev.plan, baked.plan,
                "round {round} dev plan must match Cargo-baked plan byte for byte"
            );
            let plan = exact_plan::Plan::decode(&dev.plan).unwrap();
            for (name, reader) in [
                ("r", true),
                ("copy", true),
                ("slow", false),
                ("slow#else", true),
            ] {
                let row = plan
                    .resources
                    .iter()
                    .find(|r| plan.str(r.name) == name)
                    .unwrap();
                assert_eq!(
                    (row.initial.len, row.initial_args.len, row.reader),
                    (0, 0, reader),
                    "round {round} resource `{name}`"
                );
            }
            seed = Seed::new(&dev.plan, &rust_sources).unwrap();
        }
    }

    fn copy_local_auth(app: &Path) {
        let package = app.join("node_modules/@exact/local-auth");
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/local-auth");
        std::fs::create_dir_all(&package).unwrap();
        for file in ["package.json", "exact.json"] {
            std::fs::copy(source.join(file), package.join(file)).unwrap();
        }
        for platform in ["apple", "android", "web"] {
            std::fs::create_dir_all(package.join(platform)).unwrap();
            std::fs::copy(
                source.join(platform).join("exact.json"),
                package.join(platform).join("exact.json"),
            )
            .unwrap();
        }
    }

    #[test]
    fn mixed_seeded_dev_bake_defers_module_tainted_rust_sites_and_fails_closed_when_untainted() {
        if !exact_js::ENGINE_LINKED {
            return;
        }
        struct Rust;
        impl DataSource for Rust {
            fn app_id(&self) -> &str {
                "test.mixed.taint"
            }
            fn grants(&self) -> &str {
                "device.local-auth purpose.lock\n"
            }
            fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
                let arg = args.first().and_then(Value::as_str).unwrap_or("none");
                Ok(Value::str(&format!("{source}:{arg}")))
            }
        }

        let app = Scratch::new(&std::env::temp_dir()).unwrap();
        let stage = Scratch::new(&std::env::temp_dir()).unwrap();
        copy_local_auth(&app.0);

        let contract_src = r#"use localAuthStatus, LocalAuthStatus from "@exact/local-auth"

component App
  resource status = localAuthStatus() as shape LocalAuthStatus
  resource jsUntainted = jsPlain() as shape string
  resource rustUntainted = rustShared("plain") as shape string
  resource rustTainted = rustShared(status.state) as shape string
  resource rustOnlyTainted = rustSecret(status.state) as shape string
  view
    column
      text status.state
      text jsUntainted
      text rustUntainted
      text rustTainted
      text rustOnlyTainted
      if status.available
        Guarded()

component Guarded
  resource rustOwned = rustGuarded() as shape string
  view
    text rustOwned
"#;
        std::fs::write(app.0.join("app.contract"), contract_src).unwrap();
        std::fs::write(
            app.0.join("app.ts"),
            "import type { TypeScriptSources, TypeScriptAnswer } from './app.contract.d.ts';\n\
export const appId = 'test.mixed.taint';\n\
export const grants = 'device.local-auth purpose.lock\\n';\n\
const sources: TypeScriptSources = { jsPlain: () => 'ts-plain' };\n\
export const answer: TypeScriptAnswer = (source, args, store, storage, native) => sources[source](args, store, storage, native);\n",
        )
        .unwrap();

        let rust_names = vec![
            "rustShared".to_string(),
            "rustSecret".to_string(),
            "rustGuarded".to_string(),
        ];
        let composer = Composer {
            rust_sources: rust_names.clone(),
            compose: Box::new(|module| {
                Box::new(
                    exact_data::Mixed::new(
                        module,
                        Rust,
                        &["jsPlain"],
                        &["rustShared", "rustSecret", "rustGuarded"],
                    )
                    .unwrap(),
                )
            }),
        };
        let tools = Tools::default();
        let cargo_baked = bake_in(
            &app.0,
            &tools,
            &stage.0,
            &mut Default::default(),
            BakeMode::Production(None),
            Some(MixedSource {
                rust: &Rust,
                composer: Some(composer),
            }),
            None,
        )
        .unwrap();

        let check_plan = |plan_bytes: &[u8], label: &str| {
            let plan = exact_plan::Plan::decode(plan_bytes).unwrap();
            let by_name = |name: &str| {
                plan.resources
                    .iter()
                    .find(|r| plan.str(r.name) == name)
                    .unwrap_or_else(|| panic!("{label}: missing `{name}`"))
            };
            let plain_row = by_name("rustUntainted");
            assert!(
                plain_row.initial.len > 0,
                "{label}: untainted Rust site must stay baked"
            );
            assert_eq!(
                Value::from_bytes(plan.bytes(plain_row.initial)).unwrap(),
                Value::str("rustShared:plain")
            );
            assert!(
                by_name("jsUntainted").initial.len > 0,
                "{label}: untainted JS site must stay baked"
            );
            for tainted in ["status", "rustTainted", "rustOnlyTainted"] {
                assert_eq!(
                    by_name(tainted).initial.len,
                    0,
                    "{label}: tainted site `{tainted}` must have empty initial"
                );
            }
            for row in plan
                .resources
                .iter()
                .filter(|r| plan.str(r.source) == "rustGuarded")
            {
                assert_eq!(
                    row.initial.len,
                    0,
                    "{label}: owned tainted site `{}` must have empty initial",
                    plan.str(row.name)
                );
            }
        };
        check_plan(&cargo_baked.plan, "cargo bake");

        let output = app.0.join("dist");
        cargo_baked.write_new(&output).unwrap();
        let mut seed = Seed::read(
            Some(&output.join("app.plan")),
            Some(&output.join("app.module.json")),
        )
        .unwrap()
        .unwrap();

        let mut producer = Producer::new(tools).unwrap();
        for round in 0..2 {
            let dev = producer.bake(&app.0, Some(&seed)).unwrap();
            assert!(
                dev.warnings.is_empty(),
                "dev round {round} must not emit deferred-at-bake warnings: {:?}",
                dev.warnings
            );
            check_plan(&dev.plan, &format!("dev bake round {round}"));
            seed = Seed::new(&dev.plan, &rust_names).unwrap();
        }

        // Removing taint from a previously unbaked Rust resource fails closed until Cargo bakes it.
        std::fs::write(
            app.0.join("app.contract"),
            contract_src.replace("rustSecret(status.state)", "rustSecret(\"static\")"),
        )
        .unwrap();
        let error = producer
            .bake(&app.0, Some(&seed))
            .err()
            .expect("untainted Rust site with no baked value must fail closed");
        assert!(
            error.contains("rustOnlyTainted")
                && error.contains("has no baked value; a Cargo bake supplies it"),
            "{error}"
        );
    }

    #[test]
    fn mixed_seeded_dev_bake_checks_initial_args_and_tracks_site_entropy_and_runner_sources() {
        if !exact_js::ENGINE_LINKED {
            return;
        }
        struct Rust;
        impl DataSource for Rust {
            fn app_id(&self) -> &str {
                "test.mixed.seed"
            }
            fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
                let arg = match args.first() {
                    Some(v) if v.as_str().is_some() => v.as_str().unwrap().to_string(),
                    Some(Value::Number(n)) => n.to_string(),
                    _ => "none".to_string(),
                };
                Ok(Value::str(&format!("{source}:{arg}")))
            }
        }

        let app = Scratch::new(&std::env::temp_dir()).unwrap();
        let stage = Scratch::new(&std::env::temp_dir()).unwrap();

        let contract_src = r#"shape Viewport
  width: number
shape Hero
  available: bool

component App
  resource vp = exactViewport() as shape Viewport
  resource hero = exactGeometry("hero") as shape Hero
  resource id = jsUuid() as shape string
  resource rustOne = rustEcho("one") as shape string
  resource rustTwo = rustEcho("two") as shape string
  resource rustAfterUuid = rustGated() when id != "" as shape string
  resource rustFromViewport = rustViewport(vp.width) as shape string
  view
    column id="hero"
      text id
      text rustOne
      text rustTwo
      text rustAfterUuid
      text rustFromViewport
"#;
        let ts_uuid_only = "import type { TypeScriptSources, TypeScriptAnswer } from './app.contract.d.ts';\n\
export const appId = 'test.mixed.seed';\n\
export const grants = '';\n\
const sources: TypeScriptSources = {\n\
  jsUuid: () => crypto.randomUUID(),\n\
};\n\
export const answer: TypeScriptAnswer = (source, args, store, storage, native) => sources[source](args, store, storage, native);\n";
        std::fs::write(app.0.join("app.contract"), contract_src).unwrap();
        std::fs::write(app.0.join("app.ts"), ts_uuid_only).unwrap();

        let rust_names = vec![
            "rustEcho".to_string(),
            "rustGated".to_string(),
            "rustViewport".to_string(),
        ];
        let composer = Composer {
            rust_sources: rust_names.clone(),
            compose: Box::new(|module| {
                Box::new(
                    exact_data::Mixed::new(
                        module,
                        Rust,
                        &["jsUuid"],
                        &["rustEcho", "rustGated", "rustViewport"],
                    )
                    .unwrap(),
                )
            }),
        };
        let tools = Tools::default();
        let cargo_baked = bake_in(
            &app.0,
            &tools,
            &stage.0,
            &mut Default::default(),
            BakeMode::Production(None),
            Some(MixedSource {
                rust: &Rust,
                composer: Some(composer),
            }),
            None,
        )
        .unwrap();

        let check_plan = |plan_bytes: &[u8], label: &str| {
            let plan = exact_plan::Plan::decode(plan_bytes).unwrap();
            let by_name = |name: &str| {
                plan.resources
                    .iter()
                    .find(|r| plan.str(r.name) == name)
                    .unwrap_or_else(|| panic!("{label}: missing `{name}`"))
            };
            assert_eq!(
                Value::from_bytes(plan.bytes(by_name("rustOne").initial)).unwrap(),
                Value::str("rustEcho:one"),
                "{label}: rustOne"
            );
            assert_eq!(
                Value::from_bytes(plan.bytes(by_name("rustTwo").initial)).unwrap(),
                Value::str("rustEcho:two"),
                "{label}: rustTwo"
            );
            assert_eq!(
                by_name("rustAfterUuid").initial.len,
                0,
                "{label}: rustAfterUuid must omit initial because id drew crypto.randomUUID()"
            );
            assert!(
                by_name("rustFromViewport").initial.len > 0,
                "{label}: rustFromViewport reads runner-owned exactViewport and must stay baked"
            );
            assert!(
                by_name("hero").initial.len > 0,
                "{label}: the runner answers exactGeometry, so no module's clock taints it"
            );
        };
        check_plan(&cargo_baked.plan, "cargo bake");

        let output = app.0.join("dist");
        cargo_baked.write_new(&output).unwrap();
        let seed = Seed::read(
            Some(&output.join("app.plan")),
            Some(&output.join("app.module.json")),
        )
        .unwrap()
        .unwrap();

        let mut producer = Producer::new(tools).unwrap();
        // 1. Per-site entropy (`crypto.randomUUID()`, with module ambient taint still false):
        let dev = producer.bake(&app.0, Some(&seed)).unwrap();
        check_plan(&dev.plan, "dev bake (uuid only)");

        // 2. Module ambient clock (`Date.now()`) must NOT taint runner-answered sources.
        std::fs::write(
            app.0.join("app.ts"),
            ts_uuid_only.replace(
                "jsUuid: () => crypto.randomUUID(),",
                "jsUuid: () => `${Date.now()}-${crypto.randomUUID()}`,",
            ),
        )
        .unwrap();
        let dev_ambient = producer.bake(&app.0, Some(&seed)).unwrap();
        check_plan(
            &dev_ambient.plan,
            "dev bake (ambient clock + exactViewport)",
        );

        // 3. Changing a seeded Rust resource's arguments must fail closed rather than pairing
        // the previous value with new `initial_args`.
        std::fs::write(app.0.join("app.ts"), ts_uuid_only).unwrap();
        std::fs::write(
            app.0.join("app.contract"),
            contract_src.replace("rustEcho(\"one\")", "rustEcho(\"changed\")"),
        )
        .unwrap();
        let error = producer
            .bake(&app.0, Some(&seed))
            .err()
            .expect("changed arguments on a seeded Rust site must require a Cargo bake");
        assert!(
            error.contains("rustOne") && error.contains("arguments changed"),
            "{error}"
        );
    }

    #[test]
    fn mixed_seeded_dev_bake_defers_until_settled_matches_each_entropy_and_falls_back_on_rewrap() {
        if !exact_js::ENGINE_LINKED {
            return;
        }
        struct Rust;
        impl DataSource for Rust {
            fn app_id(&self) -> &str {
                "test.mixed.order"
            }
            fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
                let arg = args.first().and_then(Value::as_str).unwrap_or("none");
                Ok(Value::str(&format!("{source}:{arg}")))
            }
        }

        let app = Scratch::new(&std::env::temp_dir()).unwrap();
        let stage = Scratch::new(&std::env::temp_dir()).unwrap();

        let contract_src = r#"component App
  state tag = "init"
  resource rustEarly = rustBeforeUuid(tag) as shape string
  resource jsClean = jsPlain() as shape string
  resource rustFromJs = rustAfterJs(jsClean) as shape string
  resource ids = jsIds() as shape string[]
  resource perItem = jsMemberUuid(it) for it in ids key=it as shape string
  resource rustFromEach = rustEachGated() when perItem.length > 0 as shape string
  resource rootData = rustRoot("keep") as shape string
  resource id = jsUuid() as shape string
  resource jsLater = jsClock() as shape string
  action setTag
    tag = id
  task syncTag key=id
    after(1000, setTag)
  view
    column
      text rustEarly
      text rustFromJs
      text rustFromEach
      text rootData
      text id
      text jsLater
      Panel()

component Panel
  resource data = rustPanel() as shape string
  view
    text data
"#;
        let ts_src = "import type { TypeScriptSources, TypeScriptAnswer } from './app.contract.d.ts';\n\
export const appId = 'test.mixed.order';\n\
export const grants = '';\n\
const sources: TypeScriptSources = {\n\
  jsPlain: () => 'plain',\n\
  jsIds: () => ['a', 'b'],\n\
  jsMemberUuid: () => crypto.randomUUID(),\n\
  jsUuid: () => crypto.randomUUID(),\n\
  jsClock: () => String(Date.now()),\n\
};\n\
export const answer: TypeScriptAnswer = (source, args, store, storage, native) => sources[source](args, store, storage, native);\n";
        std::fs::write(app.0.join("app.contract"), contract_src).unwrap();
        std::fs::write(app.0.join("app.ts"), ts_src).unwrap();

        let rust_names = vec![
            "rustBeforeUuid".to_string(),
            "rustAfterJs".to_string(),
            "rustEachGated".to_string(),
            "rustRoot".to_string(),
            "rustPanel".to_string(),
        ];
        let js_names = ["jsPlain", "jsIds", "jsMemberUuid", "jsUuid", "jsClock"];
        let composer = Composer {
            rust_sources: rust_names.clone(),
            compose: Box::new(move |module| {
                Box::new(
                    exact_data::Mixed::new(
                        module,
                        Rust,
                        &js_names,
                        &[
                            "rustBeforeUuid",
                            "rustAfterJs",
                            "rustEachGated",
                            "rustRoot",
                            "rustPanel",
                        ],
                    )
                    .unwrap(),
                )
            }),
        };
        let tools = Tools::default();
        let cargo_baked = bake_in(
            &app.0,
            &tools,
            &stage.0,
            &mut Default::default(),
            BakeMode::Production(None),
            Some(MixedSource {
                rust: &Rust,
                composer: Some(composer),
            }),
            None,
        )
        .unwrap();

        let check_tainted_and_clean = |plan_bytes: &[u8], root_name: &str, label: &str| {
            let plan = exact_plan::Plan::decode(plan_bytes).unwrap();
            let by_name = |name: &str| {
                plan.resources
                    .iter()
                    .find(|r| plan.str(r.name) == name)
                    .unwrap_or_else(|| panic!("{label}: missing `{name}`"))
            };
            for tainted in [
                "rustEarly",
                "jsClean",
                "rustFromJs",
                "rustFromEach",
                "id",
                "jsLater",
            ] {
                assert_eq!(
                    by_name(tainted).initial.len,
                    0,
                    "{label}: tainted resource `{tainted}` must omit initial"
                );
            }
            assert_eq!(
                Value::from_bytes(plan.bytes(by_name(root_name).initial)).unwrap(),
                Value::str("rustRoot:keep"),
                "{label}: untainted root resource must keep baked value"
            );
            let panel = plan
                .resources
                .iter()
                .find(|r| plan.str(r.source) == "rustPanel")
                .unwrap_or_else(|| panic!("{label}: missing rustPanel"));
            assert_eq!(
                Value::from_bytes(plan.bytes(panel.initial)).unwrap(),
                Value::str("rustPanel:none"),
                "{label}: untainted child Panel resource must keep baked value"
            );
        };
        check_tainted_and_clean(&cargo_baked.plan, "rootData", "cargo bake");

        let output = app.0.join("dist");
        cargo_baked.write_new(&output).unwrap();
        let seed = Seed::read(
            Some(&output.join("app.plan")),
            Some(&output.join("app.module.json")),
        )
        .unwrap()
        .unwrap();
        let mut producer = Producer::new(tools).unwrap();

        // 1. Unchanged app: Rust resources declared BEFORE JS UUID / ambient-clock sources
        //    and gated by an `each` UUID family must succeed identically to Cargo bake.
        let dev = producer.bake(&app.0, Some(&seed)).unwrap();
        check_tainted_and_clean(&dev.plan, "rootData", "dev bake (unchanged)");

        // 2. Also verify `for` member UUID alone (without module-ambient `Date.now()`) taints
        //    `rustFromEach` identically in Cargo and dev bakes.
        let ts_no_clock = ts_src.replace("String(Date.now())", "'steady'");
        std::fs::write(app.0.join("app.ts"), &ts_no_clock).unwrap();
        let cargo_no_clock = bake_in(
            &app.0,
            &Tools::default(),
            &stage.0,
            &mut Default::default(),
            BakeMode::Production(None),
            Some(MixedSource {
                rust: &Rust,
                composer: Some(Composer {
                    rust_sources: rust_names.clone(),
                    compose: Box::new(move |module| {
                        Box::new(
                            exact_data::Mixed::new(
                                module,
                                Rust,
                                &js_names,
                                &[
                                    "rustBeforeUuid",
                                    "rustAfterJs",
                                    "rustEachGated",
                                    "rustRoot",
                                    "rustPanel",
                                ],
                            )
                            .unwrap(),
                        )
                    }),
                }),
            }),
            None,
        )
        .unwrap();
        let cargo_nc_plan = exact_plan::Plan::decode(&cargo_no_clock.plan).unwrap();
        fn nc_by<'a>(plan: &'a exact_plan::Plan, name: &str) -> &'a exact_plan::ResourcesRow {
            plan.resources
                .iter()
                .find(|r| plan.str(r.name) == name)
                .unwrap()
        }
        assert_eq!(
            nc_by(&cargo_nc_plan, "rustFromEach").initial.len,
            0,
            "Cargo bake must aggregate `each` member UUID entropy onto family site"
        );
        assert_eq!(
            nc_by(&cargo_nc_plan, "rustEarly").initial.len,
            0,
            "Cargo bake must omit task-keyed UUID dependent declared before UUID"
        );
        assert!(
            nc_by(&cargo_nc_plan, "rustFromJs").initial.len > 0,
            "without ambient clock, rustFromJs stays baked"
        );
        let nc_seed = Seed::new(&cargo_no_clock.plan, &rust_names).unwrap();
        let dev_nc = producer.bake(&app.0, Some(&nc_seed)).unwrap();
        let dev_nc_plan = exact_plan::Plan::decode(&dev_nc.plan).unwrap();
        assert_eq!(nc_by(&dev_nc_plan, "rustFromEach").initial.len, 0);
        assert_eq!(nc_by(&dev_nc_plan, "rustEarly").initial.len, 0);
        assert!(nc_by(&dev_nc_plan, "rustFromJs").initial.len > 0);

        // 3. Wrapping `Panel()` in a `box` (changing its expanded `data#<hash>` name) and
        //    renaming single-site `rootData` -> `rootRenamed` keep their baked values via
        //    the unambiguous source fallback.
        std::fs::write(app.0.join("app.ts"), ts_src).unwrap();
        let rewrapped = contract_src
            .replace("      Panel()", "      box\n        Panel()")
            .replace("rootData", "rootRenamed");
        std::fs::write(app.0.join("app.contract"), &rewrapped).unwrap();
        let dev_rewrapped = producer.bake(&app.0, Some(&seed)).unwrap();
        check_tainted_and_clean(
            &dev_rewrapped.plan,
            "rootRenamed",
            "dev bake (rewrapped Panel + renamed root)",
        );

        // 4. Changing arguments on the renamed single-site resource still fails closed.
        std::fs::write(
            app.0.join("app.contract"),
            rewrapped.replace("rustRoot(\"keep\")", "rustRoot(\"other\")"),
        )
        .unwrap();
        let err = producer
            .bake(&app.0, Some(&seed))
            .err()
            .expect("changed args on renamed single-site resource must fail closed");
        assert!(
            err.contains("rootRenamed") && err.contains("arguments changed"),
            "{err}"
        );
    }

    #[test]
    fn mixed_seeded_dev_bake_defers_plan_tainted_seeds_and_checks_each_site() {
        if !exact_js::ENGINE_LINKED {
            return;
        }
        struct Rust;
        impl DataSource for Rust {
            fn app_id(&self) -> &str {
                "test.mixed.sites"
            }
            fn grants(&self) -> &str {
                "device.local-auth purpose.lock\n"
            }
            fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
                let arg = args.first().and_then(Value::as_str).unwrap_or("none");
                Ok(Value::str(&format!("{source}:{arg}")))
            }
        }
        let app = Scratch::new(&std::env::temp_dir()).unwrap();
        let stage = Scratch::new(&std::env::temp_dir()).unwrap();
        copy_local_auth(&app.0);
        let contract_src = r#"use localAuthStatus, LocalAuthStatus from "@exact/local-auth"

routes nav
  tab home "/"
  tab settings "/settings"
component App
  resource status = localAuthStatus() as shape LocalAuthStatus
  resource js = jsPlain() as shape string
  resource a = rustRow() as shape string
  resource w = rustWidth() as shape string
  view
    column
      text status.state
      text js
      text a
      text w
      for t in nav.tabs key=t.name
        column role="tabpanel" id=`panel-${t.name}`
          Child(keyVal=t.name)

component Child
  props
    keyVal: string
  resource keyed = rustKeyed(keyVal) as shape string
  view
    text keyed
"#;
        let ts = |extra: &str| {
            format!(
                "import type {{ TypeScriptSources, TypeScriptAnswer }} from './app.contract.d.ts';\n\
export const appId = 'test.mixed.sites';\n\
export const grants = 'device.local-auth purpose.lock\\n';\n\
const sources: TypeScriptSources = {{ jsPlain: () => 'plain',{extra} }};\n\
export const answer: TypeScriptAnswer = (source, args, store, storage, native) => sources[source](args, store, storage, native);\n"
            )
        };
        std::fs::write(app.0.join("app.contract"), contract_src).unwrap();
        std::fs::write(app.0.join("app.ts"), ts("")).unwrap();
        let rust_names = ["rustRow", "rustWidth", "rustKeyed"]
            .map(String::from)
            .to_vec();
        let composer = Composer {
            rust_sources: rust_names.clone(),
            compose: Box::new(|module| {
                Box::new(
                    exact_data::Mixed::new(
                        module,
                        Rust,
                        &["jsPlain"],
                        &["rustRow", "rustWidth", "rustKeyed"],
                    )
                    .unwrap(),
                )
            }),
        };
        let cargo_baked = bake_in(
            &app.0,
            &Tools::default(),
            &stage.0,
            &mut Default::default(),
            BakeMode::Production(None),
            Some(MixedSource {
                rust: &Rust,
                composer: Some(composer),
            }),
            None,
        )
        .unwrap();
        // A resource by its name, or a component's by its source.
        let initial = |bytes: &[u8], name: &str| {
            let plan = exact_plan::Plan::decode(bytes).unwrap();
            let row = (plan.resources.iter())
                .find(|r| plan.str(r.name) == name || plan.str(r.source) == name)
                .unwrap_or_else(|| panic!("missing `{name}`"));
            (row.initial.len > 0).then(|| Value::from_bytes(plan.bytes(row.initial)).unwrap())
        };
        assert_eq!(
            initial(&cargo_baked.plan, "rustKeyed"),
            Some(Value::str("rustKeyed:home"))
        );
        let seed = Seed::new(&cargo_baked.plan, &rust_names).unwrap();
        let mut producer = Producer::new(Tools::default()).unwrap();

        // The second tab's instance asks with arguments the seed does not hold; the plan
        // compiles the first instance's answer, as the Cargo bake did.
        let dev = producer.bake(&app.0, Some(&seed)).unwrap();
        assert_eq!(
            initial(&dev.plan, "rustKeyed"),
            Some(Value::str("rustKeyed:home"))
        );

        // A new site of a source that had one is not the old site renamed.
        let added = contract_src.replace(
            "  view\n    column\n",
            "  resource b = rustRow() as shape string\n  view\n    column\n      text b\n",
        );
        std::fs::write(app.0.join("app.contract"), added).unwrap();
        let error = producer
            .bake(&app.0, Some(&seed))
            .err()
            .expect("an unseeded site");
        assert!(error.contains("`b` has no baked value"), "{error}");

        // A gate on the module source keeps `w` out of the bake: an old seed for it is not
        // used, so each generation's reader sees the same pending `w`.
        let gated = contract_src
            .replace(
                "rustWidth() as",
                "rustWidth() when status.state != \"denied\" as",
            )
            .replace(
                "  view\n    column\n",
                "  resource check = jsCheck(w) as shape string\n  view\n    column\n      text check\n",
            );
        std::fs::write(app.0.join("app.contract"), gated).unwrap();
        let check =
            " jsCheck: ([w]) => { if (w !== '') throw new Error(`seeded ${w}`); return 'ok'; }";
        std::fs::write(app.0.join("app.ts"), ts(check)).unwrap();
        let mut seed = seed;
        for generation in 0..2 {
            let dev = (producer.bake(&app.0, Some(&seed)))
                .unwrap_or_else(|e| panic!("generation {generation}: {e}"));
            assert_eq!(initial(&dev.plan, "w"), None);
            seed = Seed::new(&dev.plan, &rust_names).unwrap();
        }
    }
}
