//! Memory metrics (M-FOOT, M-PROC) and the main-thread watchdog (M-STALL). Spikes and.
//!
//! Attribution: a WebKit process is ours when the kernel's "responsible" pid is our pid. When the app is
//! launched from a terminal or test runner (not through LaunchServices), our own responsible pid is that
//! launcher, and our WebKit processes inherit it; in that case processes sharing our responsible pid count too.

// Memory sampling is read through test hooks (stress runner) until the debug HUD uses it.
#![cfg_attr(not(feature = "test-hooks"), allow(dead_code))]

use std::ffi::CStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use block2::RcBlock;

use crate::stall as stack;
use objc2_core_foundation::{
    CFRunLoop, CFRunLoopActivity, CFRunLoopObserver, kCFRunLoopCommonModes,
};

unsafe extern "C" {
    fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
    fn mach_timebase_info(info: *mut Timebase) -> libc::c_int;
}

/// `mach_timebase_info_data_t`: nanoseconds per mach time unit, as a fraction.
#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

#[derive(Debug, Clone)]
pub struct Process {
    pub pid: i32,
    /// "WebContent", "Networking", "GPU", …
    pub kind: String,
    pub footprint: u64,
}

#[derive(Debug, Clone)]
pub struct Memory {
    pub ui: u64,
    pub webkit: Vec<Process>,
}

impl Memory {
    pub fn total(&self) -> u64 {
        self.ui + self.webkit.iter().map(|p| p.footprint).sum::<u64>()
    }
}

/// A process's resource use so far (memory now; CPU time and disk bytes since it started).
fn rusage(pid: i32) -> Option<libc::rusage_info_v4> {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let r = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            (&mut info as *mut libc::rusage_info_v4).cast(),
        )
    };
    (r == 0).then_some(info)
}

/// `phys_footprint` (Activity Monitor's "Memory") of a process.
pub fn footprint(pid: i32) -> Option<u64> {
    rusage(pid).map(|i| i.ri_phys_footprint)
}

/// CPU time a process has used so far, user and system.
pub fn cpu_time(pid: i32) -> Option<Duration> {
    rusage(pid).map(|i| cpu_of(&i))
}

fn cpu_of(info: &libc::rusage_info_v4) -> Duration {
    // In mach time units, not nanoseconds: on Apple silicon one unit is 125/3 ns.
    let (numer, denom) = timebase();
    let ticks = u128::from(info.ri_user_time) + u128::from(info.ri_system_time);
    Duration::from_nanos((ticks * u128::from(numer) / u128::from(denom)) as u64)
}

fn timebase() -> (u32, u32) {
    static TIMEBASE: OnceLock<(u32, u32)> = OnceLock::new();
    *TIMEBASE.get_or_init(|| {
        let mut tb = Timebase { numer: 0, denom: 0 };
        let r = unsafe { mach_timebase_info(&mut tb) };
        if r == 0 && tb.numer != 0 && tb.denom != 0 {
            (tb.numer, tb.denom)
        } else {
            (1, 1)
        }
    })
}

/// One of Purowser's processes and what it has used.
pub struct ProcessUse {
    pub pid: i32,
    /// "app" (this one), "pages", "network", "graphics" (WebKit's), "helpers" (another WebKit process, or one this
    /// app started from its own bundle: a script worker).
    pub kind: &'static str,
    /// Its memory now (`phys_footprint`).
    pub memory: u64,
    /// CPU time and disk bytes read and written since it started.
    pub cpu: Duration,
    pub read: u64,
    pub written: u64,
}

/// Every process of Purowser's, in one walk over the Mac's processes (a few ms): this one, the WebKit processes
/// attributed to it (`sample`'s rule), and the helpers run from its own bundle (the agents' bridge, the command line,
/// a script worker; not another browser of the same bundle, which has its own pages).
pub fn processes() -> Vec<ProcessUse> {
    let me = std::process::id() as i32;
    let launcher = unsafe { responsibility_get_pid_responsible_for_pid(me) };
    // The bundle's programs: this one's folder, and this one (another instance of it is another browser).
    let ours = std::env::current_exe()
        .ok()
        .and_then(|e| Some((e.parent()?.to_path_buf(), e)));
    let used = |pid: i32, kind: &'static str| {
        rusage(pid).map(|i| ProcessUse {
            pid,
            kind,
            memory: i.ri_phys_footprint,
            cpu: cpu_of(&i),
            read: i.ri_diskio_bytesread,
            written: i.ri_diskio_byteswritten,
        })
    };
    let mut out: Vec<ProcessUse> = used(me, "app").into_iter().collect();
    for pid in all_pids() {
        if pid == me {
            continue;
        }
        let Some(path) = pid_path(pid) else {
            continue;
        };
        let name = path.rsplit('/').next().unwrap_or_default();
        let kind = if let Some(webkit) = name.strip_prefix("com.apple.WebKit.") {
            let resp = unsafe { responsibility_get_pid_responsible_for_pid(pid) };
            if !(resp == me || (launcher != me && resp == launcher)) {
                continue;
            }
            match webkit {
                "WebContent" => "pages",
                "Networking" => "network",
                "GPU" => "graphics",
                _ => "helpers",
            }
        } else if ours.as_ref().is_some_and(|(dir, exe)| {
            let path = std::path::Path::new(&path);
            path.parent() == Some(dir.as_path()) && path != exe.as_path()
        }) {
            "helpers"
        } else {
            continue;
        };
        out.extend(used(pid, kind));
    }
    out
}

fn all_pids() -> Vec<i32> {
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let mut buf = vec![0 as libc::pid_t; (n.max(0) as usize) * 2 + 64];
    let n = unsafe {
        libc::proc_listallpids(
            buf.as_mut_ptr().cast(),
            (buf.len() * size_of::<libc::pid_t>()) as i32,
        )
    };
    buf.truncate(n.max(0) as usize);
    buf
}

fn pid_path(pid: i32) -> Option<String> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let r = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (r > 0).then(|| {
        unsafe { CStr::from_ptr(buf.as_ptr().cast()) }
            .to_string_lossy()
            .into_owned()
    })
}

/// Samples the UI process and every WebKit process attributed to us. Safe on any thread.
pub fn sample() -> Memory {
    let me = std::process::id() as i32;
    let launcher = unsafe { responsibility_get_pid_responsible_for_pid(me) };
    let webkit = all_pids()
        .into_iter()
        .filter_map(|pid| {
            let path = pid_path(pid)?;
            let name = path.rsplit('/').next()?;
            let kind = name.strip_prefix("com.apple.WebKit.")?;
            let resp = unsafe { responsibility_get_pid_responsible_for_pid(pid) };
            let ours = resp == me || (launcher != me && resp == launcher);
            ours.then(|| Process {
                pid,
                kind: kind.to_string(),
                footprint: footprint(pid).unwrap_or(0),
            })
        })
        .collect();
    Memory {
        ui: footprint(me).unwrap_or(0),
        webkit,
    }
}

/// Main-thread stall counters. A stall is the busy time of one run loop pass.
#[derive(Default)]
pub struct Watchdog {
    epoch: OnceLock<Instant>,
    busy_since_us: AtomicU64,
    pub over_50: AtomicU64,
    pub over_100: AtomicU64,
    pub over_250: AtomicU64,
    pub max_ms: AtomicU64,
    pub iterations: AtomicU64,
    /// Pages let go of (their web views released), and the most in one pass of the run loop.
    pub released: AtomicU64,
    pub released_most: AtomicU64,
    released_pass: AtomicU64,
    released_in_pass: AtomicU64,
}

pub static WATCHDOG: Watchdog = Watchdog {
    epoch: OnceLock::new(),
    busy_since_us: AtomicU64::new(0),
    over_50: AtomicU64::new(0),
    over_100: AtomicU64::new(0),
    over_250: AtomicU64::new(0),
    max_ms: AtomicU64::new(0),
    iterations: AtomicU64::new(0),
    released: AtomicU64::new(0),
    released_most: AtomicU64::new(0),
    released_pass: AtomicU64::new(u64::MAX),
    released_in_pass: AtomicU64::new(0),
};

impl Watchdog {
    fn now_us(&self) -> u64 {
        self.epoch.get_or_init(Instant::now).elapsed().as_micros() as u64 + 1
    }

    /// A page is let go of now (main thread): counted by the pass it happens in. A web view's release asks the
    /// system about its process and waits for the answer, so many in one pass add up to a stall.
    pub fn note_release(&self) {
        let pass = self.iterations.load(Relaxed);
        let n = if self.released_pass.swap(pass, Relaxed) == pass {
            self.released_in_pass.fetch_add(1, Relaxed) + 1
        } else {
            self.released_in_pass.store(1, Relaxed);
            1
        };
        self.released.fetch_add(1, Relaxed);
        self.released_most.fetch_max(n, Relaxed);
    }

    fn record(&self, ms: u64) {
        self.iterations.fetch_add(1, Relaxed);
        if ms > 50 {
            self.over_50.fetch_add(1, Relaxed);
        }
        if ms > 100 {
            self.over_100.fetch_add(1, Relaxed);
        }
        if ms > 250 {
            self.over_250.fetch_add(1, Relaxed);
        }
        self.max_ms.fetch_max(ms, Relaxed);
    }

    pub fn reset(&self) {
        for c in [
            &self.over_50,
            &self.over_100,
            &self.over_250,
            &self.max_ms,
            &self.iterations,
            &self.released,
            &self.released_most,
            &self.released_in_pass,
        ] {
            c.store(0, Relaxed);
        }
        self.released_pass.store(u64::MAX, Relaxed);
    }
}

/// Installs the run loop observer (common modes: modal loops like window dragging count too) and a monitor
/// thread that reports iterations still running past 250 ms.
pub fn install_watchdog() {
    let wd = &WATCHDOG;
    // A pass of the run loop runs from one checkpoint (timers / sources / wake-up) to the next. Measuring
    // pass by pass, not wake-up to sleep, keeps a busy loop that never sleeps from looking like one huge stall.
    let activities = CFRunLoopActivity::AfterWaiting
        | CFRunLoopActivity::BeforeTimers
        | CFRunLoopActivity::BeforeSources
        | CFRunLoopActivity::BeforeWaiting;
    let handler = RcBlock::new(
        move |_obs: *mut CFRunLoopObserver, activity: CFRunLoopActivity| {
            let now = wd.now_us();
            let start = wd.busy_since_us.swap(
                if activity == CFRunLoopActivity::BeforeWaiting {
                    0
                } else {
                    now
                },
                Relaxed,
            );
            if start != 0 {
                wd.record((now - start) / 1000);
            }
        },
    );
    let Some(observer) =
        (unsafe { CFRunLoopObserver::with_handler(None, activities.0, true, 0, Some(&handler)) })
    else {
        eprintln!("purowser: watchdog unavailable");
        return;
    };
    if let Some(main) = CFRunLoop::main() {
        main.add_observer(Some(&observer), unsafe { kCFRunLoopCommonModes });
    }
    // Lives for the whole process.
    std::mem::forget(observer);

    stack::remember_main();
    let _ = std::thread::Builder::new()
        .name("pw-watchdog".into())
        .spawn(move || {
            let mut warned_for = 0;
            let mut samples = stack::Samples::new();
            loop {
                std::thread::sleep(Duration::from_millis(10));
                let start = wd.busy_since_us.load(Relaxed);
                // A stall being sampled: another look every 100 ms while the same pass runs (five at most), the
                // report once it ends, with its whole length; one still running after 10 s is reported as such.
                if samples.pass != 0 {
                    let ms = (wd.now_us() - samples.pass) / 1000;
                    let running = start == samples.pass;
                    if running && ms < stack::STILL_MS {
                        if samples.len < stack::SAMPLES && samples.due() {
                            samples.take(&wd.busy_since_us);
                        }
                        continue;
                    }
                    stack::report(&samples, ms, running);
                    samples = stack::Samples::new();
                }
                let after = stack::sample_after_ms();
                if start != 0 && start != warned_for && (wd.now_us() - start) / 1000 > after {
                    warned_for = start;
                    crate::log::log(format!(
                        "watchdog: main thread busy for more than {after} ms"
                    ));
                    if stack::may_report() {
                        samples.pass = start;
                        samples.take(&wd.busy_since_us);
                    }
                }
            }
        });
}
