//! The `value`s the presenter keeps a typed text or choice against (LLP
//! 1069.001 D4): one a commit changes, removes or renews is replaced, even
//! if a later commit writes the old value back, as the web build's write of
//! `value` replaces the element's own.
use exact_kernel::{CommitReceipt, Kernel, NodeKey, NodeRef, NodeType, PropId, ViewId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct ValueWatch {
    watched: BTreeMap<ViewId, (NodeKey, u64, String)>,
    replaced: BTreeSet<ViewId>,
    moved: BTreeMap<ViewId, String>,
    fields: BTreeSet<NodeKey>,
}

impl ValueWatch {
    pub(crate) fn field(&mut self, node: &NodeRef<'_>) {
        if node.node_type == NodeType::TextInput {
            self.fields.insert(node.key);
        }
    }

    pub(crate) fn fields_committed(&mut self, kernel: &Kernel, receipt: &CommitReceipt) {
        if let Some(field) = receipt
            .reconcile_field
            .and_then(|key| kernel.node_by_key(key))
        {
            self.field(&field);
            self.replace(field.id);
        }
        for key in &receipt.destroyed {
            self.fields.remove(key);
        }
        for key in receipt.created.iter().chain(&receipt.touched) {
            if let Some(node) = kernel.node_by_key(*key) {
                self.field(&node);
            }
        }
    }

    /// Fields whose committed props may need presenting, once per host turn.
    pub(crate) fn take_fields(&mut self) -> BTreeSet<NodeKey> {
        std::mem::take(&mut self.fields)
    }

    #[cfg(test)]
    pub(crate) fn pending_fields(&self) -> usize {
        self.fields.len()
    }

    /// Watch `view`'s committed value from its current kernel identity and
    /// displayed-value revision; `None` stops watching.
    pub(crate) fn watch(&mut self, view: ViewId, at: Option<(NodeKey, u64, String)>) {
        self.moved.remove(&view);
        match at {
            Some(at) => {
                self.replaced.remove(&view);
                self.watched.insert(view, at);
            }
            None => {
                self.watched.remove(&view);
            }
        }
    }

    /// Whether `view` is watched: no commit has replaced its value since.
    pub(crate) fn watching(&self, view: ViewId) -> bool {
        self.watched.contains_key(&view)
    }

    /// End `view`'s watch and mark it replaced (removed, renewed, or reconciled).
    pub(crate) fn replace(&mut self, view: ViewId) {
        if self.watched.remove(&view).is_some() {
            self.moved.remove(&view);
            self.replaced.insert(view);
        }
    }

    /// Check touched nodes against per-commit displayed-value revisions.
    /// A binding that changed without changing what the field shows keeps the
    /// draft and advances its baseline so a later `type` change stays matched.
    pub(crate) fn sync_touched(&mut self, kernel: &Kernel, receipt: &CommitReceipt) {
        if self.watched.is_empty() {
            return;
        }
        for key in &receipt.touched {
            let Some(node) = kernel.node_by_key(*key) else {
                continue;
            };
            let id = node.id;
            let Some((watched_key, watched_rev, watched_at)) = self.watched.get_mut(&id) else {
                continue;
            };
            let rev = kernel.value_revision(node.key);
            if *watched_key != node.key || *watched_rev != rev {
                self.watched.remove(&id);
                self.moved.remove(&id);
                self.replaced.insert(id);
            } else {
                let bound = node.props.str(PropId::Value).unwrap_or("");
                if watched_at != bound {
                    *watched_at = bound.to_owned();
                    self.moved.insert(id, bound.to_owned());
                }
            }
        }
    }

    /// Watched views replaced since the last call.
    pub(crate) fn take_replaced(&mut self) -> BTreeSet<ViewId> {
        std::mem::take(&mut self.replaced)
    }

    /// Watched views whose raw bound value moved without changing what the
    /// field shows since the last call.
    pub(crate) fn take_moved(&mut self) -> BTreeMap<ViewId, String> {
        std::mem::take(&mut self.moved)
    }
}

impl<D: exact_runner::DataSource> super::Host<D> {
    /// Watch `id`'s committed `value` from its current kernel key and displayed-value revision.
    pub(crate) fn watch_value(&mut self, id: ViewId) {
        let at = self.runner.kernel().node(id).map(|n| {
            let bound = n.props.str(PropId::Value).unwrap_or("").to_owned();
            (n.key, self.runner.kernel().value_revision(n.key), bound)
        });
        self.values.watch(id, at);
    }

    /// Stop watching `id`'s committed `value`.
    pub(crate) fn unwatch_value(&mut self, id: ViewId) {
        self.values.watch(id, None);
    }

    /// Stamp for the stage's cached pop-pair lookup: bumps only on commits
    /// that can change shared-element route pairs or renew live nodes.
    pub(crate) fn pops_stamp(&self) -> (u64, u64) {
        (
            self.runner.kernel().shared_element_epoch(),
            self.pops_renewed,
        )
    }
}
