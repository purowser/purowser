//! Tab sleep policy: a pure function from tab facts + memory pressure to the tabs to put to sleep.
//! Sleeping (suspending) a tab releases its web view (its WebContent process exits within ~100 ms)
//! and keeps its `interactionState`, so it comes back with its history but not its page state (a video's position,
//! a half-filled form).
//!
//! Agents' tabs sleep once their agent hasn't called on them for a while (`sleep_after`). The user's tabs never
//! sleep on a timer, and never just for being many. When Purowser's pages use more memory than their budget, or
//! macOS warns, agents' tabs go first and the user is offered to put the tabs they haven't used for a while to
//! sleep (the memory saver; once they choose "always", it does so without asking). Only when macOS reports
//! critical pressure do the user's tabs sleep without asking: the least harmful first.

use crate::tabs::TabId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pressure {
    Normal,
    /// Purowser's pages use more than their memory budget; the system isn't under pressure (yet).
    High,
    /// The system warns.
    Warn,
    /// The system is about to run out: freeing memory now beats keeping any page's state.
    Critical,
}

/// How long the user must have left a tab alone before the memory saver offers to put it to sleep.
pub const DEFAULT_SAVER_IDLE_SECS: u64 = 30 * 60;

/// How long an agent's tab may sit without a call from its agent before it sleeps, unless the agent says otherwise.
pub const DEFAULT_SLEEP_AFTER_SECS: u64 = 10 * 60;

/// An agent's tab its agent called on within this long is what it is working on: memory pressure short of critical
/// doesn't put it to sleep (it would come back reloaded, its state gone, and cost the task more than it frees), and
/// the memory guard gives it more room while the system isn't critical.
pub const IN_USE_SECS: u64 = 60;
/// One that its agent did something in since it loaded (a list made longer, a form half filled) loses that when it
/// sleeps: it counts as in use this many times as long, and goes after those that were only looked at.
pub const WORKED_IN_TIMES: u64 = 5;
/// An agent with no connection for this long has left, for now: its tabs that never sleep on a timer yield to memory
/// pressure before it is critical (a client that connects per call comes back well within it).
pub const AGENT_GONE_SECS: u64 = 300;

/// What the policy needs to know about one tab.
#[derive(Debug, Clone)]
pub struct TabFacts {
    pub id: TabId,
    /// Visible to the user: the active tab of its window.
    pub active: bool,
    /// Has a web view (not already asleep, not the new tab page).
    pub live: bool,
    /// The user's tab: seconds since it was last selected. An agent's tab: seconds since its agent's last call on it.
    pub idle_secs: u64,
    /// Never sleeps while busy: loading, playing media, capturing camera / microphone / screen, showing or waiting
    /// on a dialog, a pending challenge, recording or observing, taken over by the user, or the opener of a live
    /// popup (sleeping would break `window.opener`).
    pub busy: bool,
    /// An agent's tab.
    pub agent: bool,
    /// An agent's tab: it sleeps after this many idle seconds; `None` never on a timer (it still yields to memory
    /// pressure, with the user's tabs). Ignored for the user's tabs.
    pub sleep_after: Option<u64>,
    /// Memory its page uses (bytes; 0 unknown): the heavier of two equally idle tabs sleeps first.
    pub footprint: u64,
    /// Sleeping would lose something reloading doesn't bring back (a paused video's position): such tabs go last.
    /// (Typed, unsent form input counts as `busy` for the user's tabs: it never goes.)
    pub loses_state: bool,
    /// An agent's tab: something was done in it since its document came. Loaded again, it is as it was before that.
    pub worked_in: bool,
    /// An agent's tab: seconds since its agent's last connection closed, while it has none (`None` while connected,
    /// and for the user's tabs).
    pub agent_gone_secs: Option<u64>,
}

/// Why a tab was put to sleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// An agent's tab its agent left alone for `sleep_after`.
    Idle,
    /// The system reported memory pressure.
    Memory,
    /// More live agents' tabs than `Policy::max_live`.
    LiveCap,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Idle => "idle",
            Reason::Memory => "memory",
            Reason::LiveCap => "live_cap",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Policy {
    /// Upper bound on agents' live tabs; over it, the least recently used of those with a timer sleep. The user's
    /// tabs don't count: they sleep only for memory.
    pub max_live: usize,
    /// The user chose "always": the memory saver puts the user's idle tabs to sleep without asking.
    pub saver_auto: bool,
    /// The user's tabs left alone at least this long are the memory saver's candidates.
    pub saver_idle_secs: u64,
    /// An agent's tab called on within this long is in use (`IN_USE_SECS`).
    pub in_use_secs: u64,
}

impl Default for Policy {
    fn default() -> Self {
        // Initial value; tuned by measurement (~16 MB+ per live tab).
        Self {
            max_live: 20,
            saver_auto: false,
            saver_idle_secs: DEFAULT_SAVER_IDLE_SECS,
            in_use_secs: IN_USE_SECS,
        }
    }
}

/// Tabs to put to sleep (indexes into `tabs`) and why. Active and busy tabs are never chosen.
///
/// - Normal: agents' tabs idle at least their `sleep_after`; nothing else.
/// - High (over budget) and Warn: every eligible agent tab with a timer that its agent isn't working on (idle at
///   least `IN_USE_SECS`, `WORKED_IN_TIMES` as long where it did something), and those without one whose agent has had
///   no connection for `AGENT_GONE_SECS`; with the saver on "always", also the user's tabs it offers (`saver_offer`).
///   Otherwise the user's tabs are only offered, never taken.
/// - Critical: every eligible tab: agents' first (those worked in last), then the user's, the least harmful first (see
///   `saver_offer`).
/// - Above `max_live` live agents' tabs, those with a timer go too, in the same order: left alone and only looked at,
///   left alone, in use; of each the least recently used first. The cap never takes the user's tabs: only memory does.
pub fn select(tabs: &[TabFacts], pressure: Pressure, policy: &Policy) -> Vec<(usize, Reason)> {
    let eligible = |t: &TabFacts| t.live && !t.active && !t.busy;
    let timed = |t: &TabFacts| t.agent && t.sleep_after.is_some();
    // First to go: agents' tabs that sleep on a timer. Then agents' tabs that never do. Last: the user's.
    let mut first: Vec<usize> = (0..tabs.len())
        .filter(|&i| eligible(&tabs[i]) && timed(&tabs[i]))
        .collect();
    let mut untimed: Vec<usize> = (0..tabs.len())
        .filter(|&i| eligible(&tabs[i]) && tabs[i].agent && tabs[i].sleep_after.is_none())
        .collect();
    // Of each, what an agent is working on goes last, and before that what it did something in.
    let rank = |t: &TabFacts| match t.idle_secs < policy.in_use_secs {
        true => 2,
        false => u8::from(t.worked_in),
    };
    for agents in [&mut first, &mut untimed] {
        agents.sort_by(|&a, &b| {
            (rank(&tabs[a]).cmp(&rank(&tabs[b]))).then_with(|| by_idle(tabs, a, b))
        });
    }
    let in_use = |t: &TabFacts| {
        let times = if t.worked_in { WORKED_IN_TIMES } else { 1 };
        t.idle_secs < policy.in_use_secs * times
    };

    let mut chosen: Vec<(usize, Reason)> = first
        .iter()
        .filter(|&&i| tabs[i].sleep_after.is_some_and(|s| tabs[i].idle_secs >= s))
        .map(|&i| (i, Reason::Idle))
        .collect();
    let taken = |chosen: &Vec<(usize, Reason)>, i: usize| chosen.iter().any(|(c, _)| *c == i);
    match pressure {
        Pressure::Normal => {}
        Pressure::High | Pressure::Warn => {
            for &i in &first {
                if !taken(&chosen, i) && !in_use(&tabs[i]) {
                    chosen.push((i, Reason::Memory));
                }
            }
            for &i in &untimed {
                if !in_use(&tabs[i])
                    && tabs[i]
                        .agent_gone_secs
                        .is_some_and(|g| g >= AGENT_GONE_SECS)
                {
                    chosen.push((i, Reason::Memory));
                }
            }
            if policy.saver_auto {
                chosen.extend(
                    saver_offer(tabs, pressure, policy)
                        .into_iter()
                        .map(|i| (i, Reason::Memory)),
                );
            }
        }
        Pressure::Critical => {
            let users = least_harmful_first(
                tabs,
                (0..tabs.len()).filter(|&i| eligible(&tabs[i]) && !tabs[i].agent),
            );
            for i in first.iter().chain(&untimed).copied().chain(users) {
                if !taken(&chosen, i) {
                    chosen.push((i, Reason::Memory));
                }
            }
        }
    }
    let live_agents = tabs.iter().filter(|t| t.live && t.agent).count();
    let agents_chosen = chosen.iter().filter(|(i, _)| tabs[*i].agent).count();
    let mut over = live_agents
        .saturating_sub(agents_chosen)
        .saturating_sub(policy.max_live);
    for &i in &first {
        if over == 0 {
            break;
        }
        if !taken(&chosen, i) {
            chosen.push((i, Reason::LiveCap));
            over -= 1;
        }
    }
    chosen
}

/// The user's tabs the memory saver puts to sleep, or offers to (indexes, in order), under `High` or `Warn`: those
/// left alone at least `saver_idle_secs` (never the shown one, a busy one), the least harmful first: tabs that lose
/// nothing on reload before those that would (a paused video's position), then the heaviest and longest unused.
pub fn saver_offer(tabs: &[TabFacts], pressure: Pressure, policy: &Policy) -> Vec<usize> {
    if !matches!(pressure, Pressure::High | Pressure::Warn) {
        return Vec::new();
    }
    least_harmful_first(
        tabs,
        (0..tabs.len()).filter(|&i| {
            let t = &tabs[i];
            t.live && !t.active && !t.busy && !t.agent && t.idle_secs >= policy.saver_idle_secs
        }),
    )
}

fn by_idle(tabs: &[TabFacts], a: usize, b: usize) -> std::cmp::Ordering {
    tabs[b]
        .idle_secs
        .cmp(&tabs[a].idle_secs)
        .then(tabs[a].id.cmp(&tabs[b].id))
}

fn least_harmful_first(tabs: &[TabFacts], candidates: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut v: Vec<usize> = candidates.collect();
    // Memory freed × time unused: a heavy tab left for an hour before a light one left for two.
    let weight = |t: &TabFacts| (t.footprint.max(1) as u128) * (t.idle_secs as u128 + 1);
    v.sort_by(|&a, &b| {
        tabs[a]
            .loses_state
            .cmp(&tabs[b].loses_state)
            .then(weight(&tabs[b]).cmp(&weight(&tabs[a])))
            .then(by_idle(tabs, a, b))
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn user(id: u64, idle: u64) -> TabFacts {
        TabFacts {
            id: TabId(id),
            active: false,
            live: true,
            idle_secs: idle,
            busy: false,
            agent: false,
            sleep_after: None,
            footprint: 0,
            loses_state: false,
            worked_in: false,
            agent_gone_secs: None,
        }
    }

    fn agent(id: u64, idle: u64, sleep_after: Option<u64>) -> TabFacts {
        TabFacts {
            agent: true,
            sleep_after,
            ..user(id, idle)
        }
    }

    fn ids(tabs: &[TabFacts], chosen: &[(usize, Reason)]) -> Vec<TabId> {
        chosen.iter().map(|(i, _)| tabs[*i].id).collect()
    }

    /// A tab that never sleeps on a timer yields to memory pressure once its agent has been gone a while, not
    /// while it is connected, nor while it is in use, nor right after it left.
    #[test]
    fn an_untimed_tab_of_an_agent_that_left_yields_to_pressure() {
        let gone = |secs| TabFacts {
            agent_gone_secs: secs,
            ..agent(1, 2 * IN_USE_SECS, None)
        };
        let policy = Policy::default();
        for (tab, taken) in [
            (gone(Some(AGENT_GONE_SECS)), true),
            (gone(Some(AGENT_GONE_SECS - 1)), false),
            (gone(None), false),
            (
                TabFacts {
                    idle_secs: 5,
                    ..gone(Some(AGENT_GONE_SECS))
                },
                false,
            ),
        ] {
            let tabs = vec![tab];
            for pressure in [Pressure::High, Pressure::Warn] {
                assert_eq!(
                    !select(&tabs, pressure, &policy).is_empty(),
                    taken,
                    "{:?}",
                    tabs[0]
                );
            }
            assert!(select(&tabs, Pressure::Normal, &policy).is_empty());
        }
    }

    #[test]
    fn a_tab_its_agent_works_on_stays_awake_short_of_critical() {
        let tabs = vec![
            agent(1, 5, Some(600)),
            agent(2, IN_USE_SECS, Some(600)),
            user(3, 100_000),
        ];
        for p in [Pressure::High, Pressure::Warn] {
            let chosen: Vec<usize> = select(&tabs, p, &Policy::default())
                .iter()
                .map(|(i, _)| *i)
                .collect();
            assert_eq!(chosen, vec![1], "{p:?}");
        }
        let critical: Vec<usize> = select(&tabs, Pressure::Critical, &Policy::default())
            .iter()
            .map(|(i, _)| *i)
            .collect();
        assert!(
            critical.contains(&0) && critical.contains(&1),
            "{critical:?}"
        );
    }

    /// What was done in a tab since it loaded is gone once it slept: such a tab is left alone longer, and is the last of
    /// the agents' to go. Its own timer counts as ever.
    #[test]
    fn a_tab_its_agent_did_something_in_goes_later_and_last() {
        let worked = |id, idle| TabFacts {
            worked_in: true,
            ..agent(id, idle, Some(600))
        };
        let long = IN_USE_SECS * WORKED_IN_TIMES;
        let tabs = vec![
            worked(1, long),
            worked(2, long - 1),
            agent(3, IN_USE_SECS, Some(600)),
            user(4, 100_000),
        ];
        let policy = Policy::default();
        for p in [Pressure::High, Pressure::Warn] {
            assert_eq!(
                ids(&tabs, &select(&tabs, p, &policy)),
                [TabId(3), TabId(1)],
                "{p:?}"
            );
        }
        let all = [TabId(3), TabId(1), TabId(2), TabId(4)];
        assert_eq!(ids(&tabs, &select(&tabs, Pressure::Critical, &policy)), all);
        let tabs = [worked(1, 599), worked(2, 600)];
        assert_eq!(
            ids(&tabs, &select(&tabs, Pressure::Normal, &policy)),
            [TabId(2)]
        );
        // Too many live tabs: one only looked at makes room, though it was looked at later; not one in use.
        let policy = Policy {
            max_live: 1,
            ..policy
        };
        for (looked_at, goes) in [(70, TabId(2)), (5, TabId(1))] {
            let tabs = [worked(1, 90), agent(2, looked_at, Some(600))];
            let chosen = select(&tabs, Pressure::Normal, &policy);
            assert_eq!(ids(&tabs, &chosen), [goes], "{looked_at}");
        }
    }

    #[test]
    fn user_tabs_never_sleep_on_a_timer() {
        let mut tabs = vec![user(1, 0), user(2, 100_000), user(3, 30)];
        tabs[0].active = true;
        assert!(select(&tabs, Pressure::Normal, &Policy::default()).is_empty());
    }

    #[test]
    fn agent_tabs_sleep_after_their_idle_time() {
        let tabs = vec![
            agent(1, 700, Some(600)),
            agent(2, 30, Some(600)),
            agent(3, 100_000, None),
            agent(4, 5, Some(5)),
        ];
        let chosen = select(&tabs, Pressure::Normal, &Policy::default());
        assert_eq!(ids(&tabs, &chosen), vec![TabId(1), TabId(4)]);
        assert!(chosen.iter().all(|(_, r)| *r == Reason::Idle));
    }

    #[test]
    fn pressure_takes_agent_tabs_and_only_offers_the_users() {
        let tabs = vec![
            user(1, 9000),
            user(2, 8000),
            // Left alone past `IN_USE_SECS`: not what their agents are working on.
            agent(3, 100, Some(600)),
            agent(4, 200, Some(600)),
        ];
        for pressure in [Pressure::High, Pressure::Warn] {
            let chosen = select(&tabs, pressure, &Policy::default());
            assert_eq!(ids(&tabs, &chosen), vec![TabId(4), TabId(3)]);
            // The user's idle tabs are offered, never taken without "always".
            assert_eq!(saver_offer(&tabs, pressure, &Policy::default()), vec![0, 1]);
        }
        assert!(saver_offer(&tabs, Pressure::Normal, &Policy::default()).is_empty());
        assert!(saver_offer(&tabs, Pressure::Critical, &Policy::default()).is_empty());
        let chosen = select(&tabs, Pressure::Critical, &Policy::default());
        assert_eq!(
            ids(&tabs, &chosen),
            vec![TabId(4), TabId(3), TabId(1), TabId(2)]
        );
    }

    #[test]
    fn saver_on_always_takes_the_idle_users_tabs() {
        let mut tabs = vec![user(1, 100), user(2, 4000), user(3, 2000), user(4, 9000)];
        tabs[3].active = true;
        let policy = Policy {
            saver_auto: true,
            ..Policy::default()
        };
        assert!(select(&tabs, Pressure::Normal, &policy).is_empty());
        // Left alone 30 minutes or more; the shown tab never.
        let chosen = select(&tabs, Pressure::High, &policy);
        assert_eq!(ids(&tabs, &chosen), vec![TabId(2), TabId(3)]);
    }

    #[test]
    fn least_harmful_first() {
        let mut tabs = vec![user(1, 3600), user(2, 3600), user(3, 3600), user(4, 7200)];
        tabs[0].footprint = 100 << 20;
        tabs[1].footprint = 400 << 20;
        tabs[2].footprint = 900 << 20;
        tabs[2].loses_state = true; // a paused video: the heaviest still goes last
        tabs[3].footprint = 100 << 20;
        let offer = saver_offer(&tabs, Pressure::Warn, &Policy::default());
        assert_eq!(offer, vec![1, 3, 0, 2]);
        let chosen = select(&tabs, Pressure::Critical, &Policy::default());
        assert_eq!(
            chosen.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
            vec![1, 3, 0, 2]
        );
    }

    #[test]
    fn busy_active_and_asleep_tabs_are_kept() {
        let mut tabs = vec![
            user(1, 999),
            user(2, 999),
            user(3, 999),
            agent(4, 999, Some(1)),
            agent(5, 999, Some(1)),
        ];
        tabs[0].active = true;
        tabs[1].busy = true;
        tabs[2].live = false;
        tabs[3].active = true;
        tabs[4].busy = true;
        assert!(select(&tabs, Pressure::Critical, &Policy::default()).is_empty());
    }

    #[test]
    fn live_cap_takes_only_agents_tabs() {
        // Many user tabs: no cap.
        let tabs: Vec<_> = (1..=30).map(|i| user(i, i)).collect();
        assert!(
            select(
                &tabs,
                Pressure::Normal,
                &Policy {
                    max_live: 3,
                    ..Policy::default()
                }
            )
            .is_empty()
        );
        // Agents' tabs over the cap: the least recently used of those with a timer.
        let mut tabs: Vec<_> = (1..=5).map(|i| agent(i, i, Some(600))).collect();
        tabs.push(agent(6, 99, None));
        tabs.push(user(7, 999));
        let chosen = select(
            &tabs,
            Pressure::Normal,
            &Policy {
                max_live: 3,
                ..Policy::default()
            },
        );
        assert_eq!(ids(&tabs, &chosen), vec![TabId(5), TabId(4), TabId(3)]);
        assert!(chosen.iter().all(|(_, r)| *r == Reason::LiveCap));
    }

    proptest! {
        #[test]
        fn never_selects_active_busy_or_dead(
            facts in proptest::collection::vec(
                (any::<bool>(), any::<bool>(), 0u64..2000, any::<bool>(), any::<bool>(), proptest::option::of(0u64..1000)),
                0..40,
            ),
            p in 0u8..4,
            max_live in 1usize..10,
            saver_auto in any::<bool>(),
        ) {
            let tabs: Vec<_> = facts.iter().enumerate().map(|(i, &(active, live, idle, busy, agent, sleep_after))| TabFacts {
                id: TabId(i as u64), active, live, idle_secs: idle, busy, agent, sleep_after,
                footprint: (i as u64 * 7919) % 1000, loses_state: i % 3 == 0, worked_in: i % 2 == 0, agent_gone_secs: None,
            }).collect();
            let pressure = [Pressure::Normal, Pressure::High, Pressure::Warn, Pressure::Critical][p as usize];
            let policy = Policy { max_live, saver_auto, saver_idle_secs: 600, in_use_secs: IN_USE_SECS };
            let chosen = select(&tabs, pressure, &policy);
            for (i, reason) in &chosen {
                let t = &tabs[*i];
                prop_assert!(t.live && !t.active && !t.busy);
                // The user's tabs: only for memory, and short of critical only with the saver on "always", idle long.
                if !t.agent {
                    prop_assert!(pressure == Pressure::Critical || (pressure != Pressure::Normal && saver_auto && t.idle_secs >= 600));
                }
                if *reason == Reason::LiveCap {
                    prop_assert!(t.agent && t.sleep_after.is_some());
                }
            }
            let mut dedup: Vec<usize> = chosen.iter().map(|(i, _)| *i).collect();
            dedup.sort();
            dedup.dedup();
            prop_assert_eq!(dedup.len(), chosen.len());
        }
    }
}
