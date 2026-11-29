//! Per-window tab model: order, active tab, opener, ownership (human / agent), recently closed tabs.
//! Touches no platform types; the shell mutates this model, then renders the UI from it.

use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub u64);

/// Who owns a tab. Agent tabs are separated from human tabs visually and (in Phase 2) by permissions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Owner {
    Human,
    Agent(String),
}

impl Owner {
    pub fn is_agent(&self) -> bool {
        matches!(self, Self::Agent(_))
    }
}

/// Where a new tab is inserted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// At the end (⌘T).
    End,
    /// After the last tab the opener opened, or right after the opener (links / popups).
    AfterOpener,
}

#[derive(Debug, Clone)]
pub struct Tab {
    pub id: TabId,
    pub owner: Owner,
    pub opener: Option<TabId>,
    /// Last time the tab was selected (model clock tick). The suspension policy picks the oldest.
    pub last_active: u64,
    pub url: String,
    pub title: String,
    /// Pinned: kept small at the start of the strip. Human tabs only.
    pub pinned: bool,
}

/// Summary of a closed tab so it can be reopened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedTab {
    pub owner: Owner,
    pub url: String,
    pub title: String,
    pub index: usize,
    /// Platform tab state (macOS `interactionState` bytes).
    pub state: Option<Vec<u8>>,
}

const CLOSED_LIMIT: usize = 25;

#[derive(Debug, Default)]
pub struct TabList {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    next_id: u64,
    clock: u64,
    closed: VecDeque<ClosedTab>,
}

impl TabList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn active(&self) -> Option<TabId> {
        self.active
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// Opens a tab. With an opener, ownership is inherited from it: a popup opened by an agent is an agent tab,
    /// one opened by a human is a human tab (the `owner` argument is ignored).
    pub fn open(
        &mut self,
        owner: Owner,
        opener: Option<TabId>,
        placement: Placement,
        activate: bool,
    ) -> TabId {
        let opener = opener.filter(|o| self.get(*o).is_some());
        let owner = opener
            .and_then(|o| self.get(o))
            .map(|o| o.owner.clone())
            .unwrap_or(owner);
        self.next_id += 1;
        let id = TabId(self.next_id);
        let index = match (placement, opener) {
            (Placement::AfterOpener, Some(o)) => {
                let oi = self.index_of(o).expect("opener exists");
                // After the run of consecutive tabs that share this opener
                let mut i = oi + 1;
                while i < self.tabs.len() && self.tabs[i].opener == Some(o) {
                    i += 1;
                }
                i
            }
            _ => self.tabs.len(),
        };
        // New tabs never go among the pinned ones.
        let index = index.max(self.pinned_count());
        let now = self.tick();
        self.tabs.insert(
            index,
            Tab {
                id,
                owner,
                opener,
                last_active: now,
                url: String::new(),
                title: String::new(),
                pinned: false,
            },
        );
        if activate || self.active.is_none() {
            self.active = Some(id);
        }
        id
    }

    pub fn select(&mut self, id: TabId) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        let now = self.tick();
        if let Some(t) = self.get_mut(id) {
            t.last_active = now;
        }
        self.active = Some(id);
        true
    }

    /// Selects the tab `offset` positions away, wrapping around.
    pub fn select_relative(&mut self, offset: isize) -> Option<TabId> {
        let n = self.tabs.len() as isize;
        if n == 0 {
            return None;
        }
        let cur = self.active.and_then(|a| self.index_of(a)).unwrap_or(0) as isize;
        let id = self.tabs[((cur + offset).rem_euclid(n)) as usize].id;
        self.select(id);
        Some(id)
    }

    /// ⌘1..⌘8 → the tab at that position, ⌘9 → the last tab.
    pub fn select_number(&mut self, n: usize) -> Option<TabId> {
        let id = if n >= 9 {
            self.tabs.last()?.id
        } else {
            self.tabs.get(n.checked_sub(1)?)?.id
        };
        self.select(id);
        Some(id)
    }

    /// Closes a tab. If it was active, selects its opener when still open, otherwise the tab to the right,
    /// otherwise the tab to the left.
    pub fn close(&mut self, id: TabId, state: Option<Vec<u8>>) -> Option<ClosedTab> {
        let index = self.index_of(id)?;
        let tab = self.tabs.remove(index);
        for t in &mut self.tabs {
            if t.opener == Some(id) {
                t.opener = None;
            }
        }
        if self.active == Some(id) {
            let next = tab.opener.filter(|o| self.get(*o).is_some()).or_else(|| {
                self.tabs
                    .get(index)
                    .or_else(|| index.checked_sub(1).and_then(|i| self.tabs.get(i)))
                    .map(|t| t.id)
            });
            self.active = None;
            if let Some(n) = next {
                self.select(n);
            }
        }
        let closed = ClosedTab {
            owner: tab.owner,
            url: tab.url,
            title: tab.title,
            index,
            state,
        };
        self.closed.push_front(closed.clone());
        self.closed.truncate(CLOSED_LIMIT);
        Some(closed)
    }

    /// Forgets the tab closed last (it moved to another window rather than closing: ⌘⇧T mustn't bring back a copy).
    pub fn forget_last_closed(&mut self) {
        self.closed.pop_front();
    }

    /// Reopens the most recently closed **human** tab (⌘⇧T never brings back agent tabs).
    pub fn reopen_closed(&mut self) -> Option<(TabId, ClosedTab)> {
        let pos = self.closed.iter().position(|c| c.owner == Owner::Human)?;
        let closed = self.closed.remove(pos)?;
        self.next_id += 1;
        let id = TabId(self.next_id);
        let index = closed.index.clamp(self.pinned_count(), self.tabs.len());
        let now = self.tick();
        self.tabs.insert(
            index,
            Tab {
                id,
                owner: closed.owner.clone(),
                opener: None,
                last_active: now,
                url: closed.url.clone(),
                title: closed.title.clone(),
                pinned: false,
            },
        );
        self.active = Some(id);
        Some((id, closed))
    }

    /// Moves a tab to position `to`, within its group: pinned tabs stay among the pinned, others after them.
    pub fn move_tab(&mut self, id: TabId, to: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let tab = self.tabs.remove(from);
        let pinned = self.pinned_count();
        let to = if tab.pinned {
            to.min(pinned)
        } else {
            to.clamp(pinned, self.tabs.len())
        };
        self.tabs.insert(to, tab);
        true
    }

    /// How many tabs are pinned (they come first).
    pub fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|t| t.pinned).count()
    }

    /// Pins a human tab (it moves to the end of the pinned ones) or unpins it (it moves just after them).
    pub fn set_pinned(&mut self, id: TabId, pinned: bool) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        if self.tabs[from].owner != Owner::Human || self.tabs[from].pinned == pinned {
            return false;
        }
        let mut tab = self.tabs.remove(from);
        tab.pinned = pinned;
        let at = self.pinned_count();
        self.tabs.insert(at, tab);
        true
    }

    /// Model invariants, checked by tests and debug builds.
    pub fn check_invariants(&self) -> Result<(), String> {
        let mut ids: Vec<_> = self.tabs.iter().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        if ids.len() != self.tabs.len() {
            return Err("duplicate tab id".into());
        }
        match (self.tabs.is_empty(), self.active) {
            (true, Some(_)) => return Err("active tab set while there are no tabs".into()),
            (false, None) => return Err("no active tab while tabs exist".into()),
            (false, Some(a)) if self.get(a).is_none() => {
                return Err("active tab is not in the list".into());
            }
            _ => {}
        }
        let pinned = self.pinned_count();
        if self.tabs[pinned..].iter().any(|t| t.pinned) {
            return Err("a pinned tab after an unpinned one".into());
        }
        if self
            .tabs
            .iter()
            .any(|t| t.pinned && t.owner != Owner::Human)
        {
            return Err("a pinned agent tab".into());
        }
        for t in &self.tabs {
            if let Some(o) = t.opener {
                let opener = self.get(o).ok_or("opener is not in the list")?;
                if opener.owner != t.owner {
                    return Err("owner differs from opener".into());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn popup_inherits_owner_and_lands_after_opener() {
        let mut l = TabList::new();
        let a = l.open(Owner::Human, None, Placement::End, true);
        let b = l.open(Owner::Agent("x".into()), None, Placement::End, true);
        let c = l.open(Owner::Human, None, Placement::End, true);
        let p1 = l.open(Owner::Human, Some(b), Placement::AfterOpener, false);
        let p2 = l.open(Owner::Human, Some(b), Placement::AfterOpener, false);
        assert_eq!(l.get(p1).unwrap().owner, Owner::Agent("x".into()));
        let order: Vec<_> = l.tabs().iter().map(|t| t.id).collect();
        assert_eq!(order, vec![a, b, p1, p2, c]);
        assert_eq!(l.active(), Some(c));
        l.check_invariants().unwrap();
    }

    #[test]
    fn pinned_tabs_stay_first() {
        let mut l = TabList::new();
        let a = l.open(Owner::Human, None, Placement::End, true);
        let b = l.open(Owner::Human, None, Placement::End, true);
        let c = l.open(Owner::Agent("x".into()), None, Placement::End, false);
        assert!(l.set_pinned(b, true));
        assert!(!l.set_pinned(c, true), "agent tabs aren't pinned");
        let order = |l: &TabList| l.tabs().iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(order(&l), vec![b, a, c]);
        // A link from a pinned tab, and moves, stay out of the pinned group.
        let p = l.open(Owner::Human, Some(b), Placement::AfterOpener, false);
        assert_eq!(order(&l), vec![b, p, a, c]);
        l.move_tab(c, 0);
        assert_eq!(order(&l), vec![b, c, p, a]);
        l.move_tab(b, 3);
        assert_eq!(order(&l)[0], b);
        assert!(l.set_pinned(b, false));
        assert_eq!(l.pinned_count(), 0);
        l.check_invariants().unwrap();
    }

    #[test]
    fn closing_active_prefers_opener_then_right_then_left() {
        let mut l = TabList::new();
        let a = l.open(Owner::Human, None, Placement::End, true);
        let b = l.open(Owner::Human, None, Placement::End, true);
        let child = l.open(Owner::Human, Some(a), Placement::AfterOpener, true);
        l.close(child, None);
        assert_eq!(l.active(), Some(a), "opener");
        l.select(a);
        l.close(a, None);
        assert_eq!(l.active(), Some(b), "right neighbour");
        let c = l.open(Owner::Human, None, Placement::End, true);
        l.close(c, None);
        assert_eq!(l.active(), Some(b), "left neighbour");
        l.close(b, None);
        assert_eq!(l.active(), None);
        l.check_invariants().unwrap();
    }

    #[test]
    fn reopen_skips_agent_tabs() {
        let mut l = TabList::new();
        let h = l.open(Owner::Human, None, Placement::End, true);
        l.get_mut(h).unwrap().url = "https://a".into();
        let g = l.open(Owner::Agent("x".into()), None, Placement::End, true);
        l.close(h, Some(vec![1, 2]));
        l.close(g, None);
        let (_, closed) = l.reopen_closed().unwrap();
        assert_eq!(closed.url, "https://a");
        assert_eq!(closed.state, Some(vec![1, 2]));
        assert!(l.reopen_closed().is_none());
    }

    #[test]
    fn number_and_relative_selection() {
        let mut l = TabList::new();
        let ids: Vec<_> = (0..4)
            .map(|_| l.open(Owner::Human, None, Placement::End, false))
            .collect();
        assert_eq!(l.select_number(2), Some(ids[1]));
        assert_eq!(l.select_number(9), Some(ids[3]));
        assert_eq!(l.select_relative(1), Some(ids[0]));
        assert_eq!(l.select_relative(-1), Some(ids[3]));
        assert_eq!(l.select_number(0), None);
    }

    #[derive(Debug, Clone)]
    enum Op {
        Open {
            agent: bool,
            opener: usize,
            after: bool,
            activate: bool,
        },
        Close(usize),
        Select(usize),
        Relative(i8),
        Reopen,
        Move(usize, usize),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            (any::<bool>(), 0usize..8, any::<bool>(), any::<bool>()).prop_map(
                |(agent, opener, after, activate)| Op::Open {
                    agent,
                    opener,
                    after,
                    activate
                }
            ),
            (0usize..8).prop_map(Op::Close),
            (0usize..8).prop_map(Op::Select),
            any::<i8>().prop_map(Op::Relative),
            Just(Op::Reopen),
            (0usize..8, 0usize..8).prop_map(|(a, b)| Op::Move(a, b)),
        ]
    }

    proptest! {
        #[test]
        fn invariants_hold_for_any_sequence(ops in proptest::collection::vec(op(), 0..200)) {
            let mut l = TabList::new();
            for o in ops {
                let pick = |l: &TabList, i: usize| l.tabs().get(i % l.len().max(1)).map(|t| t.id);
                match o {
                    Op::Open { agent, opener, after, activate } => {
                        let owner = if agent { Owner::Agent("a".into()) } else { Owner::Human };
                        let op = if after { pick(&l, opener) } else { None };
                        l.open(owner, op, if after { Placement::AfterOpener } else { Placement::End }, activate);
                    }
                    Op::Close(i) => { if let Some(id) = pick(&l, i) { l.close(id, None); } }
                    Op::Select(i) => { if let Some(id) = pick(&l, i) { l.select(id); } }
                    Op::Relative(d) => { l.select_relative(d as isize); }
                    Op::Reopen => { l.reopen_closed(); }
                    Op::Move(i, to) => { if let Some(id) = pick(&l, i) { l.move_tab(id, to); } }
                }
                prop_assert!(l.check_invariants().is_ok(), "{:?}", l.check_invariants());
            }
        }
    }
}
