//! A package's decoded file, charged to the raster cache, and read while the
//! file is the one the package wrote.
use super::{png_decode, workers::Backend, Bitmap};
use crate::picker::AppFileStamp;
use exact_raster::{
    Crop, DecodeCost, Demand, Metadata, Priority, RasterKey, RasterSession, ViewKey,
};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex, Weak};
use tiny_skia::Pixmap;

/// The decoded, premultiplied sRGB pixels of an encoded image file.
pub struct PublishedImage {
    pixels: Pixmap,
    metadata: Metadata,
}

impl PublishedImage {
    /// Pair pixels with the bytes the package wrote to its file. For a lossy
    /// file supply what decoding it gives.
    pub fn new(encoded: &[u8], pixels: Pixmap) -> Option<Self> {
        let metadata = png_decode::inspect(&mut Cursor::new(encoded), encoded.len() as u64)
            .ok()?
            .metadata;
        if (pixels.width(), pixels.height()) != (metadata.natural.width, metadata.natural.height) {
            return None;
        }
        Some(Self { pixels, metadata })
    }
}

#[derive(Clone)]
pub(super) struct Published {
    demand: Demand,
    stamp: AppFileStamp,
    pixels: Weak<Bitmap>,
}

pub(super) type Files = Mutex<BTreeMap<u64, BTreeMap<String, Published>>>;

/// Read without opening the file: an open of a file just written waits on a
/// virus scan on Windows (9 ms a capture's pair on the NucBox), and a link
/// put in its place has stamps of its own.
fn stamp(name: &str) -> Option<AppFileStamp> {
    crate::picker::stamp(name)
}

/// The cached pixels published for `name` in image `generation`, while its
/// file still has the stamp it had when the package published it: a file
/// replaced or deleted since is evicted immediately and read as it is.
pub(super) fn current(
    files: &Files,
    session: &RasterSession,
    generation: u64,
    name: &str,
) -> Option<Demand> {
    if !name.starts_with("app:/") {
        return None;
    }
    let published = (files.lock().unwrap().get(&generation))
        .and_then(|files| files.get(name))
        .cloned()?;
    if published.pixels.strong_count() > 0 && stamp(name) == Some(published.stamp) {
        return Some(published.demand);
    }
    let mut all = files.lock().unwrap();
    if let Some(entries) = all.get_mut(&generation) {
        if entries
            .get(name)
            .is_some_and(|p| p.demand.key == published.demand.key)
        {
            entries.remove(name);
            if entries.is_empty() {
                all.remove(&generation);
            }
        }
    }
    drop(all);
    let key = published.demand.key;
    session.forget_source(key.source, key.generation);
    None
}

/// Drop any published pixels for `(generation, name)` whose stamp no longer matches `current`.
pub(super) fn forget_if_stale(
    files: &Files,
    session: &RasterSession,
    generation: u64,
    name: &str,
    current: Option<AppFileStamp>,
) {
    let removed = {
        let mut all = files.lock().unwrap();
        let stale = all
            .get(&generation)
            .and_then(|entries| entries.get(name))
            .is_some_and(|p| p.pixels.strong_count() == 0 || Some(p.stamp) != current);
        let key = if stale {
            all.get_mut(&generation)
                .and_then(|entries| entries.remove(name))
                .map(|p| p.demand.key)
        } else {
            None
        };
        if all.get(&generation).is_some_and(BTreeMap::is_empty) {
            all.remove(&generation);
        }
        key
    };
    if let Some(key) = removed {
        session.forget_source(key.source, key.generation);
    }
}

/// Evict published pixels for `generation` whose files changed or vanished,
/// or every untaken publication when `drop_all` is set at a host rest.
pub(super) fn prune(files: &Files, session: &RasterSession, generation: u64, drop_all: bool) {
    if drop_all {
        let gone: Vec<_> = files
            .lock()
            .unwrap()
            .remove(&generation)
            .into_iter()
            .flat_map(|entries| entries.into_values().map(|p| p.demand.key))
            .collect();
        for key in gone {
            session.forget_source(key.source, key.generation);
        }
        return;
    }
    let snapshot: Vec<_> = {
        let mut all = files.lock().unwrap();
        let Some(entries) = all.get_mut(&generation) else {
            return;
        };
        entries.retain(|_, entry| entry.pixels.strong_count() > 0);
        entries
            .iter()
            .map(|(name, entry)| (name.clone(), entry.demand.key, entry.stamp))
            .collect()
    };
    let stale: Vec<_> = snapshot
        .into_iter()
        .filter(|(name, _, at)| stamp(name) != Some(*at))
        .collect();
    if stale.is_empty() {
        return;
    }
    let mut gone = Vec::with_capacity(stale.len());
    {
        let mut all = files.lock().unwrap();
        if let Some(entries) = all.get_mut(&generation) {
            for (name, key, _) in stale {
                if entries.get(&name).is_some_and(|p| p.demand.key == key) {
                    entries.remove(&name);
                }
                gone.push(key);
            }
            if entries.is_empty() {
                all.remove(&generation);
            }
        }
    }
    for key in gone {
        session.forget_source(key.source, key.generation);
    }
}

/// The receiver for one generation's file publications. Package workers hold it weakly.
pub(crate) struct Publisher {
    backend: Weak<Backend>,
    generation: u64,
    cache_generation: u64,
}

impl Publisher {
    pub(super) fn new(backend: &Arc<Backend>, generation: u64) -> Arc<Self> {
        Arc::new(Self {
            backend: Arc::downgrade(backend),
            generation,
            cache_generation: backend.generation(),
        })
    }

    pub(crate) fn offer(&self, name: &str, image: PublishedImage) {
        if !name.starts_with("app:/") || name.len() > super::source_limit(name) {
            return;
        }
        let Some(backend) = self.backend.upgrade() else {
            return;
        };
        let PublishedImage { pixels, metadata } = image;
        // Taken as the file is published, before any reader knows its path.
        let Some(stamp) = stamp(name) else {
            return;
        };
        let natural = metadata.natural;
        let Ok(cost) = DecodeCost::checked(u64::from(natural.width) * 4, natural.height, 0, 0)
        else {
            return;
        };
        let demand = Demand {
            view: ViewKey {
                view: 0,
                generation: self.cache_generation,
            },
            key: RasterKey {
                generation: self.cache_generation,
                source: backend.generation(),
                pixels: natural,
                crop: Crop::default(),
                variant: exact_raster::variant::SRGB8,
            },
            metadata,
            cost,
            priority: Priority::Visible,
            rank: 0,
        };
        let mut weak = Weak::new();
        let stored = backend.session.publish(demand, |charge| {
            let opaque = pixels.pixels().iter().all(|p| p.is_opaque());
            let mut bitmap = Bitmap::decoded(pixels, (natural.width, natural.height), charge);
            bitmap.opaque_for_canvas = opaque;
            let bitmap = Arc::new(bitmap);
            weak = Arc::downgrade(&bitmap);
            bitmap
        });
        // The path's previous pixels can serve no reader now, and neither
        // can pixels no reader took whose file has changed or gone since:
        // they leave the cache. (Taken ones left it when their last reader
        // let go, `RasterSession::publish`.) Their files are read outside
        // the lock a reader takes as it asks.
        let (mut gone, others) = {
            let mut all = backend.published.lock().unwrap();
            let files = all.entry(self.generation).or_default();
            let previous = files.remove(name).map(|p| p.demand.key);
            files.retain(|_, entry| entry.pixels.strong_count() > 0);
            if stored.is_ok() {
                files.insert(
                    name.to_owned(),
                    Published {
                        demand,
                        stamp,
                        pixels: weak,
                    },
                );
            }
            let others: Vec<_> = (files.iter())
                .filter(|(other, _)| *other != name)
                .map(|(other, entry)| (other.clone(), entry.demand.key, entry.stamp))
                .collect();
            (Vec::from_iter(previous), others)
        };
        let stale: Vec<_> = (others.into_iter())
            .filter(|(other, _, at)| self::stamp(other) != Some(*at))
            .collect();
        if !stale.is_empty() {
            let mut all = backend.published.lock().unwrap();
            if let Some(files) = all.get_mut(&self.generation) {
                for (other, key, _) in stale {
                    if files.get(&other).is_some_and(|p| p.demand.key == key) {
                        files.remove(&other);
                    }
                    gone.push(key);
                }
            }
        }
        for key in gone {
            backend.session.forget_source(key.source, key.generation);
        }
    }
}
impl Drop for Publisher {
    fn drop(&mut self) {
        if let Some(backend) = self.backend.upgrade() {
            backend.published.lock().unwrap().remove(&self.generation);
            backend.session.retire_generation(self.cache_generation);
        }
    }
}
