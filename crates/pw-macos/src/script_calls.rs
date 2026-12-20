//! A script's parallel calls share a bounded set of threads (they had one each, without limit). A rendezvous
//! channel keeps a burst of requests in the worker pipe until a thread can take them, without a queue of parsed
//! JSON. The bounds sit above what a script runs at once in practice (a page's calls and navigations take turns
//! anyway), so a script runs as before; only a runaway burst waits.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::thread::JoinHandle;

use pw_protocol::{ErrorKind, RpcError};

const PER_SCRIPT: usize = 32;
const PER_AGENT: usize = 64;
const PER_HOST: usize = 256;

static WORKERS: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(Default::default);

struct Slot(String);

impl Slot {
    fn take(agent: &str) -> Option<Self> {
        let mut used = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
        if used.values().sum::<usize>() >= PER_HOST
            || used.get(agent).copied().unwrap_or(0) >= PER_AGENT
        {
            return None;
        }
        *used.entry(agent.to_owned()).or_default() += 1;
        Some(Self(agent.to_owned()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut used = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = used.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                used.remove(&self.0);
            }
        }
    }
}

type Job = Box<dyn FnOnce() + Send>;

pub(super) struct Calls {
    tx: Option<mpsc::SyncSender<Job>>,
    rx: Arc<Mutex<mpsc::Receiver<Job>>>,
    workers: Vec<JoinHandle<()>>,
}

impl Calls {
    pub(super) fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel(0);
        Self {
            tx: Some(tx),
            rx: Arc::new(Mutex::new(rx)),
            workers: Vec::new(),
        }
    }

    pub(super) fn submit(
        &mut self,
        agent: &str,
        job: impl FnOnce() + Send + 'static,
    ) -> Result<(), RpcError> {
        let tx = self.tx.as_ref().expect("active pool");
        let job = match tx.try_send(Box::new(job)) {
            Ok(()) => return Ok(()),
            Err(mpsc::TrySendError::Full(job)) => job,
            Err(mpsc::TrySendError::Disconnected(_)) => return Err(stopped()),
        };
        if self.workers.len() < PER_SCRIPT
            && let Some(slot) = Slot::take(agent)
        {
            let rx = self.rx.clone();
            let worker = std::thread::Builder::new()
                .name("pw-script-call".into())
                .spawn(move || {
                    let _slot = slot;
                    loop {
                        let next = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                        let Ok(job) = next else { break };
                        job();
                    }
                })
                .map_err(|e| RpcError::new(ErrorKind::EngineCrashed, e.to_string()))?;
            self.workers.push(worker);
        }
        if self.workers.is_empty() {
            return Err(RpcError::new(
                ErrorKind::LimitExceeded,
                "too many scripts running calls at once",
            ));
        }
        tx.send(job).map_err(|_| stopped())
    }
}

fn stopped() -> RpcError {
    RpcError::new(
        ErrorKind::EngineCrashed,
        "the script's call workers stopped",
    )
}

impl Drop for Calls {
    fn drop(&mut self) {
        self.tx.take();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_reuses_workers_and_returns_slots_when_drained() {
        let agent = "burst";
        let barrier = Arc::new(std::sync::Barrier::new(PER_SCRIPT + 1));
        let mut pool = Calls::new();
        for _ in 0..PER_SCRIPT {
            let ready = barrier.clone();
            pool.submit(agent, move || {
                ready.wait();
            })
            .unwrap();
        }
        barrier.wait();
        let (tx, rx) = mpsc::channel();
        for _ in 0..100 {
            let done = tx.clone();
            pool.submit(agent, move || done.send(()).unwrap()).unwrap();
        }
        drop(tx);
        assert_eq!(pool.workers.len(), PER_SCRIPT);
        let remaining: Vec<_> = (PER_SCRIPT..PER_AGENT)
            .map(|_| Slot::take(agent).unwrap())
            .collect();
        assert!(Slot::take(agent).is_none());
        drop(pool);
        assert_eq!(rx.iter().count(), 100);
        drop(remaining);
        assert!(!WORKERS.lock().unwrap().contains_key(agent));
    }
}
