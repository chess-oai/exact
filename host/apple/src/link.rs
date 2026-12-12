//! What this archive links beyond the core (LLP 1047.001 D2, D5).
//!
//! @ref LLP 1047 D6 (a host refuses a plan that uses what it doesn't link)
//! @ref LLP 1047.001 D2 (one composition per app), D5 (refused before anything changes)
//!
//! An app archive is one composition (LLP 1031: an embedder links one), so
//! the set is the process's: the generated entry names it before the first
//! runtime exists, and every boot — the first, a reload, a delivered
//! candidate — admits its plan against it after decoding.

pub use exact_runner::{Capability, Uses};
use exact_runner::{DataSource, DeviceLinks, RunnerLinks};
use std::sync::OnceLock;

static LINKED: OnceLock<Uses> = OnceLock::new();

/// Every capability: what an entry that names none links (a hand-written
/// `host!`, a development build).
pub const ALL: Uses = {
    let mut uses = Uses::NONE;
    let mut i = 0;
    while i < Capability::ALL.len() {
        uses = uses.with(Capability::ALL[i]);
        i += 1;
    }
    uses
};

/// Name this archive's linked set. The first call wins: the entry makes it
/// at the first `exact_create`, before any boot.
pub fn set(linked: Uses) {
    let _ = LINKED.set(linked);
}

/// This archive's linked set; every capability until an entry names one.
pub fn linked() -> Uses {
    LINKED.get().copied().unwrap_or(ALL)
}

/// The kernel's style grammars and grid layout, which a native host links
/// by use (LLP 1047.001 D3, D10), and the families' kernel code the host's
/// core paths reach ([`families`]): each `Some` is registered at boot.
#[derive(Clone, Copy)]
pub struct Grammars {
    backdrop: Option<fn()>,
    segments: Option<fn()>,
    timelines: Option<fn()>,
    wide_colors: Option<fn()>,
    grid: Option<fn()>,
    svg: Option<fn()>,
    effects: Option<fn()>,
    animation_grammar: Option<fn()>,
    transition_grammar: Option<fn()>,
    gradient_grammar: Option<fn()>,
    filter_grammar: Option<fn()>,
    clip_path_grammar: Option<fn()>,
    markdown: Option<fn()>,
}

/// The gradient grammar and the serializer its values cross by.
fn link_gradients() {
    exact_kernel::style::link_gradients();
    crate::gradient::link_json();
}

/// The grid rows' grammars and the algorithm, which Apple links together
/// (D10).
fn link_grid() {
    exact_kernel::style::link_grid();
    exact_kernel::layout::link_grid_layout();
}

impl Grammars {
    /// Every grammar.
    pub const ALL: Grammars = Grammars::of(ALL);

    /// The grammars `uses` needs. Wide colours are linked always: the web
    /// decides them from the plan's strings and the data crate's source,
    /// which a native entry does not read.
    pub const fn of(uses: Uses) -> Grammars {
        Grammars {
            backdrop: if uses.has(Capability::Backdrop) {
                Some(exact_kernel::style::link_backdrop_filter)
            } else {
                None
            },
            segments: if uses.has(Capability::Segments) {
                Some(exact_kernel::style::link_segments)
            } else {
                None
            },
            timelines: if uses.has(Capability::Timelines) {
                Some(exact_kernel::timeline::link)
            } else {
                None
            },
            wide_colors: Some(exact_kernel::style::link_wide_colors),
            grid: if uses.has(Capability::Grid) {
                Some(link_grid)
            } else {
                None
            },
            svg: if uses.has(Capability::Svg) {
                Some(families::link_svg)
            } else {
                None
            },
            effects: if uses.has(Capability::Effects) {
                Some(families::link_effects)
            } else {
                None
            },
            animation_grammar: if uses.has(Capability::Animations) {
                Some(exact_kernel::style::link_animations)
            } else {
                None
            },
            transition_grammar: if uses.has(Capability::Transitions) {
                Some(exact_kernel::style::link_transitions)
            } else {
                None
            },
            gradient_grammar: if uses.has(Capability::Gradients) {
                Some(link_gradients)
            } else {
                None
            },
            // An SVG's filters parse by `filter`'s grammar too.
            filter_grammar: if uses.has(Capability::Effects) || uses.has(Capability::Svg) {
                Some(exact_kernel::style::link_filter)
            } else {
                None
            },
            // `clip-path` is the core's mask on Apple (`apple_uses`).
            clip_path_grammar: Some(exact_kernel::style::link_clip_path),
            markdown: if uses.has(Capability::Markdown) {
                Some(crate::markup::link_reader)
            } else {
                None
            },
        }
    }

    /// Register them.
    pub fn link(self) {
        for link in [
            self.backdrop,
            self.segments,
            self.timelines,
            self.wide_colors,
            self.grid,
            self.svg,
            self.effects,
            self.animation_grammar,
            self.transition_grammar,
            self.gradient_grammar,
            self.filter_grammar,
            self.clip_path_grammar,
            self.markdown,
        ]
        .into_iter()
        .flatten()
        {
            link();
        }
    }
}

/// The families' kernel code the host's core paths call (LLP 1047.001 D10):
/// registered at boot when the composition links the family ([`Grammars`]),
/// so an archive without it names none of that code. Unregistered, each
/// answers what a plan without the family needs, which is all admission lets
/// such an archive run.
pub(crate) mod families {
    use exact_kernel::svg::filter::{Filter, FilterList};
    use exact_kernel::{style::ColorValue, Kernel, NodeRef, ViewId};
    use std::{collections::HashSet, sync::OnceLock};

    type Sources = fn(&Kernel, ViewId) -> HashSet<ViewId>;
    type Blended = fn(&Kernel, &NodeRef<'_>) -> bool;
    type BoxFilter = fn(&FilterList, ColorValue, bool) -> Option<Filter>;

    static SVG: OnceLock<(Sources, Blended)> = OnceLock::new();
    static EFFECTS: OnceLock<BoxFilter> = OnceLock::new();

    /// SVG: the nodes a scene reads, and whether a node is drawn into one.
    pub fn link_svg() {
        let _ = SVG.set((
            exact_kernel::svg::scene_sources,
            exact_kernel::svg::in_blended_scene,
        ));
    }

    /// Box effects: a box's `filter` resolved to its program.
    pub fn link_effects() {
        let _ = EFFECTS.set(exact_kernel::svg::scene::box_filter);
    }

    /// The nodes `root`'s scene reads; none without SVG.
    pub(crate) fn scene_sources(kernel: &Kernel, root: ViewId) -> HashSet<ViewId> {
        SVG.get()
            .map_or_else(HashSet::new, |svg| (svg.0)(kernel, root))
    }

    /// Whether `node` is drawn into an SVG's pixels; never without SVG.
    pub(crate) fn in_blended_scene(kernel: &Kernel, node: &NodeRef<'_>) -> bool {
        SVG.get().is_some_and(|svg| (svg.1)(kernel, node))
    }

    /// A box's `filter` as its program; none without box effects.
    pub(crate) fn box_filter(list: &FilterList, text: ColorValue, dark: bool) -> Option<Filter> {
        EFFECTS.get().and_then(|filter| filter(list, text, dark))
    }
}

/// The host's I/O (LLP 1047.001): the app's bindings and the stores they
/// keep, and the executor that runs a source's requests over them. Linked
/// when the plan keeps answers or the app's grants name I/O.
#[derive(Clone, Copy)]
pub struct IoLinks {
    /// The process-start work, independent of any session.
    pub preloads: fn() -> Option<Box<dyn crate::launch_preloads::LaunchWork>>,
    /// Bind the app's grants: [`crate::store::endowed`].
    pub endow: fn(&str, &str, bool) -> crate::store::Endowed,
    /// Reconcile or tear down the presence vault on commit: [`crate::store::reconcile_presence`].
    pub presence: PresenceLink,
    /// Read the stores only on an explicitly requested refresh.
    pub snapshot: StoreSnapshot,
    /// Start the executor: [`crate::executor::start_io`].
    pub start: StartIo,
    /// Write a canvas capture's image under the app's `fs.write` grants.
    pub write_file: AppFileWrite,
    /// Copy an app file a share names for the sheet, under the app's
    /// `fs.read` grants: [`crate::picker::share_copy`].
    pub share_copy: ShareCopy,
    /// Tell the app's widgets its store changed: [`crate::store::widget_changed`].
    pub widget_changed: fn(&str),
}

/// How [`IoLinks`] copies an app file a share names (`{"path","to"}`) under
/// the grants, from the app's roots (none where it has no storage), and
/// answers the share's JSON.
pub type ShareCopy = fn(&str, &str, Option<&[std::path::PathBuf; 3]>) -> String;

/// How [`IoLinks`] writes an image at an app path among the app's roots
/// (`app:/data`, `app:/cache`, `app:/tmp`), under the `fs.write` lines of
/// the grants narrowed by a source's scope, or names the refusal.
pub type AppFileWrite = fn(
    &[std::path::PathBuf; 3],
    &str,
    Option<&str>,
    &str,
    &[u8],
) -> Result<(), (&'static str, String)>;

/// Read a linked app's stores through its endowed bindings, or say why the
/// read cannot be used.
pub type StoreSnapshot =
    fn(Option<&ibex2::host::Bindings>, &str) -> Result<Vec<(String, Vec<u8>)>, String>;

/// How [`IoLinks`] reconciles or tears down the presence vault when a boot or
/// reload commits (LLP 1133.010 D4).
pub type PresenceLink = fn(
    Option<&ibex2::host::Bindings>,
    &str,
    &str,
) -> Option<(exact_runner::presence::Backend, Option<String>)>;

/// How [`IoLinks`] starts the executor: over the bindings, for the grants,
/// waking the presenter through the hook.
pub type StartIo = fn(
    Option<ibex2::host::Bindings>,
    &str,
    Option<(crate::executor::WakeFn, *mut std::ffi::c_void)>,
) -> Box<dyn crate::executor::Io>;

impl IoLinks {
    /// The platform's.
    pub const LINKED: IoLinks = IoLinks {
        preloads: crate::launch_preloads::linked,
        endow: crate::store::endowed::<true>,
        presence: crate::store::reconcile_presence::<true>,
        snapshot: crate::store::snapshot_for,
        start: crate::executor::start_io,
        write_file: crate::host::canvas_capture::write,
        share_copy: crate::picker::share_copy,
        widget_changed: crate::store::widget_changed,
    };
}

/// A turn's family work (LLP 1047.001 D10): after its commits, which
/// `Host::finish` runs in this order, the documents a source's answers
/// watch (I/O), then, after the resize rounds, the SVG scenes the batch
/// owes; and through the turn, the motion: what Core Animation plays, the
/// exits, the layout and height transitions, and the list rows' moves.
/// Each is `None` when the composition does not link its family, so the
/// archive names none of its code.
pub struct TurnLinks<D: DataSource> {
    /// Reconcile the watched documents with the answers' (`doc_watch`).
    pub documents: Option<fn(&mut crate::Host<D>)>,
    /// Send the SVG scenes laid out, moved or restyled this turn.
    pub svg: Option<fn(&mut crate::Host<D>, &mut crate::batch::Batch)>,
    /// The turn's motion: what Core Animation plays (`svg_lower`: boxes',
    /// SVG paths' and live filters'), exits, layout and height transitions
    /// and list moves. Linked when anything can move, as the engine is;
    /// where nothing moves each finds nothing to do, so it is not linked.
    pub motion: Option<TurnMotion<D>>,
    /// The drags: a transform drag's and a height drag's handles, packets,
    /// pairs and holds (LLP 1057; `transform_drag.rs`, `height_drag.rs`).
    /// Linked by `drag`; where it is not, no handle is ever registered, so
    /// the turn has none to reconcile or emit and an entry point refuses.
    pub drag: Option<DragLinks<D>>,
    /// Canvas 2D and canvas captures (LLP 1056; `canvas2d.rs`,
    /// `canvas_capture.rs`). Linked by `surfaces`; where it is not, a plan
    /// has no canvas, so a turn has no canvas work and surface work is the
    /// presenter's alone.
    pub canvas: Option<CanvasLinks<D>>,
}

/// [`TurnLinks::canvas`]'s parts, each where the host reaches it.
pub struct CanvasLinks<D: DataSource> {
    /// After a turn's layout: geometry, due draws and their lists, or the
    /// word that a deferred draw is owed.
    pub turn: fn(&mut crate::Host<D>, &mut crate::batch::Batch),
    /// A frame's tick: geometry, due draws and their lists.
    pub draw_turn: fn(&mut crate::Host<D>, &mut crate::batch::Batch),
    /// A display frame reached the canvases that asked for one.
    pub frame: fn(&mut crate::Host<D>),
    /// Whether a canvas wants the next frame and a deferred draw is owed,
    /// onto every batch.
    pub onto: fn(&crate::Host<D>, &mut crate::batch::Batch),
    /// At boot: this device's canvas limits.
    pub limits: fn(&mut crate::Host<D>),
    /// At boot: the app's Core Text measurer for Canvas 2D, with its context.
    pub text: fn(&mut crate::Host<D>, crate::canvas_text::CanvasTextFn, *mut std::ffi::c_void),
    /// Surface work for the presenter, a canvas capture as its own op.
    pub surface_work:
        fn(&mut crate::Host<D>, &mut crate::batch::Batch, &exact_runner::RequestOut, Option<&str>),
    /// At a turn's end: the captures that waited, and those let go.
    pub captures: fn(&mut crate::Host<D>, &mut crate::batch::Batch),
    /// The presenter's image for a capture (`fulfill_surface` kind 8).
    pub captured:
        fn(&mut crate::Host<D>, u64, &[u8], Option<AppFileWrite>) -> exact_runner::Outcome,
}

impl<D: DataSource> Clone for CanvasLinks<D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<D: DataSource> Copy for CanvasLinks<D> {}

/// [`TurnLinks::drag`]'s parts, each where the host reaches it.
pub struct DragLinks<D: DataSource> {
    /// A created view's transform-drag handlers.
    pub register_transform:
        fn(&mut crate::Host<D>, exact_kernel::ViewId, exact_kernel::NodeKey, bool, bool),
    /// After a commit: the transform handles' bindings.
    pub reconcile_transforms: fn(&mut crate::Host<D>, &mut crate::batch::Batch),
    /// The transform handles' geometry and pairs, after layout or a hold.
    pub emit_transforms: fn(&mut crate::Host<D>, &mut crate::batch::Batch),
    /// A hold that ended was a member of a transform pair.
    pub member_ended: fn(&mut crate::Host<D>, u64),
    /// One transform packet (`exact_transform_motion`).
    pub transform_motion: fn(&mut crate::Host<D>, &[u8]) -> crate::batch::WrappedBatch,
    /// A created view's `heightrelease` handler.
    pub track_height_handle: fn(&mut crate::Host<D>, exact_kernel::ViewId),
    /// At boot, after a commit and for an explicit height owner: the height
    /// handles and the owner they make.
    pub reconcile_heights: fn(&mut crate::Host<D>, &mut crate::batch::Batch, bool),
    /// A held height drag whose header no longer qualifies ends.
    pub cancel_invalid_height: fn(&mut crate::Host<D>),
    /// `exact_height_drag_begin`.
    pub height_begin:
        fn(&mut crate::Host<D>, exact_kernel::NodeKey, exact_kernel::NodeKey, f64) -> String,
    /// `exact_height_drag_update`.
    pub height_update: fn(&mut crate::Host<D>, u64, f64, f64, f64) -> String,
    /// `exact_height_drag_release`.
    pub height_release: fn(&mut crate::Host<D>, u64, f64, f64, f64) -> String,
}

impl<D: DataSource> Clone for DragLinks<D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<D: DataSource> Copy for DragLinks<D> {}

/// [`TurnLinks::motion`]'s parts, each where the turn reaches it.
pub struct TurnMotion<D: DataSource> {
    /// At boot, over the engine's first sync of the tree: which motion Core
    /// Animation plays and which the engine samples.
    pub boot: fn(&mut crate::Host<D>, &exact_kernel::motion::MotionSync),
    /// The same for each commit's sync.
    pub commit: fn(&mut crate::Host<D>, &exact_kernel::motion::MotionSync),
    /// Before sampling: hand over the transitions Core Animation plays.
    pub present: fn(&mut crate::Host<D>),
    /// After a turn's layout: the boxes' lowered animations it owes.
    pub turn: fn(&mut crate::Host<D>, &mut crate::batch::Batch),
    /// A receipt's exits (`-exact-exit-animation`), before its destroys.
    pub exits: fn(&mut crate::Host<D>, &exact_kernel::CommitReceipt, &mut crate::batch::Batch),
    /// Whether a destroyed view's `destroy` waits for an exit.
    pub exit_holds: fn(&mut crate::Host<D>, exact_kernel::ViewId, &mut crate::batch::Batch) -> bool,
    /// Start the exits the engine has not heard.
    pub play_exits: fn(&mut crate::Host<D>, &mut crate::batch::Batch),
    /// At a present: the exits that ended.
    pub end_exits: fn(&mut crate::Host<D>, &mut crate::batch::Batch),
    /// Before a commit's layout: the boxes a layout transition starts from.
    pub seed_layout:
        fn(&mut crate::Host<D>, &exact_kernel::CommitReceipt, &mut crate::batch::Batch),
    /// After a box's layout: its move, under its layout transition.
    pub observe_layout: fn(&mut crate::Host<D>, exact_kernel::NodeKey, &mut crate::batch::Batch),
    /// After a layout's observations.
    pub snap_layout: fn(&mut crate::Host<D>, &mut crate::batch::Batch),
    /// The height transitions' targets (`transition: height`).
    pub heights: fn(&mut crate::Host<D>) -> Result<(), String>,
    /// The heights the engine presents, for layout.
    pub height_samples: fn(&mut crate::Host<D>) -> Result<(), String>,
    /// A created or restyled view's `transition: height`.
    pub track_height: fn(&mut crate::Host<D>, exact_kernel::ViewId),
}

impl<D: DataSource> Clone for TurnMotion<D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<D: DataSource> Copy for TurnMotion<D> {}

/// Whether anything in a plan that `uses` can move: a spring or a hold, a
/// drag, keyframes, a timeline, or a transition CSS would play.
const fn moves(uses: Uses) -> bool {
    uses.has(Capability::Motion)
        || uses.has(Capability::Drag)
        || uses.has(Capability::Animations)
        || uses.has(Capability::Timelines)
        || uses.has(Capability::Transitions)
}

impl<D: DataSource> Clone for TurnLinks<D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<D: DataSource> Copy for TurnLinks<D> {}

impl<D: DataSource> TurnLinks<D> {
    /// What `uses` needs.
    pub const fn of(uses: Uses) -> TurnLinks<D> {
        TurnLinks {
            documents: if uses.has(Capability::Io) {
                Some(crate::Host::<D>::sync_documents)
            } else {
                None
            },
            svg: if uses.has(Capability::Svg) {
                Some(crate::Host::<D>::emit_svg_scenes)
            } else {
                None
            },
            motion: if moves(uses) {
                Some(TurnMotion {
                    boot: crate::Host::<D>::lower_motion,
                    commit: crate::Host::<D>::lower_committed_motion,
                    present: crate::Host::<D>::hand_over_transitions,
                    turn: crate::Host::<D>::emit_box_motion,
                    exits: crate::Host::<D>::begin_exits,
                    exit_holds: crate::Host::<D>::exit_holds,
                    play_exits: crate::Host::<D>::play_exits,
                    end_exits: crate::Host::<D>::end_exits,
                    seed_layout: crate::Host::<D>::seed_layout,
                    observe_layout: crate::Host::<D>::observe_layout,
                    snap_layout: crate::Host::<D>::snap_layout,
                    heights: crate::Host::<D>::sync_height_transitions,
                    height_samples: crate::Host::<D>::collect_height_samples,
                    track_height: crate::Host::<D>::track_height_transition,
                })
            } else {
                None
            },
            drag: if uses.has(Capability::Drag) {
                Some(DragLinks {
                    register_transform: crate::Host::<D>::register_transform_drag,
                    reconcile_transforms: crate::Host::<D>::reconcile_transform_drags,
                    emit_transforms: crate::Host::<D>::emit_transform_drags,
                    member_ended: crate::Host::<D>::transform_member_ended,
                    transform_motion: crate::Host::<D>::transform_motion_linked,
                    track_height_handle: crate::Host::<D>::track_height_handle,
                    reconcile_heights: crate::Host::<D>::reconcile_height_handles,
                    cancel_invalid_height: crate::Host::<D>::cancel_invalid_height_drag,
                    height_begin: crate::Host::<D>::height_drag_begin_linked,
                    height_update: crate::Host::<D>::height_drag_update_linked,
                    height_release: crate::Host::<D>::dispatch_height_measured_linked,
                })
            } else {
                None
            },
            canvas: if uses.has(Capability::Surfaces) {
                Some(CanvasLinks {
                    turn: crate::Host::<D>::canvas_turn,
                    draw_turn: crate::Host::<D>::canvas_draw_turn,
                    frame: crate::Host::<D>::canvas_frame,
                    onto: crate::Host::<D>::canvas_onto,
                    limits: crate::Host::<D>::canvas_limits,
                    text: crate::Host::<D>::set_canvas_text,
                    surface_work: crate::Host::<D>::canvas_surface_work,
                    captures: crate::Host::<D>::canvas_captures_turn,
                    captured: crate::Host::<D>::canvas_captured,
                })
            } else {
                None
            },
        }
    }
}

/// What a boot links (LLP 1047.001 D3): the runner's capabilities, its
/// device capabilities, the kernel's grammars and the host's I/O. An entry makes it in a
/// `const` from its set (`host!`), so the linker sees only what it names;
/// the public boots, which tests and tools use, link everything.
pub struct Links<D: DataSource> {
    /// The runner's capabilities (the router, lists, canvases, …).
    pub runner: RunnerLinks,
    /// The device capabilities (share, documents, pickers, notifications;
    /// authentication, which follows the grants, always).
    pub device: DeviceLinks<D>,
    /// The presenter found a packaged ActivityKit arm; false until it declares one.
    pub activities: bool,
    /// The kernel's style grammars.
    pub grammars: Grammars,
    /// The host's I/O; `None`, none (no request runs, nothing is kept).
    pub io: Option<IoLinks>,
    /// What the motion engine plays: everything, or settled values only
    /// when the plan animates nothing.
    pub engine: &'static exact_motion::EngineLinks,
    /// The runner's optional parts: native modules, tool calls and presence
    /// secrets (LLP 1047.001 D11).
    pub modules: exact_runner::ModuleLinks<D>,
    /// A turn's family work after its commits.
    pub turn: TurnLinks<D>,
    /// The content region an entry registers (LLP 1047.001 §9.8).
    pub regions: &'static dyn crate::host::region_seam::ContentRegions<D>,
}

impl<D: DataSource> Clone for Links<D> {
    fn clone(&self) -> Self {
        Links {
            runner: self.runner,
            device: self.device,
            activities: self.activities,
            grammars: self.grammars,
            io: self.io,
            engine: self.engine,
            modules: self.modules,
            turn: self.turn,
            regions: self.regions,
        }
    }
}

impl<D: DataSource> Links<D> {
    /// Every capability.
    pub const ALL: Links<D> = Links {
        runner: RunnerLinks::ALL,
        device: DeviceLinks::ALL,
        activities: false,
        grammars: Grammars::ALL,
        io: Some(IoLinks::LINKED),
        engine: &exact_motion::EngineLinks::ALL,
        modules: exact_runner::ModuleLinks::ALL,
        turn: TurnLinks::of(ALL),
        regions: &crate::host::LinkedRegions,
    };

    /// What `uses` needs; evaluated in a `const`, so nothing else is named.
    pub const fn of(uses: Uses) -> Links<D> {
        let all = RunnerLinks::ALL;
        Links {
            runner: RunnerLinks {
                surface_answer: if uses.has(Capability::Surfaces) {
                    all.surface_answer
                } else {
                    None
                },
                router: if uses.has(Capability::Router) {
                    all.router
                } else {
                    None
                },
                lists: if uses.has(Capability::Collections) {
                    all.lists
                } else {
                    None
                },
                canvas: if uses.has(Capability::Surfaces) {
                    all.canvas
                } else {
                    None
                },
                format: if uses.has(Capability::Format) {
                    all.format
                } else {
                    None
                },
                fold_accents: if uses.has(Capability::FoldAccents) {
                    all.fold_accents
                } else {
                    None
                },
                geometry: if uses.has(Capability::Geometry) {
                    all.geometry
                } else {
                    None
                },
                grants: if uses.has(Capability::Io) {
                    all.grants
                } else {
                    None
                },
                keyframes: if uses.has(Capability::Animations) {
                    all.keyframes
                } else {
                    None
                },
                text_axes: if uses.has(Capability::Transitions) || uses.has(Capability::Animations)
                {
                    all.text_axes
                } else {
                    None
                },
            },
            device: DeviceLinks {
                auth: DeviceLinks::<D>::ALL.auth,
                share: if uses.has(Capability::Share) {
                    DeviceLinks::<D>::ALL.share
                } else {
                    None
                },
                documents: if uses.has(Capability::Documents) {
                    DeviceLinks::<D>::ALL.documents
                } else {
                    None
                },
                picker: if uses.has(Capability::Picker) {
                    DeviceLinks::<D>::ALL.picker
                } else {
                    None
                },
            },
            activities: false,
            grammars: Grammars::of(uses),
            io: if uses.has(Capability::Io) {
                Some(IoLinks {
                    endow: if uses.has(Capability::Presence) {
                        crate::store::endowed::<true>
                    } else {
                        crate::store::endowed::<false>
                    },
                    presence: if uses.has(Capability::Presence) {
                        crate::store::reconcile_presence::<true>
                    } else {
                        crate::store::reconcile_presence::<false>
                    },
                    ..IoLinks::LINKED
                })
            } else {
                None
            },
            engine: if moves(uses) {
                &exact_motion::EngineLinks::ALL
            } else {
                &exact_motion::EngineLinks::SETTLE
            },
            modules: exact_runner::ModuleLinks {
                source_answer: None,
                unanswered_source: None,
                modules: if uses.has(Capability::Modules) {
                    exact_runner::ModuleLinks::<D>::ALL.modules
                } else {
                    exact_runner::ModuleLinks::<D>::NONE.modules
                },
                tools: if uses.has(Capability::Tools) {
                    exact_runner::ModuleLinks::<D>::ALL.tools
                } else {
                    exact_runner::ModuleLinks::<D>::NONE.tools
                },
                presence: if uses.has(Capability::Presence) {
                    exact_runner::ModuleLinks::<D>::ALL.presence
                } else {
                    exact_runner::ModuleLinks::<D>::NONE.presence
                },
                // As `RunnerLinks::text_axes`, which makes their engine.
                text_axes: if uses.has(Capability::Transitions) || uses.has(Capability::Animations)
                {
                    exact_runner::ModuleLinks::<D>::ALL.text_axes
                } else {
                    exact_runner::ModuleLinks::<D>::NONE.text_axes
                },
                // As `RunnerLinks::lists`, its instance half (LLP 1047.000 §9).
                lists: if uses.has(Capability::Collections) {
                    exact_runner::ModuleLinks::<D>::ALL.lists
                } else {
                    exact_runner::ModuleLinks::<D>::NONE.lists
                },
                // The voice table, the transport and MIDI: a plan's sounds,
                // sequences or MIDI, which the Sound and MIDI products play.
                audio: if uses.has(Capability::Sound) || uses.has(Capability::Midi) {
                    exact_runner::ModuleLinks::<D>::ALL.audio
                } else {
                    exact_runner::ModuleLinks::<D>::NONE.audio
                },
            },
            turn: TurnLinks::of(uses),
            regions: if uses.has(Capability::ContentRegions) {
                &crate::host::LinkedRegions
            } else {
                &crate::host::region_seam::NoRegions
            },
        }
    }
}

/// Refuses, each by name, what this Apple host does not run or present: the
/// document form `scrollBy(x, y)`, `compositionstart`/`compositionend`, plain
/// atoms (LLP 1045.000), and written ARIA positions, table row numbers, and
/// SVG shape `focus`/`blur`/`tabindex` on watchOS (LLP 1010 §6.5, #2787,
/// LLP 1166.001 D3, LLP 1055.000 D17), box-built grid row numbers on every
/// Apple host, and `-exact-control-size` on `input type="file"` or
/// `input type="color"` (LLP 1069.011.001 D8), which a development loop's
/// generation brings without the bake that refuses them.
pub(crate) fn check_supported(plan: &exact_plan::Plan) -> Result<(), crate::HostError> {
    let scroll = (cfg!(target_os = "watchos") && exact_runner::uses::runs_document_scroll_by(plan))
        .then(|| "`scrollBy(x, y)` is unavailable on watchOS".to_string());
    let composition = cfg!(target_os = "watchos")
        .then(|| {
            let mut names: Vec<&str> = plan
                .handlers
                .iter()
                .filter(|h| {
                    matches!(
                        h.event,
                        exact_plan::EventKind::Compositionstart
                            | exact_plan::EventKind::Compositionend
                    )
                })
                .map(|h| h.event.name())
                .collect();
            names.sort_unstable();
            names.dedup();
            (!names.is_empty()).then(|| format!("watchos does not support {}", names.join(", ")))
        })
        .flatten();
    let numbers = exact_runner::uses::refuse_aria_numbers(plan, "Apple hosts").err();
    let watch_numbers = cfg!(target_os = "watchos")
        .then(|| exact_runner::uses::native_aria_numbers(plan))
        .filter(|names| !names.is_empty())
        .map(|names| {
            let list: Vec<_> = names.into_iter().map(|n| format!("`{n}`")).collect();
            let verb = ["are", "is"][usize::from(list.len() == 1)];
            format!(
                "{} {verb} unavailable on watchOS: the watch driver does not report written ARIA positions or row counts; put it in the label text",
                list.join(", ")
            )
        });
    let atoms = (cfg!(target_os = "watchos") && exact_runner::uses::uses_plain_atoms(plan))
        .then(|| "`atoms` without `markup=\"markdown\"` is unavailable on watchOS".to_string());
    let file_size = exact_runner::uses::file_input_uses_control_size(plan).then(|| {
        "`-exact-control-size` is unavailable on `input type=\"file\"` on Apple hosts".to_string()
    });
    let color_size = exact_runner::uses::color_input_uses_control_size(plan).then(|| {
        "`-exact-control-size` is unavailable on `input type=\"color\"` on Apple hosts".to_string()
    });
    let svg_focus = (cfg!(target_os = "watchos")
        && exact_runner::uses::svg_element_uses_focus(plan))
    .then(|| {
        "`focus`, `blur` and `tabindex` on SVG elements are unavailable on watchOS (LLP 1055.000 D17)".to_string()
    });
    let refused: Vec<String> = scroll
        .into_iter()
        .chain(composition)
        .chain(numbers)
        .chain(watch_numbers)
        .chain(atoms)
        .chain(file_size)
        .chain(color_size)
        .chain(svg_focus)
        .collect();
    match refused.is_empty() {
        true => Ok(()),
        false => Err(crate::HostError::Unsupported(refused.join("; "))),
    }
}

/// The capabilities `plan` uses that `linked` lacks, by name; `None` when
/// it links them all. Calls [`missing_in`] with no asset root.
pub fn missing(plan: &exact_plan::Plan, linked: Uses) -> Option<String> {
    missing_in(plan, linked, None)
}

/// The capabilities `plan` uses that `linked` lacks, by name; `None` when
/// it links them all. Sniffs every bundled image's bytes as `bake/src/link.rs`
/// does: `data:` URLs always, and bundled assets under `asset_root` when given.
/// On the Mac, what its core presents itself ([`Uses::MAC_CORE`]) is never missing.
pub fn missing_in(
    plan: &exact_plan::Plan,
    linked: Uses,
    asset_root: Option<&std::path::Path>,
) -> Option<String> {
    let mut uses = exact_runner::uses::apple_uses(plan);
    if cfg!(target_os = "macos") {
        uses = uses.beyond(Uses::MAC_CORE);
    }
    let svg_caps = Uses::NONE.with(Capability::Svg).with(Capability::Effects);
    if !svg_caps.beyond(linked).beyond(uses).is_empty() && bundles_svg(plan, asset_root) {
        uses = uses.with(Capability::Svg).with(Capability::Effects);
    }
    let missing = uses.beyond(linked);
    (!missing.is_empty()).then(|| missing.to_string())
}

/// Whether a bundled image source of `plan` is an SVG by bytes (`data:` always,
/// and bundled files under `asset_root` when given). A source that cannot be
/// decoded or read under `asset_root` counts as one, matching `bake/src/link.rs`.
fn bundles_svg(plan: &exact_plan::Plan, asset_root: Option<&std::path::Path>) -> bool {
    exact_runner::uses::image_sources(plan)
        .iter()
        .filter_map(|source| source.bundled())
        .filter(|name| !name.is_empty())
        .any(|name| {
            if let Some(url) = name.strip_prefix("data:") {
                exact_runner::uses::data_url(url).is_none_or(|b| exact_svg_file::sniff(&b))
            } else if let Some(root) = asset_root {
                read_bundled_prefix(root, name).is_none_or(|b| exact_svg_file::sniff(&b))
            } else {
                false
            }
        })
}

/// Read up to 4096 bytes of a regular bundled asset strictly inside `root`.
fn read_bundled_prefix(root: &std::path::Path, name: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::path::Component;
    let rel = std::path::Path::new(name.trim_start_matches('/'));
    let mut components = rel.components();
    if !matches!(components.next(), Some(Component::Normal(_)))
        || !components.all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let base = std::fs::canonicalize(root).ok()?;
    let path = std::fs::canonicalize(base.join(rel)).ok()?;
    if path == base || !path.starts_with(&base) {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut prefix = Vec::new();
    file.take(4096).read_to_end(&mut prefix).ok()?;
    Some(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_holds_every_capability() {
        assert!(Capability::ALL.iter().all(|c| ALL.has(*c)));
    }

    #[test]
    fn io_links_the_presence_vault_only_when_selected() {
        struct Empty;
        impl DataSource for Empty {
            fn query(
                &mut self,
                _: &str,
                _: &[exact_plan::Value],
            ) -> Result<exact_plan::Value, exact_runner::DataError> {
                unreachable!()
            }
        }

        let grants = "secret.keep token user-presence optional";
        let memory = std::sync::Arc::new(ibex2::secrets::MemoryStore::new());
        crate::store::PLATFORM.with(|p| *p.borrow_mut() = Some(memory));
        for linked in [Uses::NONE.with(Capability::Io), ALL] {
            let io = Links::<Empty>::of(linked).io.unwrap();
            let endowed = (io.endow)(grants, "com.example.link.presence", false);
            assert!(endowed.unbound.is_none(), "{:?}", endowed.unbound);
            assert!(
                endowed.presence.is_none(),
                "uncommitted endowment must not reconcile the presence vault"
            );
            let presence = (io.presence)(
                endowed.bindings.as_ref(),
                grants,
                "com.example.link.presence",
            );
            assert_eq!(presence.is_some(), linked.has(Capability::Presence));
        }
        crate::store::PLATFORM.with(|p| *p.borrow_mut() = None);
    }

    /// The list engine's two halves come together or not at all: a runner
    /// runs neither unless both are linked (LLP 1047.000 §9).
    #[test]
    fn the_list_engine_links_both_halves_or_neither() {
        let without = Capability::ALL
            .into_iter()
            .filter(|c| *c != Capability::Collections)
            .fold(Uses::NONE, Uses::with);
        for uses in [ALL, Uses::NONE, without] {
            let links = Links::<()>::of(uses);
            assert_eq!(links.runner.lists.is_some(), links.modules.lists.linked());
            assert_eq!(
                links.runner.lists.is_some(),
                uses.has(Capability::Collections)
            );
        }
    }

    /// The runner's audio comes with the sound or the MIDI product, and
    /// with neither stays out.
    #[test]
    fn the_runners_audio_links_with_sound_or_midi() {
        use Capability::{Midi, Sound};
        for (uses, linked) in [
            (Uses::NONE, false),
            (Uses::NONE.with(Sound), true),
            (Uses::NONE.with(Midi), true),
            (ALL, true),
        ] {
            assert_eq!(Links::<()>::of(uses).modules.audio.linked(), linked);
        }
    }

    /// D5: a plan that uses what the archive doesn't link is named and
    /// refused; one within it is admitted.
    #[test]
    fn a_plan_beyond_the_linked_set_names_what_is_missing() {
        let grouped = contract::compile(
            "component A\n  view\n    list appearance=\"auto\"\n      section\n        text \"a\"\n",
        )
        .unwrap();
        let plain = contract::compile("component A\n  view\n    text \"a\"\n").unwrap();
        let without = Capability::ALL
            .into_iter()
            .filter(|c| *c != Capability::GroupedLists)
            .fold(Uses::NONE, Uses::with);
        assert_eq!(missing(&grouped, without).as_deref(), Some("grouped_lists"));
        assert_eq!(missing(&grouped, ALL), None);
        assert_eq!(missing(&plain, Uses::NONE), None);
        // `foldAccents` links by use; a binary without it refuses its plan by name.
        let folded =
            contract::compile("component A\n  view\n    text foldAccents(\"é\")\n").unwrap();
        assert!(Links::<()>::of(Uses::NONE).runner.fold_accents.is_none());
        assert!(Links::<()>::of(Uses::NONE.with(Capability::FoldAccents))
            .runner
            .fold_accents
            .is_some());
        assert_eq!(
            missing(&folded, Uses::NONE).as_deref(),
            Some("fold_accents")
        );
        assert_eq!(missing(&folded, ALL), None);
        // A grid and a table both lay out by the grid algorithm (D10).
        let without = Capability::ALL
            .into_iter()
            .filter(|c| *c != Capability::Grid)
            .fold(Uses::NONE, Uses::with);
        for view in [
            "view display=\"grid\"\n      text \"a\"",
            "table\n      tr\n        td\n          text \"a\"",
        ] {
            let plan = contract::compile(&format!("component A\n  view\n    {view}\n")).unwrap();
            assert_eq!(missing(&plan, without).as_deref(), Some("grid"), "{view}");
            assert_eq!(missing(&plan, ALL), None);
        }
    }

    /// D5 for the native roster: on hello's binary, which links nothing
    /// beyond the core, a plan that uses an entry is refused by its name.
    #[test]
    fn hellos_binary_refuses_each_native_entry_by_name() {
        let tools = contract::compile(
            "component A\n  state n = 0\n  tool bump writes \"Add one.\" = bump\n  action bump\n    n = n + 1\n  view\n    text \"a\"\n",
        )
        .unwrap();
        let mut view = contract::compile("component A\n  view\n    text \"a\"\n").unwrap();
        view.add_view("swatch-box", ("swatch", "@fixture/swatch"), true, &[], "");
        let compile = |view: &str, act: &str| {
            contract::compile(&format!(
                "component A\n  state on = true\n  action go\n    {act}\n  view\n    {view}\n"
            ))
            .unwrap()
        };
        let svg = compile(
            "svg viewBox=\"0 0 10 10\"\n      circle cx=5 cy=5 r=4",
            "on = false",
        );
        let image = compile("image \"assets/a.png\"", "on = false");
        let hatch = compile("view hatch=\"avatar\"", "on = false");
        let control = compile("input type=\"checkbox\"", "on = false");
        let traced = compile("button \"b\" press=go", "startTrace_EXPERIMENTAL()");
        let filtered = compile("text \"a\" filter=\"blur(2px)\"", "on = false");
        let animated = compile(
            "text \"a\" animation=(on ? \"none\" : \"none 1s\")",
            "on = false",
        );
        let exiting = compile("text \"a\" -exact-exit-animation=\"none\"", "on = false");
        let transitioned = compile("text \"a\" transition=\"opacity 1s\"", "on = false");
        let painted = compile(
            "box background-image=(on ? \"linear-gradient(#000, #fff)\" : \"none\")",
            "on = false",
        );
        let flying = compile("column sharedElement=\"hero\"", "on = false");
        let stuck = compile("column position=\"sticky\" top=0", "on = false");
        let awake = compile(
            "text \"a\" wakelock=(on ? \"screen\" : \"none\")",
            "on = false",
        );
        let routed = compile("column navigationKey=\"a\"\n      text \"a\"", "on = false");
        let sheet = compile(
            "column navigationKey=\"a\" navigationPresentation=\"modal\"",
            "on = false",
        );
        let selectable = compile(
            "text \"a\" user-select=(on ? \"text\" : \"auto\")",
            "on = false",
        );
        let placed = compile(
            "box grid-column=(on ? \"1 / span 2\" : \"auto\")",
            "on = false",
        );
        let activity = contract::compile(
            "shape ID\n  id: string\ncomponent A\n  resource live = exactActivities() as shape ID\n  view\n    text \"a\"\n",
        )
        .unwrap();
        let video = compile("video src=\"assets/a.mp4\"", "on = false");
        let frame = compile("iframe src=\"https://example.test\"", "on = false");
        let sound = compile("button \"b\" press=go", "stopSounds()");
        let midi = compile("button \"b\" press=go", "requestMIDIAccess()");
        let widget = contract::Widget {
            kind: "card".into(),
            title: None,
            description: None,
            families: vec!["systemSmall".into()],
            watch_families: vec![],
            component: "Card".into(),
            props: "Props".into(),
            refresh: "refresh".into(),
            requires_secrets: false,
            preview: serde_json::json!({"title": "preview"}),
            configuration: None,
        };
        let entry = contract::snapshot::compile(
            "shape Props\n  title: string\ncomponent Card\n  props\n    title: string\n  view\n    text title\n",
            &widget,
        )
        .unwrap();
        let canvas = compile("canvas surface=dot() width=40 height=40", "on = false");
        let searched = contract::compile(
            "shape E\n  id: string\ncomponent A\n  resource all = contentIndexEntries() as shape E\n  view\n    text \"a\"\n",
        )
        .unwrap();
        for (plan, name) in [
            (&tools, "tools"),
            (&view, "modules, native_views"),
            (&svg, "effects, svg"),
            (&image, "images"),
            (&hatch, "native_views"),
            (&control, "controls"),
            (&traced, "traces"),
            (&filtered, "effects"),
            (&animated, "animations"),
            (&exiting, "animations"),
            (&transitioned, "transitions"),
            (&painted, "gradients"),
            (&flying, "transitions, flights"),
            (&stuck, "sticky"),
            (&routed, "navigation"),
            (&sheet, "navigation"),
            (&placed, "grid"),
            (&activity, "activities, widgets"),
            (&awake, "wake_lock"),
            (&video, "video"),
            (&frame, "web_views"),
            (&sound, "sound"),
            (&midi, "midi"),
            (&selectable, "text_selection"),
            (&entry, "widgets"),
            (&canvas, "surfaces"),
            (&searched, "content_index"),
        ] {
            assert_eq!(missing(plan, Uses::NONE).as_deref(), Some(name));
            assert_eq!(missing(plan, ALL), None);
        }
    }

    /// A `dialog` is the dialogs family's on iOS and tvOS; the Mac's core
    /// presents it in its top layer.
    #[test]
    fn a_dialog_is_missing_only_where_its_family_presents_it() {
        let dialog =
            contract::compile("component A\n  view\n    dialog id=\"d\"\n      text \"a\"\n")
                .unwrap();
        let expected = (!cfg!(target_os = "macos")).then_some("dialogs");
        assert_eq!(missing(&dialog, Uses::NONE).as_deref(), expected);
        assert_eq!(missing(&dialog, ALL), None);
    }

    /// The grammars a native artifact links by use follow the use-set; Apple
    /// draws `clip-path` in its core, so that grammar is linked always.
    #[test]
    fn grammars_follow_the_use_set() {
        let none = Grammars::of(Uses::NONE);
        assert!(none.animation_grammar.is_none() && none.filter_grammar.is_none());
        assert!(none.clip_path_grammar.is_some());
        let with = |c| Grammars::of(Uses::NONE.with(c));
        assert!(with(Capability::Animations).animation_grammar.is_some());
        assert!(with(Capability::Effects).filter_grammar.is_some());
        assert!(with(Capability::Svg).filter_grammar.is_some());
        assert!(none.transition_grammar.is_none() && none.gradient_grammar.is_none());
        assert!(with(Capability::Transitions).transition_grammar.is_some());
        assert!(with(Capability::Gradients).gradient_grammar.is_some());
        assert!(none.markdown.is_none());
        assert!(with(Capability::Markdown).markdown.is_some());

        // Reorder synthesizes `transition: translate -exact-spring(300,30,1)` and
        // `transition: none` on list rows at runtime (#1851), so virtualized and
        // grouped `listStyle` reorder plans with no authored transition style must
        // link `link_transitions`.
        for source in [
            "component A\n  state rows = [\"a\", \"b\"]\n  action drop(item: string, before: option<string>)\n    rows = rows\n  view\n    list id=\"rows\" virtualized=true estimated-item-height=20 height=100 reorderdrop=drop\n      for x in rows key=x\n        column reorderFor=\"rows\" height=20\n          text x\n",
            "component A\n  state rows = [\"a\", \"b\"]\n  action drop(item: string, before: option<string>)\n    rows = rows\n  view\n    list id=\"rows\" listStyle=\"inset-grouped\" reorderdrop=drop\n      section\n        for x in rows key=x\n          column reorderFor=\"rows\" height=20\n            text x\n",
        ] {
            let reorder_only = contract::compile(source).unwrap();
            let reorder_uses = exact_runner::uses::apple_uses(&reorder_only);
            assert!(reorder_uses.has(Capability::Transitions));
            assert!(
                Grammars::of(reorder_uses)
                    .transition_grammar
                    .is_some_and(|f| std::ptr::fn_addr_eq(
                        f,
                        exact_kernel::style::link_transitions as fn()
                    )),
                "reorder plan must link exact_kernel::style::link_transitions"
            );
        }
    }

    #[test]
    fn document_scroll_by_and_element_form_boot_on_apple() {
        let doc = contract::compile(
            "component A\n  state zero = 0\n  action down\n    scrollBy(50, 200)\n    scrollBy(1 / zero, 50)\n  view\n    button \"Down\" testId=\"down\" press=down\n",
        )
        .unwrap()
        .encode();
        let (mut host, _boot) = crate::Host::boot(
            &doc,
            (),
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            200.,
        )
        .expect("document scrollBy(x, y) must boot on macOS/iOS/tvOS");
        let k = host.runner().kernel();
        let button_id = k.node_by_key(k.find_by_test_id("down")[0]).unwrap().id;
        let batch = host.dispatch_at(button_id, exact_runner::Event::Press, 0.);
        assert!(
            batch.contains(r#"{"op":"command","name":"scrollBy","args":[50,200]"#),
            "{batch}"
        );
        assert!(
            batch.contains(r#"{"op":"command","name":"scrollBy","args":[null,50]"#),
            "{batch}"
        );

        let elem = contract::compile(
            "component A\n  action down\n    scrollBy(\"port\", 0, 200)\n  view\n    scroll id=\"port\" height=100\n      button \"Down\" press=down\n",
        )
        .unwrap()
        .encode();
        assert!(crate::Host::boot(
            &elem,
            (),
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            200.,
        )
        .is_ok());
    }

    /// Set positions and real-table row numbers boot on Apple hosts; box-built
    /// grid row numbers are still refused by name, as the bake refuses them.
    #[test]
    fn a_written_aria_number_is_refused_at_apple_boot() {
        let native = contract::compile(
            "component A\n  view\n    column\n      table aria-rowcount=100\n        tr aria-rowindex=40\n          td\n            text \"Row 40\"\n      column role=\"listbox\" aria-label=\"Fruits\"\n        text \"Apple\" role=\"option\" aria-posinset=5 aria-setsize=100\n",
        )
        .unwrap()
        .encode();
        assert!(crate::Host::boot(
            &native,
            (),
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            200.,
        )
        .is_ok());

        let grid = contract::compile(
            "component A\n  action down\n    scrollBy(0, 200)\n  view\n    column role=\"grid\" aria-rowcount=100\n      row role=\"row\" aria-rowindex=12\n        text \"B\" role=\"gridcell\"\n      button \"Down\" press=down\n",
        )
        .unwrap()
        .encode();
        let refused = crate::Host::boot(
            &grid,
            (),
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            200.,
        )
        .map(|_| ());
        assert!(
            matches!(&refused, Err(crate::HostError::Unsupported(why)) if why.starts_with("`aria-rowcount`, `aria-rowindex` are unavailable on Apple hosts: a native host presents only a real `table`") && !why.contains("scrollBy(x, y)")),
            "{refused:?}"
        );
    }

    #[test]
    fn plain_atoms_boot_on_apple_and_require_markdown_capability() {
        let source = "atom mention prefix=\"@\"\ncomponent A\n  view\n    column\n      textarea value=\"@ada \" atoms=\"mention\"\n      text \"*hi* @ada\" atoms=\"mention\"\n";
        let compiled = contract::compile(source).unwrap();
        assert!(check_supported(&compiled).is_ok());
        assert_eq!(missing(&compiled, Uses::NONE).as_deref(), Some("markdown"));
        assert!(missing(&compiled, Uses::NONE.with(Capability::Markdown)).is_none());
        let plan = compiled.encode();
        crate::Host::boot(
            &plan,
            (),
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            200.,
        )
        .unwrap();
    }

    #[test]
    fn select_and_input_control_size_boot_on_apple_alongside_buttons_and_segments() {
        let src = r##"component A
  state n = 1
  view
    column
      select -exact-control-size="small"
        option "One"
      input -exact-control-size="mini" value=""
      input type=(true ? "text" : "color") -exact-control-size="small" value=""
      input type="file" id="unset-file" -exact-control-size="unset"
      input type="file" id="trap-file" -exact-control-size=(range(n).length > 0 ? "unset" : "unset")
      input type="color" value="#000000" -exact-control-size=(range(n).length > 0 ? "unset" : "unset")
      input type="search" -exact-control-size="large" value=""
      input type="checkbox" -exact-control-size="small" checked=false aria-label="Check"
      input type="range" -exact-control-size="small" value=50 min=0 max=100 aria-label="Range"
      button "Go" appearance="auto" -exact-control-size="small"
      row role="tablist" -exact-control-size="large"
        button role="tab" "A"
      list appearance="auto"
        section
          row
            text "Wi-Fi"
            input type="checkbox" switch checked=false aria-label="Wi-Fi"
"##;
        let bytes = contract::compile(src).unwrap().encode();
        assert!(crate::Host::boot(
            &bytes,
            (),
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            200.,
        )
        .is_ok());

        // Apple presenters create no native control for `input type="file"` or
        // `input type="color"`, so `-exact-control-size` on either is refused at boot.
        for (kind, src) in [
            (
                "file",
                "component A\n  view\n    input type=\"file\" id=\"f\" -exact-control-size=\"large\"\n",
            ),
            (
                "color",
                "component A\n  view\n    input type=\"color\" value=\"#000000\" -exact-control-size=\"small\"\n",
            ),
        ] {
            let refused_bytes = contract::compile(src).unwrap().encode();
            let refused = crate::Host::boot(
                &refused_bytes,
                (),
                Box::new(exact_kernel::MonospaceMeasurer::default()),
                300.,
                200.,
            )
            .map(|_| ());
            assert!(
                matches!(&refused, Err(crate::HostError::Unsupported(why))
                    if why.contains("-exact-control-size") && why.contains(kind) && why.contains("Apple hosts")),
                "{kind}: {refused:?}"
            );
        }
    }

    #[test]
    fn composition_events_boot_and_dispatch_through_apple_abi() {
        let bytes = contract::compile(
            r#"component A
  state log = ""
  action note(tag: string, v: string)
    log = `${log}[${tag}:${v}]`
  view
    column
      input testId="field" value="" compositionstart=note("s") compositionend=note("e")
      textarea testId="area" value="" compositionstart=note("ts") compositionend=note("te")
      text log testId="log"
"#,
        )
        .unwrap()
        .encode();
        let mut bridge = crate::abi::Bridge::new();
        bridge.boot(&bytes, (), crate::abi::Hooks::none(), 300., 200.);
        let view = |tid: &str| {
            let k = bridge.host.as_ref().unwrap().runner().kernel();
            k.node_by_key(k.find_by_test_id(tid)[0]).unwrap().id
        };
        let (field, area) = (view("field"), view("area"));
        for (id, kind, payload) in [
            (field, 74, "seed"),
            (field, 75, "seed日"),
            (area, 74, "a\nb"),
            (area, 75, "a\nb漢"),
        ] {
            let len = bridge.input_write(payload.as_bytes());
            let n = bridge.dispatch(id, kind, len, 0.);
            let out = std::str::from_utf8(bridge.output_bytes(n as usize)).unwrap();
            assert!(out.contains("\"error\":null"), "{kind}: {out}");
        }
        let log_key = bridge
            .host
            .as_ref()
            .unwrap()
            .runner()
            .kernel()
            .find_by_test_id("log")[0];
        let log = bridge
            .host
            .as_ref()
            .unwrap()
            .runner()
            .kernel()
            .node_by_key(log_key)
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text);
        assert_eq!(log, Some("[s:seed][e:seed日][ts:a\nb][te:a\nb漢]"));
    }

    #[test]
    fn svg_shape_focus_boots_on_apple_hosts() {
        for (kind, attr) in [
            ("tabindex", "tabindex=0"),
            ("focus", "focus=go"),
            ("blur", "blur=go"),
            ("all", "tabindex=0 focus=go blur=go press=go"),
        ] {
            let src = format!(
                "component A\n  action go\n    let x = 0\n  view\n    svg width=40 height=40\n      path d=\"M0 0 L20 20\" {attr}\n"
            );
            let bytes = contract::compile(&src).unwrap().encode();
            let booted = crate::Host::boot(
                &bytes,
                (),
                Box::new(exact_kernel::MonospaceMeasurer::default()),
                300.,
                200.,
            )
            .map(|_| ());
            assert!(booted.is_ok(), "{kind}: {booted:?}");
        }
    }

    #[test]
    fn missing_in_sniffs_bundled_assets_and_blocks_escapes() {
        let base = std::env::temp_dir().join(format!("exact-link-svg-{}", std::process::id()));
        let root = base.join("bundle");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(base.join("outside.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(root.join("assets/a.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(
            root.join("assets/icon.svg"),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        )
        .unwrap();
        std::fs::write(
            root.join("assets/disguised.png"),
            b"<?xml version=\"1.0\"?>\n<svg/>",
        )
        .unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(base.join("outside.png"), root.join("assets/escape.png"))
            .unwrap();

        let images = Uses::NONE.with(Capability::Images);
        let plan_for = |src: &str| {
            contract::compile(&format!("component A\n  view\n    image \"{src}\"\n")).unwrap()
        };
        for (src, expected) in [
            ("assets/a.png", None),
            ("/assets/a.png", None),
            ("assets/icon.svg", Some("effects, svg")),
            ("/assets/icon.svg", Some("effects, svg")),
            ("assets/disguised.png", Some("effects, svg")),
            ("assets/missing.png", Some("effects, svg")),
            ("../outside.png", Some("effects, svg")),
            ("assets/escape.png", Some("effects, svg")),
            ("data:image/png;base64,iVBORw0KGgo=", None),
            ("data:image/svg+xml,%3Csvg%2F%3E", Some("effects, svg")),
        ] {
            let plan = plan_for(src);
            assert_eq!(
                missing_in(&plan, images, Some(&root)).as_deref(),
                expected,
                "{src}"
            );
            assert_eq!(missing_in(&plan, ALL, Some(&root)), None, "{src}");
        }
        assert_eq!(missing_in(&plan_for("assets/icon.svg"), images, None), None);
        assert_eq!(
            missing_in(&plan_for("assets/icon.svg"), Uses::NONE, Some(&root)).as_deref(),
            Some("effects, svg, images")
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn c_header_abi_version_tracks_asset_root_admission() {
        let header = include_str!("../include/exact.h");
        let version: u32 = header
            .lines()
            .find_map(|line| line.trim().strip_prefix("#define EXACT_ABI_VERSION"))
            .expect("exact.h declares EXACT_ABI_VERSION")
            .trim()
            .parse()
            .expect("EXACT_ABI_VERSION is a u32");
        assert!(
            version >= 28,
            "EXACT_ABI_VERSION must be at least 28 for boot/prepare asset_root args, got {version}"
        );
    }
}
