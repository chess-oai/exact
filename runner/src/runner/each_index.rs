//! Structurally shared 16-way radix indexes for incremental keyed resource
//! families: `PositionSet` (failed positions, wildcard store readers, live
//! upload members) and `SecretReaders` (per-granted-secret reader positions).

use std::rc::Rc;

const POS_LEAF_BITS: usize = 64;
const POS_LEAF_SHIFT: u32 = 6;
const POS_LEAF_MASK: usize = POS_LEAF_BITS - 1;
const POS_BRANCH_CAP: usize = 16;
const POS_BRANCH_SHIFT: u32 = 4;
const POS_BRANCH_MASK: usize = POS_BRANCH_CAP - 1;

#[derive(Clone, Debug)]
enum PosNode {
    Empty,
    Leaf(u64),
    Branch {
        /// Bit `k` is set iff `children[k]` holds at least one set position.
        nonempty: u16,
        children: Rc<[PosNode; POS_BRANCH_CAP]>,
    },
}

fn pos_shift_for_len(len: usize) -> u32 {
    let leaves = len.div_ceil(POS_LEAF_BITS);
    let mut cap = 1usize;
    let mut shift = 0u32;
    while cap < leaves {
        cap = cap.saturating_mul(POS_BRANCH_CAP);
        shift += POS_BRANCH_SHIFT;
    }
    shift
}

fn set_pos_node<const COUNT_FAILED: bool>(
    node: &mut PosNode,
    shift: u32,
    pos: usize,
    value: bool,
) -> bool {
    if shift == 0 {
        let mask = 1u64 << (pos & POS_LEAF_MASK);
        let old = match *node {
            PosNode::Empty => 0,
            PosNode::Leaf(bits) => bits,
            PosNode::Branch { .. } => unreachable!("PositionSet shift == 0 cannot be Branch"),
        };
        let next = if value { old | mask } else { old & !mask };
        if next == old {
            return false;
        }
        *node = if next == 0 {
            PosNode::Empty
        } else {
            PosNode::Leaf(next)
        };
        return true;
    }
    let k = (pos >> (POS_LEAF_SHIFT + shift - POS_BRANCH_SHIFT)) & POS_BRANCH_MASK;
    let k_bit = 1u16 << k;
    if matches!(node, PosNode::Empty) {
        if !value {
            return false;
        }
        let mut children = [const { PosNode::Empty }; POS_BRANCH_CAP];
        let changed =
            set_pos_node::<COUNT_FAILED>(&mut children[k], shift - POS_BRANCH_SHIFT, pos, true);
        debug_assert!(changed);
        *node = PosNode::Branch {
            nonempty: k_bit,
            children: Rc::new(children),
        };
        return true;
    }
    let PosNode::Branch { nonempty, children } = node else {
        unreachable!("PositionSet shift > 0 must be Branch or Empty");
    };
    if !value && (*nonempty & k_bit) == 0 {
        return false;
    }
    #[cfg(test)]
    let will_clone = COUNT_FAILED && Rc::strong_count(children) > 1;
    let arr = Rc::make_mut(children);
    #[cfg(test)]
    if will_clone {
        super::scale_tests::count_failed_entries_copied(POS_BRANCH_CAP);
    }
    let changed = set_pos_node::<COUNT_FAILED>(&mut arr[k], shift - POS_BRANCH_SHIFT, pos, value);
    if !changed {
        return false;
    }
    if matches!(arr[k], PosNode::Empty) {
        *nonempty &= !k_bit;
    } else {
        *nonempty |= k_bit;
    }
    if *nonempty == 0 {
        *node = PosNode::Empty;
    }
    true
}

fn visit_pos_node(node: &PosNode, shift: u32, base: usize, len: usize, f: &mut impl FnMut(usize)) {
    if shift == 0 {
        let PosNode::Leaf(mut bits) = *node else {
            return;
        };
        while bits != 0 {
            let bit = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let pos = base | bit;
            debug_assert!(pos < len);
            f(pos);
        }
        return;
    }
    let PosNode::Branch {
        mut nonempty,
        children,
    } = node
    else {
        return;
    };
    let child_shift = shift - POS_BRANCH_SHIFT;
    let bit_offset = POS_LEAF_SHIFT + child_shift;
    while nonempty != 0 {
        let k = nonempty.trailing_zeros() as usize;
        nonempty &= nonempty - 1;
        visit_pos_node(&children[k], child_shift, base | (k << bit_offset), len, f);
    }
}

/// Structurally shared 16-way radix bitset over `0..len` (64 positions per
/// leaf) tracking member first-positions in list order (failed positions,
/// per-secret store readers, wildcard store readers, and live upload members).
/// Allocates nothing while empty, finds the first set position in
/// O(log_16(N / 64)), iterates `k` set positions in O(k log N), and toggles
/// one position by cloning at most one path of 16-slot arrays.
#[derive(Clone, Debug)]
pub(in crate::runner) struct PositionSet {
    len: usize,
    count: usize,
    shift: u32,
    root: PosNode,
}

impl PositionSet {
    pub(in crate::runner) fn empty(len: usize) -> Self {
        Self {
            len,
            count: 0,
            shift: pos_shift_for_len(len),
            root: PosNode::Empty,
        }
    }

    #[inline]
    pub(in crate::runner) fn count(&self) -> usize {
        self.count
    }

    pub(in crate::runner) fn contains(&self, pos: usize) -> bool {
        if pos >= self.len || self.count == 0 {
            return false;
        }
        let mut node = &self.root;
        let mut shift = self.shift;
        while shift > 0 {
            let PosNode::Branch { nonempty, children } = node else {
                return false;
            };
            let k = (pos >> (POS_LEAF_SHIFT + shift - POS_BRANCH_SHIFT)) & POS_BRANCH_MASK;
            if (*nonempty & (1u16 << k)) == 0 {
                return false;
            }
            node = &children[k];
            shift -= POS_BRANCH_SHIFT;
        }
        match *node {
            PosNode::Leaf(bits) => (bits & (1u64 << (pos & POS_LEAF_MASK))) != 0,
            PosNode::Empty => false,
            PosNode::Branch { .. } => unreachable!("PositionSet shift == 0 cannot be Branch"),
        }
    }

    pub(in crate::runner) fn first(&self) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let mut node = &self.root;
        let mut shift = self.shift;
        let mut pos = 0usize;
        while shift > 0 {
            let PosNode::Branch { nonempty, children } = node else {
                unreachable!("non-empty PositionSet must have Branch at shift > 0");
            };
            debug_assert_ne!(*nonempty, 0);
            let k = nonempty.trailing_zeros() as usize;
            pos |= k << (POS_LEAF_SHIFT + shift - POS_BRANCH_SHIFT);
            node = &children[k];
            shift -= POS_BRANCH_SHIFT;
        }
        let PosNode::Leaf(bits) = *node else {
            unreachable!("non-empty PositionSet must have Leaf at shift == 0");
        };
        debug_assert_ne!(bits, 0);
        pos |= bits.trailing_zeros() as usize;
        debug_assert!(pos < self.len);
        Some(pos)
    }

    pub(in crate::runner) fn for_each_set(&self, mut f: impl FnMut(usize)) {
        if self.count == 0 {
            return;
        }
        visit_pos_node(&self.root, self.shift, 0, self.len, &mut f);
    }

    fn set_inner<const COUNT_FAILED: bool>(&mut self, pos: usize, value: bool) {
        assert!(
            pos < self.len,
            "PositionSet::set pos {pos} out of bounds (len {})",
            self.len
        );
        if self.contains(pos) == value {
            return;
        }
        if set_pos_node::<COUNT_FAILED>(&mut self.root, self.shift, pos, value) {
            if value {
                self.count += 1;
            } else {
                self.count = self
                    .count
                    .checked_sub(1)
                    .expect("PositionSet count underflow");
            }
        }
        debug_assert!((self.count == 0) == matches!(self.root, PosNode::Empty));
    }

    pub(in crate::runner) fn set(&mut self, pos: usize, value: bool) {
        self.set_inner::<false>(pos, value);
    }

    pub(in crate::runner) fn set_failed(&mut self, pos: usize, failed: bool) {
        self.set_inner::<true>(pos, failed);
    }
}

const SECRET_BRANCH_CAP: usize = 16;
const SECRET_BRANCH_SHIFT: u32 = 4;
const SECRET_BRANCH_MASK: usize = SECRET_BRANCH_CAP - 1;

#[derive(Clone, Debug)]
enum SecretNode {
    Empty,
    Leaf(Rc<[Option<PositionSet>; SECRET_BRANCH_CAP]>),
    Branch(Rc<[SecretNode; SECRET_BRANCH_CAP]>),
}

fn secret_shift_for_len(len: usize) -> u32 {
    let mut cap = SECRET_BRANCH_CAP;
    let mut shift = 0u32;
    while cap < len {
        cap = cap.saturating_mul(SECRET_BRANCH_CAP);
        shift += SECRET_BRANCH_SHIFT;
    }
    shift
}

fn insert_secret_node(
    node: &mut SecretNode,
    shift: u32,
    secret_id: usize,
    pos: usize,
    list_len: usize,
) -> bool {
    if shift == 0 {
        let k = secret_id & SECRET_BRANCH_MASK;
        if matches!(node, SecretNode::Empty) {
            let mut slots = [const { None }; SECRET_BRANCH_CAP];
            let mut set = PositionSet::empty(list_len);
            set.set(pos, true);
            slots[k] = Some(set);
            *node = SecretNode::Leaf(Rc::new(slots));
            return true;
        }
        let SecretNode::Leaf(slots_rc) = node else {
            unreachable!("SecretReaders shift == 0 cannot be Branch");
        };
        #[cfg(test)]
        let will_clone = Rc::strong_count(slots_rc) > 1;
        let slots = Rc::make_mut(slots_rc);
        #[cfg(test)]
        if will_clone {
            super::scale_tests::count_secret_entries_copied(SECRET_BRANCH_CAP);
        }
        match &mut slots[k] {
            Some(set) => {
                set.set(pos, true);
                false
            }
            slot @ None => {
                let mut set = PositionSet::empty(list_len);
                set.set(pos, true);
                *slot = Some(set);
                true
            }
        }
    } else {
        let k = (secret_id >> shift) & SECRET_BRANCH_MASK;
        if matches!(node, SecretNode::Empty) {
            let mut children = [const { SecretNode::Empty }; SECRET_BRANCH_CAP];
            let added = insert_secret_node(
                &mut children[k],
                shift - SECRET_BRANCH_SHIFT,
                secret_id,
                pos,
                list_len,
            );
            *node = SecretNode::Branch(Rc::new(children));
            return added;
        }
        let SecretNode::Branch(children_rc) = node else {
            unreachable!("SecretReaders shift > 0 cannot be Leaf");
        };
        #[cfg(test)]
        let will_clone = Rc::strong_count(children_rc) > 1;
        let children = Rc::make_mut(children_rc);
        #[cfg(test)]
        if will_clone {
            super::scale_tests::count_secret_entries_copied(SECRET_BRANCH_CAP);
        }
        insert_secret_node(
            &mut children[k],
            shift - SECRET_BRANCH_SHIFT,
            secret_id,
            pos,
            list_len,
        )
    }
}

/// Structurally shared 16-way persistent radix map from granted secret ID
/// (`0..secret_count`) to the [`PositionSet`] of listed members reading that
/// secret. Allocates nothing while empty and updates one entry by copying at
/// most one path of 16-slot arrays with zero string clones.
#[derive(Clone, Debug)]
pub(in crate::runner) struct SecretReaders {
    secret_count: usize,
    list_len: usize,
    count: usize,
    shift: u32,
    root: SecretNode,
}

impl SecretReaders {
    pub(in crate::runner) fn empty(secret_count: usize, list_len: usize) -> Self {
        Self {
            secret_count,
            list_len,
            count: 0,
            shift: secret_shift_for_len(secret_count),
            root: SecretNode::Empty,
        }
    }

    #[inline]
    pub(in crate::runner) fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub(in crate::runner) fn get(&self, secret_id: usize) -> Option<&PositionSet> {
        if self.count == 0 || secret_id >= self.secret_count {
            return None;
        }
        let mut node = &self.root;
        let mut shift = self.shift;
        while shift > 0 {
            let SecretNode::Branch(children) = node else {
                return None;
            };
            node = &children[(secret_id >> shift) & SECRET_BRANCH_MASK];
            shift -= SECRET_BRANCH_SHIFT;
        }
        let SecretNode::Leaf(slots) = node else {
            return None;
        };
        slots[secret_id & SECRET_BRANCH_MASK].as_ref()
    }

    pub(in crate::runner) fn contains(&self, secret_id: usize, pos: usize) -> bool {
        self.get(secret_id).is_some_and(|set| set.contains(pos))
    }

    pub(in crate::runner) fn insert(&mut self, secret_id: usize, pos: usize) {
        assert!(
            secret_id < self.secret_count,
            "SecretReaders::insert secret_id {secret_id} out of bounds (len {})",
            self.secret_count
        );
        assert!(
            pos < self.list_len,
            "SecretReaders::insert pos {pos} out of bounds (len {})",
            self.list_len
        );
        if self.contains(secret_id, pos) {
            return;
        }
        if insert_secret_node(&mut self.root, self.shift, secret_id, pos, self.list_len) {
            self.count += 1;
        }
        debug_assert!((self.count == 0) == matches!(self.root, SecretNode::Empty));
    }
}
