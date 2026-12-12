//! Bounded in-memory cache of parsed Contract ASTs, keyed by content digest,
//! source id, and view-range mode. Reuses unchanged files across repeated loads
//! in the same process (such as `exact-web-js compile-serve` and multi-entry
//! builds). Only clean parses are cached so error diagnostics stay fresh.

use contract_syntax::{File, Partial};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, SystemTime},
};

const MAX_ENTRIES: usize = 512;
const RACY_CLEAN_AGE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    mtime: SystemTime,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    ctime: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
}

impl FileStamp {
    fn of(meta: &std::fs::Metadata) -> Option<Self> {
        let mtime = meta.modified().ok()?;
        Some(Self {
            len: meta.len(),
            mtime,
            #[cfg(unix)]
            ino: std::os::unix::fs::MetadataExt::ino(meta),
            #[cfg(unix)]
            ctime: std::os::unix::fs::MetadataExt::ctime(meta),
            #[cfg(unix)]
            ctime_nsec: std::os::unix::fs::MetadataExt::ctime_nsec(meta),
        })
    }

    fn racy_clean(&self, now: SystemTime) -> bool {
        now.duration_since(self.mtime)
            .is_ok_and(|age| age >= RACY_CLEAN_AGE)
    }
}

#[derive(Default)]
struct TextCache {
    tick: u64,
    entries: HashMap<PathBuf, (u64, FileStamp, Arc<str>, String)>,
}

fn text_cache() -> &'static Mutex<TextCache> {
    static TEXT_CACHE: OnceLock<Mutex<TextCache>> = OnceLock::new();
    TEXT_CACHE.get_or_init(|| Mutex::new(TextCache::default()))
}

/// Read `path` and return `(text, sha256_hex)`, reusing a stat-validated cached
/// entry when `path` is older than the racy-clean window. Always records the
/// file observation and bypasses caching when `EXACT_NO_CACHE` is set.
pub(crate) fn read_with_digest(path: &Path) -> std::io::Result<(Arc<str>, String)> {
    crate::observe_file(path);
    if !disabled() {
        if let Ok(meta) = std::fs::metadata(path) {
            if let Some(stamp) = FileStamp::of(&meta) {
                if let Ok(mut guard) = text_cache().lock() {
                    let next_tick = guard.tick.wrapping_add(1);
                    if let Some((used, cached_stamp, text, digest)) = guard.entries.get_mut(path) {
                        if *cached_stamp == stamp {
                            *used = next_tick;
                            let out = (Arc::clone(text), digest.clone());
                            guard.tick = next_tick;
                            return Ok(out);
                        }
                    }
                }
            }
        }
    }
    let before = (!disabled())
        .then(|| std::fs::metadata(path).ok().and_then(|m| FileStamp::of(&m)))
        .flatten();
    let text = std::fs::read_to_string(path)?;
    let sha = super::load::digest(&text);
    let arc: Arc<str> = Arc::from(text);
    if let Some(stamp) = before {
        let now = SystemTime::now();
        let after = std::fs::metadata(path).ok().and_then(|m| FileStamp::of(&m));
        if after == Some(stamp) && stamp.racy_clean(now) {
            if let Ok(mut guard) = text_cache().lock() {
                guard.tick = guard.tick.wrapping_add(1);
                let tick = guard.tick;
                if guard.entries.len() >= MAX_ENTRIES && !guard.entries.contains_key(path) {
                    if let Some(oldest) = guard
                        .entries
                        .iter()
                        .min_by_key(|(_, (t, ..))| *t)
                        .map(|(k, _)| k.clone())
                    {
                        guard.entries.remove(&oldest);
                    }
                }
                guard.entries.insert(
                    path.to_path_buf(),
                    (tick, stamp, Arc::clone(&arc), sha.clone()),
                );
            }
        }
    }
    Ok((arc, sha))
}

#[derive(Hash, PartialEq, Eq)]
struct Key {
    digest: String,
    source_id: u32,
    view_ranges: bool,
}

#[derive(Default)]
struct Cache {
    tick: u64,
    entries: HashMap<Key, (u64, Arc<File>)>,
}

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Cache::default()))
}

/// Whether `EXACT_NO_CACHE` disables caching for this process.
pub(crate) fn disabled() -> bool {
    std::env::var_os("EXACT_NO_CACHE").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Parse `src` with `source_id`, reusing a cached AST when `digest` matches.
pub(crate) fn parse(
    src: &str,
    digest: &str,
    source_id: u32,
    view_ranges: bool,
) -> Result<File, Partial> {
    if !disabled() {
        let key = Key {
            digest: digest.to_owned(),
            source_id,
            view_ranges,
        };
        if let Ok(mut guard) = cache().lock() {
            let next_tick = guard.tick.wrapping_add(1);
            if let Some((used, file)) = guard.entries.get_mut(&key) {
                *used = next_tick;
                let cloned = (**file).clone();
                guard.tick = next_tick;
                return Ok(cloned);
            }
        }
    }

    let parsed = if view_ranges {
        contract_syntax::parse_source_with_view_ranges(src, source_id)
    } else {
        contract_syntax::parse_source_partial(src, source_id)
    };

    if let Ok(ref file) = parsed {
        if !disabled() {
            let key = Key {
                digest: digest.to_owned(),
                source_id,
                view_ranges,
            };
            if let Ok(mut guard) = cache().lock() {
                guard.tick = guard.tick.wrapping_add(1);
                let tick = guard.tick;
                if guard.entries.len() >= MAX_ENTRIES && !guard.entries.contains_key(&key) {
                    if let Some(oldest) =
                        guard
                            .entries
                            .iter()
                            .min_by_key(|(_, (t, _))| *t)
                            .map(|(k, _)| Key {
                                digest: k.digest.clone(),
                                source_id: k.source_id,
                                view_ranges: k.view_ranges,
                            })
                    {
                        guard.entries.remove(&oldest);
                    }
                }
                guard.entries.insert(key, (tick, Arc::new(file.clone())));
            }
        }
    }

    parsed
}

#[cfg(test)]
pub(crate) fn len() -> usize {
    cache().lock().map(|g| g.entries.len()).unwrap_or(0)
}

#[cfg(test)]
pub(crate) fn clear() {
    if let Ok(mut guard) = cache().lock() {
        guard.entries.clear();
        guard.tick = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_clean_ast_isolates_key_fields_and_skips_syntax_errors() {
        clear();
        let valid = "component App\n  view\n    text \"hello\"\n";
        let first = parse(valid, "digest-a", 1, false).expect("clean parse");
        let second = parse(valid, "digest-a", 1, false).expect("cached parse");
        assert_eq!(first, second);
        assert!(len() >= 1);

        // Distinct source_id and view_ranges must not collide on the same digest.
        let other_id = parse(valid, "digest-a", 2, false).expect("source 2 parse");
        assert_eq!(other_id.components[0].span.source_id, 2);
        assert_eq!(first.components[0].span.source_id, 1);

        let with_ranges = parse(valid, "digest-a", 1, true).expect("view ranges parse");
        assert!(!with_ranges.names.view_ranges.is_empty());
        assert!(first.names.view_ranges.is_empty());

        // Syntax errors are never cached so fresh diagnostics are always computed.
        let before = len();
        let bad = "component App\n  view\n    text (\n";
        assert!(parse(bad, "digest-bad", 1, false).is_err());
        assert_eq!(len(), before);
    }
}
