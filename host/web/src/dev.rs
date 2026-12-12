//! The resident dev driver: source change observed → plan ready, in one
//! long-lived process (LLP 1004 D5; LLP 1006 §8's owed piece).
//!
//! A [`Session`] watches one `.contract` file, every source it uses and
//! every place the build looks for one (LLP 1091 D10). When one changes, or
//! is written while a build runs, it compiles, bakes against the app's data
//! source, and writes the plan atomically where the page fetches it. A
//! reload is a restart: the page boots the new plan from initial state
//! (`exact_boot_plan`), with no state migration and no patch format — D5
//! taken literally. `host/web/dev.mjs` runs [`main`] for an app, pushes each
//! ready plan to the page, and prints the edit → present numbers against
//! `rules/RULES.md`'s row.
//!
//! A value-only design edit (LLP 1121 stage 4): when only `.forma` files
//! changed and the new plan's structure ([`exact_plan::Plan::structure`]) is
//! the published one's, no plan is published and nothing restarts. The
//! changed tokens go out as a batch instead ([`exact_runner::design`]), which
//! every running build applies in place. (The plan file is still written,
//! for a host that watches the file rather than the stream.) This is decided by content, so a hand
//! edit and the Forma server's write are one case, in any process.

use exact_runner::DataSource;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// One plan, built from one save.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    /// The baked plan's bytes.
    pub bytes: Vec<u8>,
    /// The source file's modification time, unix milliseconds — when the
    /// edit happened, as the filesystem saw it.
    pub saved_ms: f64,
    /// Compile time, milliseconds.
    pub compile_ms: f64,
    /// Bake time (one runner boot against the data source), milliseconds.
    pub bake_ms: f64,
    /// Unix milliseconds when the plan was on disk.
    pub ready_ms: f64,
    /// A value-only design edit: its plan is on disk for a host that watches
    /// the file, but the stream publishes no plan; the batch from the design
    /// the builds run, and a snapshot of the new one for a build that
    /// connects or missed a batch.
    pub live: Option<Live>,
}

/// A value-only design edit's batch and snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    /// From the design the builds run to the new one.
    pub batch: exact_runner::design::Edit,
    /// The new design, whole.
    pub snapshot: exact_runner::design::Edit,
}

/// A watch on one source file.
#[derive(Debug)]
pub struct Session {
    source: PathBuf,
    out: PathBuf,
    last: Option<String>,
    stamp: Option<(SystemTime, u64)>,
    /// The files the last build read, probed, or listed, the root included,
    /// sorted.
    uses: Vec<Watched>,
    failed: bool,
    source_map: bool,
    /// Polled until it stops; a static build is polled once.
    resident: bool,
    kept: Option<contract::Kept>,
    /// The published plan's structure digest and the design the builds run
    /// (the plan's, or the last batch's).
    design: Option<(String, Vec<exact_runner::design::Token>)>,
    /// The published plan's design shape, which a patched frame's batch is
    /// for.
    shape: String,
    /// The SHA-256 (hex) of the design file's bytes `design`'s committed
    /// tokens were compiled from: a scrub's frame folded over others is
    /// not patched on them. None when the file moved during the build.
    design_source: Option<String>,
    /// An open scrub's last preview (LLP 1121 stage 4, commit 6): its
    /// design shape and the design the builds run while it lasts.
    scrub: Option<(String, Vec<exact_runner::design::Token>)>,
    /// That scrub is being written: the next build batches from it and
    /// ends it.
    released: bool,
    /// The [`publication`] last written where the page fetches it.
    published: Option<[u8; 32]>,
}

/// How a build reads a path it watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Read {
    /// A file, by its bytes.
    Bytes,
    /// The tables directory, by the tables it lists
    /// ([`contract::SourceGraph::listed`]), never as a file.
    Listing,
}

/// A file a build read or looked for, as it was before the build read it.
#[derive(Debug)]
struct Watched {
    path: PathBuf,
    read: Read,
    seen: Stamp,
    /// Its write marks ([`written`]) before the build read it.
    written: Marks,
    /// What of it moved while that build ran, which may have read it midway
    /// (an in-place save empties the file first), or made and removed it
    /// then: a change on the next poll, whatever it holds by then.
    moved: Moved,
}

/// What of a watched path moved while a build ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moved {
    Nothing,
    /// Only a directory it is read through or looked for in: an entry made,
    /// removed or renamed there, which may not be it. The next poll builds
    /// again, and the path is not an edit.
    Directory,
    /// The path or a link resolving it: written.
    Itself,
}

impl Watched {
    /// `path` before a build, which reads it as `read`: marked, then
    /// stamped, so a write after the stamp moves the mark.
    fn before_build(path: PathBuf, read: Read, app: &Path) -> Watched {
        let written = written(&path, read, app);
        let seen = stamp_of(&path, read);
        Watched {
            path,
            read,
            seen,
            written,
            moved: Moved::Nothing,
        }
    }

    /// Once the build has read everything and before the session writes
    /// anything: what of it was written while the build ran.
    fn after_build(mut self, app: &Path) -> Watched {
        let now = written(&self.path, self.read, app);
        self.moved = if now.itself != self.written.itself {
            Moved::Itself
        } else if now.directories != self.written.directories {
            Moved::Directory
        } else {
            Moved::Nothing
        };
        self
    }

    /// Whether the next poll builds again: it changed, or moved while the
    /// last build ran.
    fn changed(&self, now: &Stamp) -> bool {
        self.moved != Moved::Nothing || now.print != self.seen.print
    }

    /// Whether it was edited since the last build read it: changed, or
    /// written while that build ran. A directory that moved is no edit of
    /// it, so it leaves a value-only design edit one.
    fn edited(&self, now: &Stamp) -> bool {
        self.moved == Moved::Itself || now.print != self.seen.print
    }
}

/// A used file as [`stamp_of`] reads it.
#[derive(Debug, Clone, Copy)]
struct Stamp {
    /// When it was last modified, which is when an edit to it was saved;
    /// `None` when it cannot be read.
    modified: Option<SystemTime>,
    /// Its bytes and which file it is, or why it cannot be read: what a
    /// change is.
    print: u64,
}

/// A used file as it reads: a fingerprint of its bytes, so a link
/// retargeted at a twin, a copy that kept its times, or a junction moved on
/// any platform is a change. Used files are small Contract sources and
/// manifests; the tables directory is fingerprinted by the tables it lists
/// and the file each is, whatever is there. Only a regular file's bytes are
/// read: opening a FIFO waits for a writer. A path that cannot be read is
/// fingerprinted by why, so nothing there and a link that loops are two
/// states.
fn stamp_of(path: &Path, read: Read) -> Stamp {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    if read == Read::Listing {
        // Each table by its name and the file it is: a linked table
        // retargeted keeps its name.
        contract::SourceGraph::tables_in(path)
            .map(|tables| {
                let real = |table: PathBuf| (std::fs::canonicalize(&table).ok(), table);
                tables.into_iter().map(real).collect::<Vec<_>>()
            })
            .map_err(|e| e.kind())
            .hash(&mut hasher);
    }
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) => {
            e.kind().hash(&mut hasher);
            return Stamp {
                modified: None,
                print: hasher.finish(),
            };
        }
    };
    (meta.is_dir(), meta.is_file()).hash(&mut hasher);
    if read == Read::Bytes && meta.is_file() {
        std::fs::read(path).map_err(|e| e.kind()).hash(&mut hasher);
    }
    // Which file it really is, on every platform: a link or junction
    // retargeted at a byte-identical twin leads to another path.
    std::fs::canonicalize(path).ok().hash(&mut hasher);
    // And, where the platform has one, which file it is: a link retargeted
    // at a byte-identical twin whose relative uses differ.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino()).hash(&mut hasher);
    }
    Stamp {
        modified: meta.modified().ok(),
        print: hasher.finish(),
    }
}

/// `path`'s last write as the filesystem marks it ([`mark`]), which every
/// write moves, even one that leaves the bytes as they were, and the marks
/// of what resolving it meets ([`resolution`]); for the tables directory,
/// those each table's resolution meets too. Writes within one tick of the
/// filesystem's timestamps mark it the same. A directory's mark moves when
/// an entry in it is made, removed or renamed. So a path with nothing there
/// is marked by the directories above it, and one read through a directory
/// that was swapped for another and set back, by that directory's parent.
/// Any other entry made or removed in those directories moves them too: one
/// more build, which publishes nothing new, never a lost save.
fn written(path: &Path, read: Read, app: &Path) -> Marks {
    use std::hash::Hasher;
    let mut itself = std::collections::hash_map::DefaultHasher::new();
    let mut directories = std::collections::hash_map::DefaultHasher::new();
    if let Ok(meta) = std::fs::metadata(path) {
        mark(&meta, &mut itself);
    }
    resolution(path, app, (&mut itself, &mut directories));
    if read == Read::Listing {
        for table in contract::SourceGraph::tables_in(path).into_iter().flatten() {
            resolution(&table, app, (&mut itself, &mut directories));
        }
    }
    Marks {
        itself: itself.finish(),
        directories: directories.finish(),
    }
}

/// A path's [`written`] marks.
#[derive(Debug, Clone, Copy)]
struct Marks {
    /// Its own and those of the links resolving it.
    itself: u64,
    /// Those of the directories within the app resolving it meets.
    directories: u64,
}

/// A file's or link's last write (`meta`, its metadata): its modification
/// time and length and, on Unix, its status change time, which no call can
/// set back (POSIX `st_ctime`), and which file it is.
fn mark(meta: &std::fs::Metadata, hasher: &mut impl std::hash::Hasher) {
    use std::hash::Hash;
    (meta.modified().ok(), meta.len()).hash(hasher);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let changed = (meta.ctime(), meta.ctime_nsec());
        (changed, meta.dev(), meta.ino()).hash(hasher);
    }
}

/// The [`mark`] of each symbolic link resolving `path` meets, into
/// `links`, and of each directory it meets within the app's directory
/// `app`, into `directories`, until it meets a part that is not there. A
/// link replaced and set back is a link made anew, though the file it leads
/// to is the same one. Outside the app no directory is marked: the build
/// looks for packages up to the filesystem's root, through directories (a
/// temporary directory, a home) whose entries come and go all the time. At
/// most [`MAX_LINKS`] are followed.
fn resolution<H: std::hash::Hasher>(
    path: &Path,
    app: &Path,
    (links, directories): (&mut H, &mut H),
) {
    use std::path::Component;
    let Ok(start) = std::path::absolute(path) else {
        return;
    };
    let one = |c: Component<'_>| PathBuf::from(c.as_os_str());
    // What is left to resolve, the next component last.
    let mut rest: Vec<PathBuf> = start.components().rev().map(one).collect();
    let mut at = PathBuf::new();
    let mut met = 0;
    while let Some(next) = rest.pop() {
        match next.components().next() {
            Some(Component::Normal(_)) => {
                at.push(&next);
                let Ok(meta) = std::fs::symlink_metadata(&at) else {
                    return;
                };
                if meta.is_dir() && at.starts_with(app) {
                    mark(&meta, directories);
                }
                if !meta.file_type().is_symlink() {
                    continue;
                }
                let Ok(target) = std::fs::read_link(&at) else {
                    return;
                };
                met += 1;
                if met > MAX_LINKS {
                    return;
                }
                mark(&meta, links);
                at.pop();
                rest.extend(target.components().rev().map(one));
            }
            Some(Component::ParentDir) => {
                at.pop();
            }
            Some(Component::RootDir | Component::Prefix(_)) => at.push(&next),
            Some(Component::CurDir) | None => {}
        }
    }
}

/// The links [`resolution`] follows resolving one path, as Linux's own
/// path resolution does (`MAXSYMLINKS`).
const MAX_LINKS: usize = 40;

/// What compiling `root` reads, each path paired with how the build reads it.
type Watches = HashMap<(PathBuf, Read), Watched>;

/// The compiler's pre-read observation state for one resident build.
struct Observed {
    stamped: Watches,
    seen: HashSet<(PathBuf, Read)>,
    order: Vec<(PathBuf, Read)>,
}

impl Observed {
    fn new(root: PathBuf, stamped: Watches) -> Self {
        let key = (root, Read::Bytes);
        let mut seen = HashSet::with_capacity(stamped.len().max(8));
        seen.insert(key.clone());
        Self {
            stamped,
            seen,
            order: vec![key],
        }
    }

    fn record(&mut self, path: &Path, read: Read, app: &Path) {
        let key = (path.to_path_buf(), read);
        if !self.seen.insert(key.clone()) {
            return;
        }
        self.stamped
            .entry(key.clone())
            .or_insert_with(|| Watched::before_build(path.to_path_buf(), read, app));
        self.order.push(key);
    }

    fn finish(mut self, app: &Path) -> Vec<Watched> {
        self.order.sort();
        self.order.dedup();
        self.order
            .into_iter()
            .map(|key| {
                self.stamped
                    .remove(&key)
                    .expect("every observed path is stamped before read")
                    .after_build(app)
            })
            .collect()
    }
}

/// The SHA-256 of a plan's `bytes` and its `map`, as published.
fn publication(bytes: &[u8], map: Option<&str>) -> [u8; 32] {
    use sha2::Digest;
    let mut digest = sha2::Sha256::new();
    digest.update((bytes.len() as u64).to_le_bytes());
    digest.update(bytes);
    digest.update(map.unwrap_or_default());
    digest.finalize().into()
}

/// The directory `root` is in, resolved, as the compile names the app's.
fn app_dir(root: &Path) -> PathBuf {
    let dir = (root.parent())
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
}

fn unix_ms(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

impl Session {
    /// Watch `source`; write each plan to `out`.
    pub fn new(source: impl Into<PathBuf>, out: impl Into<PathBuf>) -> Session {
        Session {
            source: source.into(),
            out: out.into(),
            last: None,
            stamp: None,
            uses: Vec::new(),
            failed: false,
            source_map: true,
            resident: true,
            kept: None,
            design: None,
            shape: String::new(),
            design_source: None,
            scrub: None,
            released: false,
            published: None,
        }
    }

    /// Build a static plan without development-only source information.
    pub fn static_build(source: impl Into<PathBuf>, out: impl Into<PathBuf>) -> Session {
        let mut session = Self::new(source, out);
        session.source_map = false;
        session.resident = false;
        session
    }

    /// The source path.
    pub fn source(&self) -> &Path {
        &self.source
    }

    /// The root Contract bytes passed to the last compile, independent of later saves.
    pub fn source_digest(&self) -> Option<String> {
        use sha2::Digest;
        self.last
            .as_ref()
            .map(|source| format!("{:x}", sha2::Sha256::digest(source.as_bytes())))
    }

    /// The SHA-256 (hex) of the design file's bytes the committed design
    /// was compiled from, as the design server's `files` digests name it.
    pub fn design_source(&self) -> Option<&str> {
        self.design_source.as_deref()
    }

    /// Look once. `None` when the source has not changed since the last
    /// build (a save with identical bytes is not a change, unless it was
    /// written while that build ran), or when its build makes the plan and
    /// map already published; otherwise the build or why it failed — a
    /// compile error names its line and column.
    pub fn poll<D: DataSource + Default>(&mut self) -> Option<Result<Built, String>> {
        let meta = std::fs::metadata(&self.source).ok()?;
        let stamp = (meta.modified().ok()?, meta.len());
        // By fingerprint (bytes and which file it is), not time: a used file
        // re-saved with identical bytes is no change, as the root is not,
        // unless it was written while the last build ran.
        let now: Vec<Stamp> = (self.uses.iter())
            .map(|w| stamp_of(&w.path, w.read))
            .collect();
        let changed: Vec<(&Watched, &Stamp)> = (self.uses.iter().zip(&now))
            .filter(|(w, now)| w.changed(now))
            .collect();
        // When the edit was saved: its newest file, a used one (a design)
        // included, not only the root's.
        let edited = changed.iter().filter_map(|(_, now)| now.modified).max();
        let uses_changed = !changed.is_empty();
        // Only design files edited: a value-only edit, if the structure
        // agrees.
        let mut edits = changed.iter().filter(|(w, now)| w.edited(now)).peekable();
        let design_only = edits.peek().is_some()
            && edits.all(|(w, _)| w.path.extension().is_some_and(|e| e == "forma"));
        // A failed compile may have observed a file while an editor was
        // replacing its bytes. Until a good plan lands, re-read even when
        // the coarse metadata stamp is unchanged; identical bad bytes are
        // still suppressed below.
        if !self.failed && self.stamp == Some(stamp) && !uses_changed {
            return None;
        }
        // Each file is marked and stamped before the build reads it, the
        // root before it is read here: a save from then on is a change on
        // the next poll. A static build is polled once, so it watches
        // nothing.
        let app = app_dir(&self.source);
        let root =
            (self.resident).then(|| Watched::before_build(self.source.clone(), Read::Bytes, &app));
        let src = match std::fs::read_to_string(&self.source) {
            Ok(s) => s,
            Err(e) => {
                // Publish again when the root is readable, even if the
                // editor restored the last compiled bytes.
                self.stamp = None;
                self.failed = true;
                return Some(Err(format!("{}: {e}", self.source.display())));
            }
        };
        let same_source =
            self.stamp.replace(stamp).is_some() && self.last.as_deref() == Some(src.as_str());
        if same_source && !uses_changed {
            return None;
        }
        let design_only = design_only && same_source;
        self.last = Some(src.clone());
        let saved = edited.map_or(stamp.0, |edited| edited.max(stamp.0));
        let pre_stamped = root.map(|root| {
            let mut stamped: Watches = (self.uses.iter())
                .filter(|w| w.path != self.source || w.read != Read::Bytes)
                .map(|w| {
                    let watched = Watched::before_build(w.path.clone(), w.read, &app);
                    ((w.path.clone(), w.read), watched)
                })
                .collect();
            stamped.insert((self.source.clone(), Read::Bytes), root);
            stamped
        });
        let built = self.build::<D>(&src, unix_ms(saved), design_only, (pre_stamped, &app));
        self.failed = built.is_err();
        built.transpose()
    }

    fn build<D: DataSource + Default>(
        &mut self,
        src: &str,
        saved_ms: f64,
        design_only: bool,
        (pre_stamped, app): (Option<Watches>, &Path),
    ) -> Result<Option<Built>, String> {
        // The design file's bytes, before the compile reads them and after:
        // the same, they are the ones it read.
        let design_bytes = |source: &Path| {
            use sha2::Digest;
            let bytes = std::fs::read(contract::design_path(source)?).ok()?;
            Some(format!("{:x}", sha2::Sha256::digest(bytes)))
        };
        let design_before = design_bytes(&self.source);
        let (made, watched) = match pre_stamped {
            Some(stamped) => {
                let state = Rc::new(RefCell::new(Observed::new(self.source.clone(), stamped)));
                let shared = Rc::clone(&state);
                let app_owned = app.to_path_buf();
                let made = contract::with_input_observer(
                    move |path, read| {
                        let read = match read {
                            contract::InputRead::Bytes => Read::Bytes,
                            contract::InputRead::Listing => Read::Listing,
                        };
                        shared.borrow_mut().record(path, read, &app_owned);
                    },
                    || {
                        // Prime the first design and keep it through design edits.
                        // Don't copy or pin the program while editing Contract.
                        let keep =
                            design_before.is_some() && (self.published.is_none() || design_only);
                        self.compile_and_bake::<D>(src, keep)
                    },
                );
                // Checked before the session writes anything: a plan written beside
                // an input moves the directory that input is looked for in.
                let watched = Rc::into_inner(state)
                    .expect("observer dropped before finishing")
                    .into_inner()
                    .finish(app);
                (made, watched)
            }
            None => (self.compile_and_bake::<D>(src, false), Vec::new()),
        };
        self.uses = watched;
        let (baked, map, compile_ms, bake_ms) = made?;
        let structure = exact_runner::design::structure(&baked);
        let shape = exact_runner::design::shape(&baked);
        let tokens = exact_runner::design::tokens(&baked);
        // While a scrub previews, the builds stay on it: a value-only build
        // changes only what its end restores (an empty batch, which the loop
        // does not send); a new plan ends it. A released one's build (what
        // it wrote) goes from it, and ends it. Commit scrub and design state
        // only after validation and publication succeed.
        let live = design_only
            .then(|| {
                let (published, committed) = self.design.as_ref()?;
                let (from, to) = match (self.released, &self.scrub) {
                    (true, Some((_, shown))) => (shown, &tokens),
                    (false, Some((_, shown))) => (shown, shown),
                    (_, None) => (committed, &tokens),
                };
                let batch = (*published == structure)
                    .then(|| exact_runner::design::batch(&shape, from, to))??;
                let snapshot = exact_runner::design::snapshot(&shape, to);
                Some(Live { batch, snapshot })
            })
            .flatten();
        let bytes = baked.encode();
        let map = map.map(|map| map.json(&bytes));
        // A build that makes the plan and map already published publishes
        // nothing: the page keeps running and a scrub keeps previewing.
        // After a failure they are published again, which clears the
        // error, and after a released scrub, which is batched from.
        let made = publication(&bytes, map.as_deref());
        if !self.failed && !self.released && self.published == Some(made) {
            return Ok(None);
        }
        exact_bake::write_development_artifacts(&baked)?;
        // Publish the map first, then its plan. Readers must check the digest
        // because the two complete files cannot be renamed as one operation.
        if let Some(map) = map {
            let mut path = self.out.as_os_str().to_os_string();
            path.push(".map.json");
            write_atomic(&PathBuf::from(path), map.as_bytes())?;
        }
        // Atomic, and per process: the page never fetches a half-written
        // plan, and two drivers on one file cannot trip over one tmp.
        // A value-only edit's plan is written too, for a host that watches
        // the file (`EXACT_DEV_PLAN=<path>`, which restarts from it); the
        // stream publishes only its batch.
        write_atomic(&self.out, &bytes)?;
        self.published = Some(made);
        if self.released || live.is_none() {
            self.released = false;
            self.scrub = None;
        }
        self.design = Some((structure, tokens));
        self.design_source =
            design_before.filter(|b| design_bytes(&self.source).as_ref() == Some(b));
        self.shape = shape;
        Ok(Some(Built {
            bytes,
            saved_ms,
            compile_ms,
            bake_ms,
            ready_ms: unix_ms(SystemTime::now()),
            live,
        }))
    }

    /// The plan compiled from `src`, the root's bytes, and baked; its map;
    /// and the milliseconds each step took.
    fn compile_and_bake<D: DataSource + Default>(
        &mut self,
        src: &str,
        keep: bool,
    ) -> Result<(exact_plan::Plan, Option<contract::SourceMap>, f64, f64), String> {
        let t = Instant::now();
        // Compile exactly the snapshot `poll` compared with `last`. Reading
        // the path again here can observe the middle of the next save and
        // then suppress its final bytes as already seen.
        // Every independent refusal, one after another as `contract build`
        // prints them: the page's overlay shows them all.
        let (plan, map) = if keep {
            contract::Kept::compile(&mut self.kept, &self.source, src, self.source_map)
        } else {
            self.kept = None;
            contract::compile_path_source_all(&self.source, src, self.source_map)
        }
        .map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        let compile_ms = t.elapsed().as_secs_f64() * 1000.0;
        let t = Instant::now();
        let baked = contract::bake(plan, D::default()).map_err(|e| {
            map.as_ref().map_or_else(
                || format!("bake: {e:?}"),
                |map| map.bake_error(&e).to_string(),
            )
        })?;
        Ok((baked, map, compile_ms, t.elapsed().as_secs_f64() * 1000.0))
    }
}

impl Session {
    /// A scrub's preview (LLP 1121 stage 4, commit 6): the design `text`
    /// compiled in place of the file's and baked, written nowhere; the batch
    /// from the design the builds run to it (`None` when it changes nothing
    /// they read) and its snapshot. A structure change is refused: a
    /// rebuild has no scrub.
    pub fn scrub<D: DataSource + Default>(&mut self, text: String) -> Result<Scrubbed, String> {
        let (shape, tokens) = self.compile_design::<D>(text)?;
        Ok(self.show(shape, tokens))
    }

    /// A scrub's frame patched (LLP 1121 D13): each folded row
    /// (`scrub-fold`'s `values`, a name and its CSS text per full app
    /// tuple) set on the committed design, compiling nothing; the batch from
    /// the design the builds run and the snapshot, as [`Session::scrub`]
    /// answers. `Ok(None)` when it cannot patch the frame (a row would gain
    /// or lose its slices, which is a structure change): the caller compiles
    /// it instead; so too when it was folded over design file bytes
    /// (`source`, their SHA-256) the committed design was not compiled from
    /// (a write or hand edit whose build has, or has not yet, landed). A
    /// name the plan keeps no row for changes nothing the builds read.
    pub fn patch(
        &mut self,
        source: Option<&str>,
        values: &[(String, Vec<String>)],
    ) -> Result<Option<Scrubbed>, String> {
        let (_, committed) = self.design.as_ref().ok_or("no plan is built yet")?;
        if source.is_none() || source != self.design_source.as_deref() {
            return Ok(None);
        }
        let mut tokens = committed.clone();
        for (name, css) in values {
            let Some(t) = tokens.iter_mut().find(|t| t.name == *name) else {
                continue;
            };
            let Some(first) = css.first() else {
                return Ok(None);
            };
            let varies = css.iter().any(|c| c != first);
            if varies != !t.slices.is_empty() || varies && css.len() != t.slices.len() {
                return Ok(None);
            }
            t.value.clone_from(first);
            if varies {
                t.slices.clone_from(css);
            }
        }
        Ok(Some(self.show(self.shape.clone(), tokens)))
    }

    /// A check of the scrub's frame shown, to run off this thread: the
    /// design `text` compiled in full (unbaked: baking leaves the theme as it
    /// is), its shape and tokens, for [`Session::verified`].
    pub fn verify_job(
        &self,
        text: String,
    ) -> impl FnOnce() -> Result<(String, Vec<exact_runner::design::Token>), String> + Send + 'static
    {
        let (source, src) = (self.source.clone(), self.last.clone());
        move || {
            let path = contract::design_path(&source).ok_or("the app has no design")?;
            let src = src.ok_or("no plan is built yet")?;
            let (plan, _) = contract::with_design_text(&path, text, || {
                contract::compile_path_source_all(&source, &src, false)
            })
            .map_err(|errors| {
                errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n")
            })?;
            Ok((
                exact_runner::design::shape(&plan),
                exact_runner::design::tokens(&plan),
            ))
        }
    }

    /// The scrub's frame shown, against `compiled` ([`Session::verify_job`]'s):
    /// `Some` naming what differs. None with no frame shown.
    pub fn verified(
        &self,
        compiled: &(String, Vec<exact_runner::design::Token>),
    ) -> Option<String> {
        let (shape, shown) = self.scrub.as_ref()?;
        let (compiled_shape, compiled) = compiled;
        if compiled_shape != shape || compiled.len() != shown.len() {
            return Some("its compile changes the design's shape".into());
        }
        compiled
            .iter()
            .zip(shown)
            .find(|(a, b)| a != b)
            .map(|(a, b)| {
                format!(
                    "`{}`: compiled {:?} {:?}, patched {:?} {:?}",
                    a.name, a.value, a.slices, b.value, b.slices
                )
            })
    }

    /// The design `text` compiled in place of the file's and baked, written
    /// nowhere: its shape and tokens. A structure change is refused.
    fn compile_design<D: DataSource + Default>(
        &self,
        text: String,
    ) -> Result<(String, Vec<exact_runner::design::Token>), String> {
        let (published, _) = self.design.as_ref().ok_or("no plan is built yet")?;
        let path = contract::design_path(&self.source).ok_or("the app has no design")?;
        let src = self.last.clone().ok_or("no plan is built yet")?;
        let (plan, _) = contract::with_design_text(&path, text, || {
            contract::compile_path_source_all(&self.source, &src, false)
        })
        .map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        let baked = contract::bake(plan, D::default()).map_err(|e| format!("bake: {e:?}"))?;
        if exact_runner::design::structure(&baked) != *published {
            return Err(
                "the scrub changes the plan's structure: a rebuild applies on release".into(),
            );
        }
        Ok((
            exact_runner::design::shape(&baked),
            exact_runner::design::tokens(&baked),
        ))
    }

    /// Show the design `tokens` while a scrub lasts: the batch from the one
    /// the builds run (none when nothing they read moved) and its snapshot.
    fn show(&mut self, shape: String, tokens: Vec<exact_runner::design::Token>) -> Scrubbed {
        let committed = self.design.as_ref().map(|(_, t)| t);
        let from = self.scrub.as_ref().map(|(_, t)| t).or(committed);
        let batch = from
            .and_then(|from| exact_runner::design::batch(&shape, from, &tokens))
            .filter(|b| !b.tokens.is_empty());
        let snapshot = exact_runner::design::snapshot(&shape, &tokens);
        // A new preview is no released scrub's.
        self.scrub = Some((shape, tokens));
        self.released = false;
        (batch, snapshot)
    }

    /// A scrub being written: the build of what it writes goes from it.
    pub fn release(&mut self) {
        self.released = self.scrub.is_some();
    }

    /// A scrub ended without its write: the batch back to the committed
    /// design and its snapshot, if one previewed.
    pub fn restore(&mut self) -> Option<Scrubbed> {
        self.released = false;
        let (shape, scrubbed) = self.scrub.take()?;
        let (_, committed) = self.design.as_ref()?;
        let batch = exact_runner::design::batch(&shape, &scrubbed, committed)
            .filter(|b| !b.tokens.is_empty());
        Some((batch, exact_runner::design::snapshot(&shape, committed)))
    }
}

/// A scrub's batch (none when nothing the builds read moved) and the
/// snapshot of the design it leaves them on.
pub type Scrubbed = (
    Option<exact_runner::design::Edit>,
    exact_runner::design::Edit,
);

/// `text` as a JSON string: one stdout line however many lines it holds.
fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_atomic(out: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut tmp = out.as_os_str().to_os_string();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("{}: {e}", out.display()))?;
    let result = file.write_all(bytes).and_then(|_| {
        drop(file);
        std::fs::rename(&tmp, out)
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("{}: {e}", out.display()))
}

/// `dev <source.contract> <out.plan>`: watch forever, one line per event on
/// stdout — `plan <bytes> <saved_ms> <compile_ms> <bake_ms> <ready_ms>`,
/// `design <saved_ms> <compile_ms> <bake_ms> <ready_ms> {"batch":…,"snapshot":…}`
/// for a value-only design edit (no plan written), or `error <message as a
/// JSON string>`, its lines kept — for `dev.mjs` to relay. On stdin, a scrub
/// (LLP 1121 stage 4, commit 6): `scrub <id> <design text as a JSON string>`,
/// `restore <id>` and `release <id>` (the scrub is being written: the build
/// of what it writes goes from it), each answered `scrubbed <id>
/// {"batch":…,"snapshot":…}` (each null when there is none) or `scrubbed
/// <id> {"error":…}`, no file written. Polls every 10 ms; a stat is
/// microseconds. `--once` builds the plan a single time and exits —
/// `build.mjs` uses it so `dist/` carries `app.plan` for a static host
/// (LLP 1023 D2: the envelope points at a file that must exist).
pub fn main<D: DataSource + Default>() -> std::process::ExitCode {
    contract::output::blocking_output();
    use std::io::Write as _;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(source), Some(out)) = (args.first(), args.get(1)) else {
        eprintln!("usage: dev <source.contract> <out.plan> [--once]");
        return std::process::ExitCode::from(2);
    };
    if args.iter().any(|a| a == "--once") {
        let mut session = Session::static_build(source, out);
        return match session.poll::<D>() {
            Some(Ok(b)) => {
                println!("plan {} bytes", b.bytes.len());
                std::process::ExitCode::SUCCESS
            }
            Some(Err(e)) => {
                eprintln!("error {e}");
                std::process::ExitCode::FAILURE
            }
            None => {
                eprintln!("error {source}: nothing to build");
                std::process::ExitCode::FAILURE
            }
        };
    }
    let mut session = Session::new(source, out);
    let mut stdout = std::io::stdout();
    let (tx, commands) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    // A command that woke the wait, answered before the next poll.
    let mut pending: Option<String> = None;
    // Verifications compiled off this thread, answered as they finish.
    let verified = std::sync::mpsc::channel::<(String, Result<_, String>)>();
    loop {
        while let Ok((id, compiled)) = verified.1.try_recv() {
            let reply = match compiled.map(|c| session.verified(&c)) {
                Ok(Some(m)) => format!("{{\"mismatch\":{}}}", json_string(&m)),
                Ok(None) => "{}".into(),
                Err(e) => format!("{{\"error\":{}}}", json_string(&e)),
            };
            let _ = writeln!(stdout, "scrubbed {id} {reply}");
        }
        while let Some(line) = pending.take().or_else(|| commands.try_recv().ok()) {
            let mut parts = line.splitn(3, ' ');
            let (verb, id, rest) = (parts.next(), parts.next().unwrap_or(""), parts.next());
            let answer = match (verb, rest) {
                (Some("scrub"), Some(text)) => serde_json::from_str::<String>(text)
                    .map_err(|e| format!("scrub: {e}"))
                    .and_then(|text| session.scrub::<D>(text))
                    .map(|(b, s)| (b, Some(s))),
                (Some("patch"), Some(frame)) => {
                    // `{source, values}`: the design file's digest it was
                    // folded over, and its rows.
                    match serde_json::from_str::<serde_json::Value>(frame)
                        .and_then(|mut f| {
                            let values = serde_json::from_value::<Vec<(String, Vec<String>)>>(
                                f["values"].take(),
                            )?;
                            Ok((f["source"].as_str().map(str::to_string), values))
                        })
                        .map_err(|e| format!("patch: {e}"))
                        .and_then(|(source, values)| session.patch(source.as_deref(), &values))
                    {
                        Ok(Some((b, s))) => Ok((b, Some(s))),
                        Ok(None) => {
                            let _ = writeln!(stdout, "scrubbed {id} {{\"fallback\":true}}");
                            continue;
                        }
                        Err(e) => Err(e),
                    }
                }
                (Some("verify"), Some(text)) => {
                    // Compiled off this thread: frames keep coming meanwhile.
                    match serde_json::from_str::<String>(text) {
                        Ok(text) => {
                            let (job, tx, id) =
                                (session.verify_job(text), verified.0.clone(), id.to_string());
                            std::thread::spawn(move || {
                                let _ = tx.send((id, job()));
                            });
                        }
                        Err(e) => {
                            let _ = writeln!(
                                stdout,
                                "scrubbed {id} {{\"error\":{}}}",
                                json_string(&format!("verify: {e}"))
                            );
                        }
                    }
                    continue;
                }
                (Some("restore"), _) => Ok(session
                    .restore()
                    .map_or((None, None), |(b, s)| (b, Some(s)))),
                (Some("release"), _) => {
                    session.release();
                    Ok((None, None))
                }
                _ => Err(format!("unknown command {}", json_string(&line))),
            };
            let json =
                |e: Option<exact_runner::design::Edit>| e.map_or("null".into(), |e| e.json());
            let reply = match answer {
                Ok((batch, snapshot)) => format!(
                    "{{\"batch\":{},\"snapshot\":{}}}",
                    json(batch),
                    json(snapshot)
                ),
                Err(e) => format!("{{\"error\":{}}}", json_string(&e)),
            };
            let _ = writeln!(stdout, "scrubbed {id} {reply}");
        }
        let built = session.poll::<D>();
        // Each build's design file bytes, before what it says (an empty
        // batch says nothing else): the served design's (LLP 1122 D5).
        if let Some(Ok(_)) = &built {
            let _ = writeln!(
                stdout,
                "source {} {}",
                session.design_source().unwrap_or("-"),
                session.source_digest().as_deref().unwrap_or("-")
            );
        }
        match built {
            // Nothing the builds read changed.
            Some(Ok(Built {
                live: Some(live), ..
            })) if live.batch.tokens.is_empty() => {}
            Some(Ok(Built {
                live: Some(live),
                saved_ms,
                compile_ms,
                bake_ms,
                ready_ms,
                ..
            })) => {
                let _ = writeln!(
                    stdout,
                    "design {saved_ms:.0} {compile_ms:.3} {bake_ms:.3} {ready_ms:.0} {{\"batch\":{},\"snapshot\":{}}}",
                    live.batch.json(),
                    live.snapshot.json()
                );
            }
            Some(Ok(b)) => {
                let _ = writeln!(
                    stdout,
                    "plan {} {:.0} {:.3} {:.3} {:.0}",
                    b.bytes.len(),
                    b.saved_ms,
                    b.compile_ms,
                    b.bake_ms,
                    b.ready_ms
                );
            }
            Some(Err(e)) => {
                let _ = writeln!(stdout, "error {}", json_string(&e));
            }
            None => {}
        }
        let _ = stdout.flush();
        // The next poll in 10 ms; a command wakes it at once.
        let tick = std::time::Duration::from_millis(10);
        match commands.recv_timeout(tick) {
            Ok(line) => pending = Some(line),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(tick),
        }
    }
}
