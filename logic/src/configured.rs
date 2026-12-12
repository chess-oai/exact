//! A concrete default constructor selected by an app's generated host entry.

/// Give an app's host a Default data type without retaining runtime policy switches.
#[macro_export]
macro_rules! configured {
    ($name:ident,$data:ty,$factory:expr) => {
        struct $name($crate::Swappable<$data>);
        impl Default for $name {
            fn default() -> Self {
                Self(($factory)())
            }
        }
        impl $crate::exact_runner::DataSourceWrapper for $name {
            fn queued_send_replacer(
                &mut self,
                source: Option<&str>,
            ) -> Option<$crate::exact_runner::QueuedSendReplacer> {
                $crate::exact_runner::DataSource::queued_send_replacer(&mut self.0, source)
            }
            fn prepare_snapshot(
                &mut self,
                module: Option<$crate::exact_runner::SnapshotModule<'_>>,
                deadline: std::time::Instant,
            ) -> Result<(), $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::prepare_snapshot(&mut self.0, module, deadline)
            }
            fn take_storage_changed(&mut self) -> bool {
                $crate::exact_runner::DataSource::take_storage_changed(&mut self.0)
            }
            fn note_storage_changed(&mut self) {
                $crate::exact_runner::DataSource::note_storage_changed(&mut self.0)
            }
            fn sequence_advanced(&mut self, key: &str, order: &str) -> bool {
                $crate::exact_runner::DataSource::sequence_advanced(&mut self.0, key, order)
            }
            fn set_document_owner(&mut self, owner: u64) {
                $crate::exact_runner::DataSource::set_document_owner(&mut self.0, owner)
            }

            fn rendering_document(&self) -> bool {
                $crate::exact_runner::DataSource::rendering_document(&self.0)
            }

            fn render_web(
                &mut self,
                render: Option<std::sync::Arc<$crate::exact_runner::RenderWeb>>,
            ) {
                $crate::exact_runner::DataSource::render_web(&mut self.0, render)
            }

            fn app_id(&self) -> &str {
                $crate::exact_runner::DataSource::app_id(&self.0)
            }
            fn launch(&self) -> Option<$crate::exact_runner::request::Launch> {
                $crate::exact_runner::DataSource::launch(&self.0)
            }
            fn preloads(&self) -> &[$crate::exact_runner::request::Preload] {
                $crate::exact_runner::DataSource::preloads(&self.0)
            }
            fn grants(&self) -> &str {
                $crate::exact_runner::DataSource::grants(&self.0)
            }
            fn revision(&self) -> Option<&str> {
                $crate::exact_runner::DataSource::revision(&self.0)
            }
            fn ready(&self) -> bool {
                $crate::exact_runner::DataSource::ready(&self.0)
            }
            fn canvas_surfaces(&self) -> Vec<(String, usize)> {
                $crate::exact_runner::DataSource::canvas_surfaces(&self.0)
            }
            fn draw_2d(
                &mut self,
                surface: &str,
                args: &[$crate::exact_plan::Value],
                ctx: &$crate::exact_runner::exact_canvas::Context2d,
                frame: &$crate::exact_runner::exact_canvas::Frame,
            ) -> Result<bool, $crate::exact_runner::exact_canvas::DrawError> {
                $crate::exact_runner::DataSource::draw_2d(&mut self.0, surface, args, ctx, frame)
            }
            fn draw(
                &mut self,
                request: &$crate::exact_runner::DrawRequest<'_>,
                ctx: &$crate::exact_runner::exact_canvas::Context2d,
            ) -> $crate::exact_runner::Drawn {
                $crate::exact_runner::DataSource::draw(&mut self.0, request, ctx)
            }
            fn canvases_retired(&mut self, retired: &[(u64, u32)]) {
                $crate::exact_runner::DataSource::canvases_retired(&mut self.0, retired)
            }
            fn preload(&self) -> Result<bool, $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::preload(&self.0)
            }
            fn ambient_taint(&self, source: &str) -> (bool, bool) {
                $crate::exact_runner::DataSource::ambient_taint(&self.0, source)
            }
            fn dropped_reply(
                &mut self,
                store: &mut $crate::exact_runner::Store,
                outcome: &$crate::exact_runner::Outcome,
            ) {
                $crate::exact_runner::DataSource::dropped_reply(&mut self.0, store, outcome)
            }
            fn abandoned_work_in_flight(&self) -> bool {
                $crate::exact_runner::DataSource::abandoned_work_in_flight(&self.0)
            }
            fn when_preloaded(&self, wake: Box<dyn FnOnce() + Send>) {
                $crate::exact_runner::DataSource::when_preloaded(&self.0, wake)
            }
            fn configure_storage(
                &mut self,
                data: std::path::PathBuf,
                cache: std::path::PathBuf,
                temporary: std::path::PathBuf,
            ) -> Result<(), $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::configure_storage(
                    &mut self.0,
                    data,
                    cache,
                    temporary,
                )
            }
            fn continuation(
                &mut self,
                token: u64,
            ) -> Option<Box<dyn FnOnce() -> $crate::exact_runner::Outcome + Send>> {
                $crate::exact_runner::DataSource::continuation(&mut self.0, token)
            }
            fn configure_secrets(
                &mut self,
                secrets: std::sync::Arc<dyn $crate::exact_runner::SharedSecrets>,
            ) -> Result<(), $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::configure_secrets(&mut self.0, secrets)
            }
            fn host_continuation(&self, token: u64) -> bool {
                $crate::exact_runner::DataSource::host_continuation(&self.0, token)
            }
            fn placement(&self) -> $crate::exact_runner::Placement {
                $crate::exact_runner::DataSource::placement(&self.0)
            }
            fn interrupt(&self) -> Option<$crate::exact_runner::Interrupt> {
                $crate::exact_runner::DataSource::interrupt(&self.0)
            }
            fn native(&self) -> Option<$crate::exact_runner::Native> {
                $crate::exact_runner::DataSource::native(&self.0)
            }
            fn overlay(
                &mut self,
                source: &str,
                args: &[$crate::exact_runner::Value],
                answer: &$crate::exact_runner::Value,
                writes: &[$crate::exact_runner::Write<'_>],
            ) -> Result<Option<$crate::exact_runner::Overlaid>, $crate::exact_runner::DataError>
            {
                $crate::exact_runner::DataSource::overlay(&mut self.0, source, args, answer, writes)
            }
            fn forgotten(
                &mut self,
                store: &$crate::exact_runner::Store,
                in_flight: &[$crate::exact_runner::InFlight<'_>],
            ) {
                $crate::exact_runner::DataSource::forgotten(&mut self.0, store, in_flight)
            }
            fn dispatch(
                &mut self,
                token: u64,
                store: &$crate::exact_runner::Store,
            ) -> $crate::exact_runner::Dispatch {
                $crate::exact_runner::DataSource::dispatch(&mut self.0, token, store)
            }
            fn release(
                &mut self,
                store: &$crate::exact_runner::Store,
            ) -> Vec<(u64, $crate::exact_runner::Dispatch)> {
                $crate::exact_runner::DataSource::release(&mut self.0, store)
            }
            fn discard(&mut self, token: u64) {
                $crate::exact_runner::DataSource::discard(&mut self.0, token)
            }
            fn background(
                &mut self,
                store: &$crate::exact_runner::Store,
            ) -> Option<$crate::exact_runner::Request> {
                $crate::exact_runner::DataSource::background(&mut self.0, store)
            }
            fn background_landed(
                &mut self,
                store: &$crate::exact_runner::Store,
                outcome: $crate::exact_runner::Outcome,
            ) -> Result<Option<$crate::exact_runner::Request>, $crate::exact_runner::DataError>
            {
                $crate::exact_runner::DataSource::background_landed(&mut self.0, store, outcome)
            }
            fn background_state(&self) -> Option<$crate::exact_runner::BackgroundState> {
                $crate::exact_runner::DataSource::background_state(&self.0)
            }
            fn keep_sent(
                &mut self,
                store: &$crate::exact_runner::Store,
                let_go: &[$crate::exact_runner::InFlight<'_>],
                refused: bool,
            ) -> Vec<Option<u64>> {
                $crate::exact_runner::DataSource::keep_sent(&mut self.0, store, let_go, refused)
            }
            fn keeps_sent(&self, fetch: u64) -> bool {
                $crate::exact_runner::DataSource::keeps_sent(&self.0, fetch)
            }
            fn timer_before_reply(
                &mut self,
                store: &$crate::exact_runner::Store,
                in_flight: $crate::exact_runner::InFlight<'_>,
                fetch: Option<u64>,
            ) -> Option<(u64, $crate::exact_runner::Request)> {
                $crate::exact_runner::DataSource::timer_before_reply(
                    &mut self.0,
                    store,
                    in_flight,
                    fetch,
                )
            }
            fn module_landed(
                &mut self,
                store: &mut $crate::exact_runner::Store,
                token: u64,
                outcome: $crate::exact_runner::Outcome,
            ) -> Result<(), $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::module_landed(&mut self.0, store, token, outcome)
            }
            fn take_reports(&mut self) -> Vec<$crate::exact_runner::Report> {
                $crate::exact_runner::DataSource::take_reports(&mut self.0)
            }
            fn module_delivery(
                &mut self,
                store: &mut $crate::exact_runner::Store,
                token: u64,
                outcome: $crate::exact_runner::Outcome,
            ) -> Result<Option<$crate::exact_runner::Request>, $crate::exact_runner::DataError>
            {
                $crate::exact_runner::DataSource::module_delivery(
                    &mut self.0,
                    store,
                    token,
                    outcome,
                )
            }
            fn take_logs(&mut self) -> Vec<String> {
                $crate::exact_runner::DataSource::take_logs(&mut self.0)
            }
            fn parse_tool(
                &mut self,
                fetch: Option<u64>,
                continuation: Option<u64>,
                store: &mut $crate::exact_runner::Store,
                source: &str,
                args: &[$crate::exact_plan::Value],
                outcome: $crate::exact_runner::Outcome,
            ) -> Result<$crate::exact_runner::Answer, $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::parse_tool(
                    &mut self.0,
                    fetch,
                    continuation,
                    store,
                    source,
                    args,
                    outcome,
                )
            }

            fn module_identity(
                &self,
                source: &str,
            ) -> Option<$crate::exact_runner::ModuleIdentity> {
                $crate::exact_runner::DataSource::module_identity(&self.0, source)
            }

            fn take_aborted(&mut self) -> Vec<u64> {
                $crate::exact_runner::DataSource::take_aborted(&mut self.0)
            }
            fn abort_wake(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
                $crate::exact_runner::DataSource::abort_wake(&mut self.0, wake)
            }
            fn changes(&mut self, changed: $crate::exact_runner::Changed) {
                $crate::exact_runner::DataSource::changes(&mut self.0, changed)
            }
            fn bind(&mut self, plan: &$crate::exact_plan::Plan) {
                $crate::exact_runner::DataSource::bind(&mut self.0, plan)
            }
            fn adopt(
                &mut self,
                source: &str,
                args: &[$crate::exact_plan::Value],
                value: &$crate::exact_plan::Value,
            ) {
                $crate::exact_runner::DataSource::adopt(&mut self.0, source, args, value)
            }
            fn activate(&mut self) -> Result<(), $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::activate(&mut self.0)
            }
            fn activate_for_validation(&mut self) -> Result<(), $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::activate_for_validation(&mut self.0)
            }
            fn replacement(
                &self,
                plan: &[u8],
                receipt: &str,
                module: Vec<u8>,
            ) -> Result<Self, $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::replacement(&self.0, plan, receipt, module)
                    .map(Self)
            }
            fn query(
                &mut self,
                source: &str,
                args: &[$crate::exact_plan::Value],
            ) -> Result<$crate::exact_plan::Value, $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::query(&mut self.0, source, args)
            }
            fn answer(
                &mut self,
                store: &mut $crate::exact_runner::Store,
                source: &str,
                args: &[$crate::exact_plan::Value],
            ) -> Result<$crate::exact_runner::Answer, $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::answer(&mut self.0, store, source, args)
            }
            fn parse(
                &mut self,
                store: &mut $crate::exact_runner::Store,
                source: &str,
                args: &[$crate::exact_plan::Value],
                outcome: $crate::exact_runner::Outcome,
            ) -> Result<$crate::exact_runner::Answer, $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::parse(&mut self.0, store, source, args, outcome)
            }
            fn answer_for(
                &mut self,
                target: $crate::exact_runner::Target,
                store: &mut $crate::exact_runner::Store,
                source: &str,
                args: &[$crate::exact_plan::Value],
            ) -> Result<$crate::exact_runner::Answer, $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::answer_for(
                    &mut self.0,
                    target,
                    store,
                    source,
                    args,
                )
            }
            fn more_for(
                &mut self,
                target: $crate::exact_runner::Target,
            ) -> Vec<$crate::exact_runner::Request> {
                $crate::exact_runner::DataSource::more_for(&mut self.0, target)
            }
            fn parse_fetch_for(
                &mut self,
                target: $crate::exact_runner::Target,
                fetch: Option<u64>,
                store: &mut $crate::exact_runner::Store,
                source: &str,
                args: &[$crate::exact_plan::Value],
                outcome: $crate::exact_runner::Outcome,
            ) -> Result<Option<$crate::exact_runner::Answer>, $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::parse_fetch_for(
                    &mut self.0,
                    target,
                    fetch,
                    store,
                    source,
                    args,
                    outcome,
                )
            }
            fn parse_for(
                &mut self,
                target: $crate::exact_runner::Target,
                store: &mut $crate::exact_runner::Store,
                source: &str,
                args: &[$crate::exact_plan::Value],
                outcome: $crate::exact_runner::Outcome,
            ) -> Result<$crate::exact_runner::Answer, $crate::exact_runner::DataError> {
                $crate::exact_runner::DataSource::parse_for(
                    &mut self.0,
                    target,
                    store,
                    source,
                    args,
                    outcome,
                )
            }
        }
    };
}
