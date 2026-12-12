//! Node-level dirty tracking awaiting kept-row invalidation.
use exact_kernel::id::IdSet;
use exact_kernel::NodeKey;

/// Node changes awaiting row invalidation, and the last unpainted commit's time.
#[derive(Default)]
pub struct Dirty {
    pub(super) hard: Vec<NodeKey>,
    /// Nodes whose inherited presentation changed (such as `:active`/`:hover`
    /// `color` or a `visibility` transition): descendant kept rows, including a
    /// scroller's own rows, must re-record.
    pub(super) inherited: Vec<NodeKey>,
    pub(super) destroyed: bool,
    pub(super) moved: Vec<NodeKey>,
    /// Nodes a commit bound to another item (LLP 1078).
    pub(super) renewed: Vec<NodeKey>,
    /// When the latest commit landed, ms (where a numeric roll starts).
    pub(super) committed: Option<f64>,
    /// A list a transition moves (a `d`, a `filter`, a clip) presented a
    /// new value: a retained region's picture of it is stale.
    pub(super) moving: bool,
}

impl Dirty {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) fn restore_commit(&mut self, at: Option<f64>) {
        self.committed = self.committed.into_iter().chain(at).reduce(f64::max);
    }

    #[cfg(test)]
    pub(crate) fn pending_nodes(&self) -> usize {
        self.hard.len() + self.moved.len() + self.renewed.len()
    }

    /// Take node changes while keeping the commit time for the next paint's numeric roll.
    pub(crate) fn take_changes(&mut self) -> Self {
        let changes = std::mem::take(self);
        self.committed = changes.committed;
        changes
    }

    /// The changed nodes when the damage is known and none has lost its ancestry.
    pub(crate) fn known_nodes(&self) -> Option<impl Iterator<Item = NodeKey> + '_> {
        let nodes = self.hard.iter().chain(&self.moved).chain(&self.renewed);
        (!self.destroyed && nodes.clone().next().is_some()).then(|| nodes.copied())
    }

    /// A commit's nodes, and when it landed (ms).
    pub fn commit(&mut self, r: &exact_kernel::CommitReceipt, at: f64) {
        self.committed = Some(at);
        self.hard.extend(&r.touched);
        self.hard.extend(&r.created);
        self.hard.extend(&r.destroyed);
        self.destroyed |= !r.destroyed.is_empty();
        self.renewed.extend(&r.renewed);
    }

    /// A layout's moved frames; paragraphs whose exclusions changed, boxes
    /// the kernel restyled in place, and nodes it published anew beside a
    /// frame that stayed, as changed.
    pub fn layout(&mut self, r: &exact_kernel::LayoutReceipt) {
        let moved: IdSet<NodeKey> = r.changed.iter().copied().collect();
        self.moved.extend(&r.changed);
        self.hard.extend(&r.flow_changed);
        self.hard.extend(&r.restyled);
        self.hard
            .extend(r.updated.iter().filter(|key| !moved.contains(*key)));
    }

    /// A node whose presentation changed.
    pub fn node(&mut self, key: NodeKey) {
        self.hard.push(key);
    }

    /// A node whose inherited presentation changed: reaches descendant rows
    /// even across a scroller boundary.
    pub fn inherited(&mut self, key: NodeKey) {
        self.hard.push(key);
        self.inherited.push(key);
    }

    /// A node whose list value a transition moves presented a new one
    /// (LLP 1003.003 D7): its row, and a retained region's picture, redraw.
    pub fn moving(&mut self, key: NodeKey) {
        self.hard.push(key);
        self.moving = true;
    }
}
