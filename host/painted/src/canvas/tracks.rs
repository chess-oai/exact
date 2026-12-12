//! What the reader was sent of its layers' keyframes (`TRACKS`) and of the
//! clock they run on (`CLOCK`), so each goes once and again only when it
//! changes (`crate::host::lower`).
use super::layer;
use crate::presenter::Presenter;
use exact_kernel::ViewId;
use exact_runner::DataSource;
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct Tracks {
    clock_sent: bool,
    /// Each live layer's keyframes as last sent, and the scroller they
    /// follow (mode 2).
    sent: HashMap<u32, (layer::Basis, Vec<u32>, Option<ViewId>)>,
    /// [`crate::host::Host::lowered_epoch`] at the last send.
    pub(super) epoch: u64,
}

impl Tracks {
    /// With a stream: each live layer's keyframes, where they changed, and
    /// the clock they run on (`origin_ns`), once. `groups`: the scrollers
    /// whose rows the stream places, where it has them. A layer follows its
    /// scroller only in a stream that places the scroller; in any other its
    /// tracks hold the engine's time, and go again as that time moves.
    pub(crate) fn send<D: DataSource>(
        &mut self,
        p: &Presenter<D>,
        origin_ns: i64,
        groups: &[(ViewId, (f32, f32))],
        ops: &mut Vec<u32>,
    ) {
        let epoch = p.host().lowered_epoch();
        let since = std::mem::replace(&mut self.epoch, epoch);
        let alive = layer::ALIVE.with(|a| a.borrow().clone());
        if alive.is_empty() && self.sent.is_empty() {
            return;
        }
        if !self.clock_sent {
            self.clock_sent = true;
            ops.extend([layer::CLOCK, origin_ns as u32, (origin_ns >> 32) as u32]);
        }
        let ids: std::collections::HashSet<u32> = alive.iter().map(|a| a.0).collect();
        self.sent.retain(|id, _| ids.contains(id));
        // Plays change only in a sync: until one, only new layers' tracks;
        // after one, the layers of the nodes it changed.
        for (id, key, basis) in alive {
            let (words, follows) = if let Some(words) = p.own_tracks(key) {
                (words, None)
            } else {
                let scroller = p.host().timeline_scroller(key);
                let follows = scroller.filter(|v| groups.iter().any(|(id, _)| id == v));
                let key = exact_kernel::motion::node_key(key);
                // Held where its scroller is not placed, the engine's time
                // moves with the scroller: those words are made again.
                if self.sent.get(&id).is_some_and(|(old, _, was)| {
                    *old == basis
                        && (epoch == since || !p.host().lowered_changed_after(key, since))
                        && scroller == follows
                        && *was == follows
                }) {
                    continue;
                }
                let base = basis.base;
                let mut at = crate::paint::Presented::IDENTITY;
                at.translate = (base[0], base[1]);
                at.scale = (base[2], base[7]);
                at.rotate = base[3];
                at.opacity = base[4];
                let words = p.host().layer_tracks(key, &at, basis.reference, groups);
                (words.into(), follows)
            };
            match self.sent.get_mut(&id) {
                Some((old, was, _)) if *was == *words => *old = basis,
                _ => {
                    ops.extend([layer::TRACKS, id, words.len() as u32]);
                    ops.extend(words.iter());
                    self.sent.insert(id, (basis, words.into_owned(), follows));
                }
            }
        }
    }
}
