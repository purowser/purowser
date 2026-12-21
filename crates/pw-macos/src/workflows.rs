//! Learned workflows storage: one JSON file per profile, written atomically. Each workflow belongs to the
//! agent that saved it (D-37); nothing here is shown to another agent. Saving a name again adds a version; the last
//! few are kept, so a version that keeps diverging can be set aside. Runs on control connection threads.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use pw_protocol::workflow::{Workflow, WorkflowSpec};
use serde::{Deserialize, Serialize};

const FILE: &str = "agent-workflows.json";
/// Distinct names per agent; beyond this `workflow.save` is refused.
pub const MAX_PER_AGENT: usize = 200;
/// Versions kept per name.
const VERSIONS: usize = 5;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Stored {
    /// (agent, workflow), oldest version first.
    workflows: Vec<(String, Workflow)>,
}

struct Store {
    path: PathBuf,
    data: Stored,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// Runs in progress (paused, diverged or running), kept on disk so a restart can't make a side effect run twice.
/// Variables aren't kept: the caller holds them in the run's state.
const RUNS_FILE: &str = "workflow-runs.json";
/// Records older than this are forgotten.
const RUN_MAX_AGE_MS: u64 = 7 * 24 * 3600 * 1000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunRecord {
    pub agent: String,
    pub run: String,
    pub workflow: String,
    pub version: u32,
    /// The first step a resume may start from: steps before it ran (or may have).
    pub next_step: usize,
    /// Side-effect steps marked before they were done: they never run again.
    pub side_effects: Vec<usize>,
    /// Those of them seen to finish; the others' outcome is unknown after a crash.
    #[serde(default)]
    pub confirmed: Vec<usize>,
    /// Time spent running, without the pauses between calls.
    #[serde(default)]
    pub active_ms: u64,
    /// A step is running now. Still set when the browser starts: the run ended with it (`crashed`).
    pub running: bool,
    pub crashed: bool,
    pub updated: u64,
}

static RUNS: Mutex<Option<(PathBuf, Vec<RunRecord>)>> = Mutex::new(None);

/// Loads the profile's workflows (a damaged file starts empty and is kept aside).
pub fn open(profile: &Path) {
    let path = profile.join(FILE);
    let data = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            eprintln!("purowser: agent workflows unreadable ({e}); starting empty");
            let _ = std::fs::rename(&path, profile.join(format!("{FILE}.damaged")));
            Stored::default()
        }),
        Err(_) => Stored::default(),
    };
    *STORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Store { path, data });
    let runs_path = profile.join(RUNS_FILE);
    let now = now_ms();
    // A damaged file is set aside and said so, never read as "no runs" in silence. Losing it fails closed: a run
    // without its record can't be resumed (its side effects can't run again from here).
    let runs: Vec<RunRecord> = match std::fs::read(&runs_path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            crate::log::log(format!(
                "workflow runs unreadable ({e}): set aside as {RUNS_FILE}.damaged; paused runs can't be resumed"
            ));
            let _ = std::fs::rename(&runs_path, profile.join(format!("{RUNS_FILE}.damaged")));
            vec![]
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => {
            crate::log::log(format!("workflow runs can't be read ({e}): paused runs can't be resumed"));
            vec![]
        }
    };
    let runs = runs
        .into_iter()
        .filter(|r: &RunRecord| now.saturating_sub(r.updated) < RUN_MAX_AGE_MS)
        .map(|mut r| {
            if r.running {
                r.running = false;
                r.crashed = true;
            }
            r
        })
        .collect();
    *RUNS.lock().unwrap_or_else(|e| e.into_inner()) = Some((runs_path, runs));
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `agent`'s run `run`, if it is in progress.
pub fn run_record(agent: &str, run: &str) -> Option<RunRecord> {
    let guard = RUNS.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()?
        .1
        .iter()
        .find(|r| r.agent == agent && r.run == run)
        .cloned()
}

/// Changes (or starts) a run's record with `f` and writes the records out before returning: what it says holds
/// after a crash. `None` from `f` ends the run (finished).
pub fn update_run(
    agent: &str,
    run: &str,
    f: impl FnOnce(Option<RunRecord>) -> Option<RunRecord>,
) -> std::io::Result<()> {
    try_update_run(agent, run, |r| Ok(f(r))).map_err(|e| match e {
        RunUpdateError::Io(e) => e,
        RunUpdateError::Refused(m) => std::io::Error::other(m),
    })
}

pub enum RunUpdateError {
    Io(std::io::Error),
    /// `f` refused the change (the run is running, or past that step): nothing changed.
    Refused(String),
}

/// Changes a run's record as one step: `f` sees the record and returns the new one (or refuses), under the lock
/// every other change of runs takes, so two connections can't both claim the same run. Memory changes only once
/// the file is on disk (fsynced): a failed write changes nothing.
pub fn try_update_run(
    agent: &str,
    run: &str,
    f: impl FnOnce(Option<RunRecord>) -> Result<Option<RunRecord>, String>,
) -> Result<(), RunUpdateError> {
    let mut guard = RUNS.lock().unwrap_or_else(|e| e.into_inner());
    let Some((path, runs)) = guard.as_mut() else {
        return Ok(());
    };
    let mut next = runs.clone();
    let at = next.iter().position(|r| r.agent == agent && r.run == run);
    let old = at.map(|i| next.remove(i));
    if let Some(mut r) = f(old).map_err(RunUpdateError::Refused)? {
        r.updated = now_ms();
        next.push(r);
    }
    if next.len() > 1_000 {
        let drop = next.len() - 1_000;
        next.drain(..drop);
    }
    // Fsynced: a side effect is marked here before it is done, so the mark must survive a power loss too.
    let bytes = serde_json::to_vec_pretty(&next)
        .map_err(|e| RunUpdateError::Io(std::io::Error::other(e)))?;
    write_durably(path, &bytes).map_err(RunUpdateError::Io)?;
    *runs = next;
    Ok(())
}

/// Writes the store durably (fsynced, then renamed into place).
fn save(store: &Store) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(&store.data).map_err(std::io::Error::other)?;
    write_durably(&store.path, &bytes)
}

fn write_durably(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    pw_core::session::write_file(path, bytes, false)
}

/// Applies `f` to a copy of the store and keeps it only once it is on disk: a failed save changes nothing.
fn transact<T>(
    f: impl FnOnce(&mut Stored) -> Result<T, WorkflowError>,
) -> Result<T, WorkflowError> {
    with(|s| {
        let mut next = s.data.clone();
        let out = f(&mut next)?;
        let staged = Store {
            path: s.path.clone(),
            data: next,
        };
        save(&staged).map_err(WorkflowError::Io)?;
        s.data = staged.data;
        Ok(out)
    })
    .unwrap_or(Err(WorkflowError::NotFound))
}

pub enum WorkflowError {
    NotFound,
    Full,
    Io(std::io::Error),
}

fn with<R>(f: impl FnOnce(&mut Store) -> R) -> Option<R> {
    let mut guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_mut().map(f)
}

/// The newest version of each of `agent`'s workflows, optionally only those whose scope covers `url`.
/// Every agent's workflows that apply at `url` (the newest version of each), for the site panel: `(agent, it)`.
pub fn for_site(url: &str) -> Vec<(String, Workflow)> {
    with(|s| {
        let mut out: Vec<(String, Workflow)> = vec![];
        for (a, w) in &s.data.workflows {
            if !pw_protocol::notes::scope_matches(&w.spec.scope, url) {
                continue;
            }
            match out
                .iter_mut()
                .find(|(oa, o)| oa == a && o.spec.name == w.spec.name)
            {
                Some((_, o)) if o.version < w.version => *o = w.clone(),
                Some(_) => {}
                None => out.push((a.clone(), w.clone())),
            }
        }
        out
    })
    .unwrap_or_default()
}

/// Every agent's workflows, the newest version of each: `(agent, it)` (the workflows page).
pub fn all() -> Vec<(String, Workflow)> {
    with(|s| {
        let mut out: Vec<(String, Workflow)> = vec![];
        for (a, w) in &s.data.workflows {
            match out
                .iter_mut()
                .find(|(oa, o)| oa == a && o.spec.name == w.spec.name)
            {
                Some((_, o)) if o.version < w.version => *o = w.clone(),
                Some(_) => {}
                None => out.push((a.clone(), w.clone())),
            }
        }
        out
    })
    .unwrap_or_default()
}

/// Finished runs of `agent`'s `name`, its kept versions' together (a version learned again starts its own count).
pub fn runs_of(agent: &str, name: &str) -> u32 {
    with(|s| {
        s.data
            .workflows
            .iter()
            .filter(|(a, w)| a == agent && w.spec.name == name)
            .map(|(_, w)| w.runs)
            .sum()
    })
    .unwrap_or_default()
}

pub fn list(agent: &str, url: Option<&str>) -> Vec<Workflow> {
    with(|s| {
        let mut out: Vec<Workflow> = vec![];
        for (a, w) in &s.data.workflows {
            if a != agent
                || url.is_some_and(|u| !pw_protocol::notes::scope_matches(&w.spec.scope, u))
            {
                continue;
            }
            match out.iter_mut().find(|o| o.spec.name == w.spec.name) {
                Some(o) if o.version < w.version => *o = w.clone(),
                Some(_) => {}
                None => out.push(w.clone()),
            }
        }
        out
    })
    .unwrap_or_default()
}

/// The newest version of `agent`'s workflow `name`.
pub fn get(agent: &str, name: &str) -> Option<Workflow> {
    list(agent, None).into_iter().find(|w| w.spec.name == name)
}

pub fn add(
    agent: &str,
    spec: WorkflowSpec,
    learn_ms: Option<u64>,
) -> Result<Workflow, WorkflowError> {
    transact(|d| {
        let mine = |a: &str, n: &str| a == agent && n == spec.name;
        let latest = d
            .workflows
            .iter()
            .filter(|(a, w)| mine(a, &w.spec.name))
            .map(|(_, w)| w.version)
            .max();
        if latest.is_none() {
            let mut names: Vec<&str> = d
                .workflows
                .iter()
                .filter(|(a, _)| a == agent)
                .map(|(_, w)| w.spec.name.as_str())
                .collect();
            names.sort_unstable();
            names.dedup();
            if names.len() >= MAX_PER_AGENT {
                return Err(WorkflowError::Full);
            }
        }
        let w = Workflow {
            spec: spec.clone(),
            version: latest.unwrap_or(0) + 1,
            created: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
            runs: 0,
            divergences: 0,
            streak: 0,
            learn_ms,
            saved_ms: 0,
        };
        d.workflows.push((agent.to_owned(), w.clone()));
        // Keep the newest few versions of this name.
        let versions = d
            .workflows
            .iter()
            .filter(|(a, x)| mine(a, &x.spec.name))
            .count();
        let mut drop = versions.saturating_sub(VERSIONS);
        d.workflows.retain(|(a, x)| {
            if drop > 0 && mine(a, &x.spec.name) {
                drop -= 1;
                false
            } else {
                true
            }
        });
        Ok(w)
    })
}

pub fn delete(agent: &str, name: &str) -> Result<(), WorkflowError> {
    transact(|d| {
        let before = d.workflows.len();
        d.workflows
            .retain(|(a, w)| !(a == agent && w.spec.name == name));
        if d.workflows.len() == before {
            return Err(WorkflowError::NotFound);
        }
        Ok(())
    })
}

/// Counts a finished run of `name` version `version` (diverged or not).
/// `run_ms`: the run's own time (pauses for answers left out), for the time it saved.
pub fn record_run(agent: &str, name: &str, version: u32, diverged: bool, run_ms: u64) {
    // Statistics only: a failed save is logged, and memory and disk stay the same.
    let saved = transact(|d| {
        if let Some((_, w)) = d
            .workflows
            .iter_mut()
            .find(|(a, w)| a == agent && w.spec.name == name && w.version == version)
        {
            w.runs += 1;
            if !diverged && let Some(learn) = w.learn_ms {
                w.saved_ms += learn.saturating_sub(run_ms);
            }
            if diverged {
                w.divergences += 1;
                w.streak += 1;
            } else {
                w.streak = 0;
            }
        }
        Ok(())
    });
    if let Err(WorkflowError::Io(e)) = saved {
        eprintln!("purowser: saving workflow statistics failed: {e}");
    }
}

/// The version new runs of `name` use: the newest that isn't set aside (or the newest, if all are).
pub fn in_use(agent: &str, name: &str) -> Option<Workflow> {
    with(|s| {
        let mut all: Vec<&Workflow> = s
            .data
            .workflows
            .iter()
            .filter(|(a, w)| a == agent && w.spec.name == name)
            .map(|(_, w)| w)
            .collect();
        all.sort_by_key(|w| std::cmp::Reverse(w.version));
        all.iter()
            .find(|w| !w.set_aside())
            .or(all.first())
            .map(|w| (*w).clone())
    })
    .flatten()
}

/// A specific version (a paused run resumes the version it started with).
pub fn get_version(agent: &str, name: &str, version: u32) -> Option<Workflow> {
    with(|s| {
        s.data
            .workflows
            .iter()
            .find(|(a, w)| a == agent && w.spec.name == name && w.version == version)
            .map(|(_, w)| w.clone())
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_run_write_changes_nothing() {
        // A file in a directory that doesn't exist: every write fails.
        let path = std::env::temp_dir()
            .join("pw-no-such-dir-7f3a")
            .join("workflow-runs.json");
        *RUNS.lock().unwrap() = Some((path, vec![]));
        let r = try_update_run("a", "r1", |_| {
            Ok(Some(RunRecord {
                agent: "a".into(),
                run: "r1".into(),
                ..Default::default()
            }))
        });
        assert!(matches!(r, Err(RunUpdateError::Io(_))));
        assert!(run_record("a", "r1").is_none(), "memory ahead of the disk");
        // A refusal changes nothing either.
        let r = try_update_run("a", "r1", |_| Err("no".into()));
        assert!(matches!(r, Err(RunUpdateError::Refused(_))));
        *RUNS.lock().unwrap() = None;
    }
}
