//! Tree deltas: what changed between two views of a page, so repeat views cost only the changes.
//!
//! `apply(old, &diff(old, new)) == new` for any two node lists with unique refs (property-tested).

use std::collections::{HashMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::methods::Node;
use crate::types::NodeRef;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TreeDelta {
    /// Refs no longer in the view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<NodeRef>,
    /// New nodes and nodes whose fields changed (complete nodes, not field diffs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upserted: Vec<Node>,
    /// The full ref order, sent only when it isn't "old order without the removed refs, then new refs in the
    /// order of `upserted`".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<NodeRef>>,
    /// Refs in `upserted` whose node changed only where it is (its box, whether it's on screen or covered):
    /// moved by a change elsewhere, not changed itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<NodeRef>,
    /// Refs in `upserted` that were on the page at the base view but outside its byte budget: not new, and
    /// whether they changed isn't known (a base cut short, a whole tree now).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside_base: Vec<NodeRef>,
}

impl TreeDelta {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.upserted.is_empty() && self.order.is_none()
    }
}

/// The order `apply` produces without an explicit `order`.
fn default_order(old: &[Node], removed: &HashSet<NodeRef>, upserted: &[Node]) -> Vec<NodeRef> {
    let kept: HashSet<NodeRef> = old.iter().map(|n| n.node).collect();
    old.iter()
        .map(|n| n.node)
        .filter(|r| !removed.contains(r))
        .chain(
            upserted
                .iter()
                .map(|n| n.node)
                .filter(|r| !kept.contains(r)),
        )
        .collect()
}

pub fn diff(old: &[Node], new: &[Node]) -> TreeDelta {
    let before: HashMap<NodeRef, &Node> = old.iter().map(|n| (n.node, n)).collect();
    let now: HashSet<NodeRef> = new.iter().map(|n| n.node).collect();
    let removed: Vec<NodeRef> = old
        .iter()
        .map(|n| n.node)
        .filter(|r| !now.contains(r))
        .collect();
    let upserted: Vec<Node> = new
        .iter()
        .filter(|n| before.get(&n.node) != Some(n))
        .cloned()
        .collect();
    let gone: HashSet<NodeRef> = removed.iter().copied().collect();
    let target: Vec<NodeRef> = new.iter().map(|n| n.node).collect();
    let order = (default_order(old, &gone, &upserted) != target).then_some(target);
    let moved = upserted
        .iter()
        .filter(|n| before.get(&n.node).is_some_and(|b| only_moved(b, n)))
        .map(|n| n.node)
        .collect();
    TreeDelta {
        removed,
        upserted,
        order,
        moved,
        // Known only to whoever kept the base (its ref floor): `tree.view` fills it.
        outside_base: Vec::new(),
    }
}

/// `new` differs from `old` only where it is: its box, on screen or not, covered or not.
fn only_moved(old: &Node, new: &Node) -> bool {
    let mut placed = old.clone();
    placed.bounds = new.bounds;
    placed.state.in_viewport = new.state.in_viewport;
    placed.state.obscured = new.state.obscured;
    &placed == new
}

pub fn apply(old: &[Node], delta: &TreeDelta) -> Vec<Node> {
    let gone: HashSet<NodeRef> = delta.removed.iter().copied().collect();
    let mut by_ref: HashMap<NodeRef, Node> = old
        .iter()
        .filter(|n| !gone.contains(&n.node))
        .map(|n| (n.node, n.clone()))
        .collect();
    for n in &delta.upserted {
        by_ref.insert(n.node, n.clone());
    }
    let order = match &delta.order {
        Some(o) => o.clone(),
        None => default_order(old, &gone, &delta.upserted),
    };
    order
        .into_iter()
        .filter_map(|r| by_ref.remove(&r))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::methods::NodeState;

    fn node(r: u32, name: &str) -> Node {
        Node {
            node: NodeRef(r),
            role: "button".into(),
            name: name.into(),
            value: None,
            url: None,
            within: None,
            frame: None,
            state: NodeState::default(),
            bounds: [0.0; 4],
            ops: vec![],
            heading: None,
            form: None,
            region: None,
            description: None,
            notes: vec![],
            options: vec![],
            option_count: None,
            kids: vec![],
            key: None,
        }
    }

    /// xorshift64: deterministic, dependency-free randomness for the property test.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }
    }

    fn random_view(rng: &mut Rng, pool: u32) -> Vec<Node> {
        let mut refs: Vec<u32> = (1..=pool).filter(|_| rng.below(3) != 0).collect();
        // Shuffle sometimes, so reorders are covered.
        if rng.below(4) == 0 {
            for i in (1..refs.len()).rev() {
                refs.swap(i, rng.below(i as u64 + 1) as usize);
            }
        }
        refs.into_iter()
            .map(|r| node(r, ["Save", "Open", "Close"][rng.below(3) as usize]))
            .collect()
    }

    #[test]
    fn apply_diff_round_trips() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for _ in 0..5_000 {
            let pool = 1 + rng.below(40) as u32;
            let a = random_view(&mut rng, pool);
            let b = random_view(&mut rng, pool);
            let d = diff(&a, &b);
            assert_eq!(apply(&a, &d), b, "a={a:?}\nd={d:?}");
            // And through the wire format.
            let wire: TreeDelta =
                serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
            assert_eq!(apply(&a, &wire), b);
        }
    }

    #[test]
    fn small_changes_stay_small() {
        let a: Vec<Node> = (1..=100).map(|r| node(r, "Save")).collect();
        let mut b = a.clone();
        b[10].name = "Saved".into();
        b.remove(50);
        b.push(node(101, "New"));
        let d = diff(&a, &b);
        assert_eq!(d.removed, vec![NodeRef(51)]);
        assert_eq!(d.upserted.len(), 2);
        assert!(d.order.is_none(), "appending keeps the default order");
        assert!(diff(&a, &a).is_empty());
    }

    #[test]
    fn moved_only_is_told_apart() {
        let a: Vec<Node> = (1..=4).map(|r| node(r, "Card")).collect();
        let mut b = a.clone();
        b[1].bounds = [0.0, 40.0, 10.0, 10.0];
        b[1].state.in_viewport = true;
        b[2].bounds = [0.0, 80.0, 10.0, 10.0];
        b[2].name = "Card moved".into();
        b[3].state.obscured = Some(true);
        b.push(node(5, "New"));
        let d = diff(&a, &b);
        assert_eq!(d.upserted.len(), 4);
        assert_eq!(d.moved, vec![NodeRef(2), NodeRef(4)]);
        assert_eq!(apply(&a, &d), b);
    }
}
