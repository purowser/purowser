//! The main thread's stack during a stall, taken from inside the process while the stall lasts (a tool started after
//! the stall ended sees an idle run loop). The watchdog thread suspends the main thread for a moment, copies its
//! registers and frame-pointer chain into a fixed buffer, and resumes it; addresses are named only afterwards. A
//! report goes to the profile's log folder (image + offset per frame, a symbol name when the image has one) and the
//! last one is kept for the metrics hook.

use std::ffi::{CStr, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Samples taken per stall (one every 100 ms while the same run loop pass lasts).
pub const SAMPLES: usize = 5;
/// A stall still running after this long is reported without waiting for its end (ms).
pub const STILL_MS: u64 = 10_000;
/// Frames kept per sample.
const FRAMES: usize = 48;
/// Report files kept in the log folder.
const KEEP: usize = 20;
/// At most one report this often.
const EVERY: Duration = Duration::from_secs(10);

static MAIN_PORT: AtomicU32 = AtomicU32::new(0);
static STACK_LOW: AtomicUsize = AtomicUsize::new(0);
static STACK_HIGH: AtomicUsize = AtomicUsize::new(0);
/// When the last report was written (µs since `EPOCH`), 0 before the first.
static LAST_REPORT_US: AtomicU64 = AtomicU64::new(0);
static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
/// The last stall's frames (the first sample's), for the metrics hook.
static LAST: Mutex<Option<Vec<String>>> = Mutex::new(None);
/// Every stall reported since the counters were reset (test builds keep them for a stress run's report): its length
/// and its first stack, the newest `KEPT` of them.
static ALL: Mutex<Vec<(u64, Vec<String>)>> = Mutex::new(Vec::new());
const KEPT: usize = 50;

/// How long a run loop pass lasts before its stack is sampled (ms): 250, or in a test build what
/// `PUROWSER_STALL_SAMPLE_MS` says (a stress run that looks into shorter stalls).
pub fn sample_after_ms() -> u64 {
    sample_override().unwrap_or(250)
}

/// A test build's `PUROWSER_STALL_SAMPLE_MS`: every stall past it is sampled, with no wait between reports.
fn sample_override() -> Option<u64> {
    if !cfg!(feature = "test-hooks") {
        return None;
    }
    static MS: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *MS.get_or_init(|| {
        std::env::var("PUROWSER_STALL_SAMPLE_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|ms| *ms >= 50)
    })
}

#[allow(non_camel_case_types)]
type mach_port_t = u32;

unsafe extern "C" {
    fn thread_suspend(thread: mach_port_t) -> i32;
    fn thread_resume(thread: mach_port_t) -> i32;
    fn thread_get_state(thread: mach_port_t, flavor: i32, state: *mut u32, count: *mut u32) -> i32;
    fn pthread_mach_thread_np(thread: libc::pthread_t) -> mach_port_t;
    fn pthread_get_stackaddr_np(thread: libc::pthread_t) -> *mut c_void;
    fn pthread_get_stacksize_np(thread: libc::pthread_t) -> usize;
}

/// The thread state flavor, its size in 32-bit words, and where pc, the frame pointer and (arm64) the link register
/// are in it, as 64-bit words.
#[cfg(target_arch = "aarch64")]
mod regs {
    pub const FLAVOR: i32 = 6; // ARM_THREAD_STATE64
    pub const WORDS: usize = 68; // x0–x28, fp, lr, sp, pc, cpsr + pad
    pub const FP: usize = 29;
    pub const LR: Option<usize> = Some(30);
    pub const PC: usize = 32;
}
#[cfg(target_arch = "x86_64")]
mod regs {
    pub const FLAVOR: i32 = 4; // x86_THREAD_STATE64
    pub const WORDS: usize = 42; // rax … r15, rip, rflags, cs, fs, gs
    pub const FP: usize = 6; // rbp
    pub const LR: Option<usize> = None;
    pub const PC: usize = 16; // rip
}

/// User-space addresses: the top bits a return address may carry (pointer authentication) are not part of it.
const ADDRESS_MASK: u64 = 0x0000_7FFF_FFFF_FFFF;

/// On the main thread, once: which thread to sample and where its stack is.
pub fn remember_main() {
    let me = unsafe { libc::pthread_self() };
    let high = unsafe { pthread_get_stackaddr_np(me) } as usize;
    let size = unsafe { pthread_get_stacksize_np(me) };
    MAIN_PORT.store(unsafe { pthread_mach_thread_np(me) }, Ordering::SeqCst);
    STACK_HIGH.store(high, Ordering::SeqCst);
    STACK_LOW.store(high.saturating_sub(size), Ordering::SeqCst);
}

fn now_us() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_micros() as u64 + 1
}

/// Whether a new stall may be reported (one per `EVERY`).
pub fn may_report() -> bool {
    if sample_override().is_some() {
        return true;
    }
    let last = LAST_REPORT_US.load(Ordering::SeqCst);
    last == 0 || now_us().saturating_sub(last) >= EVERY.as_micros() as u64
}

/// The samples of one stall, in fixed buffers: nothing is allocated while the main thread is suspended.
pub struct Samples {
    /// The run loop pass sampled (its start, as the watchdog counts), 0 when none.
    pub pass: u64,
    pub len: usize,
    frames: [[u64; FRAMES]; SAMPLES],
    depth: [usize; SAMPLES],
    last_at: Option<Instant>,
}

impl Samples {
    pub fn new() -> Self {
        Self {
            pass: 0,
            len: 0,
            frames: [[0; FRAMES]; SAMPLES],
            depth: [0; SAMPLES],
            last_at: None,
        }
    }

    /// The next sample is due (100 ms after the last).
    pub fn due(&self) -> bool {
        self.last_at
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(100))
    }

    /// One sample of the main thread, kept only if the stalled pass is still the one running once it is suspended
    /// (`busy`, the watchdog's pass start).
    pub fn take(&mut self, busy: &AtomicU64) {
        self.last_at = Some(Instant::now());
        let port = MAIN_PORT.load(Ordering::SeqCst);
        if port == 0 || self.len == SAMPLES {
            return;
        }
        let (low, high) = (
            STACK_LOW.load(Ordering::SeqCst) as u64,
            STACK_HIGH.load(Ordering::SeqCst) as u64,
        );
        let mut state = [0u32; regs::WORDS];
        let mut count = regs::WORDS as u32;
        let out = &mut self.frames[self.len];
        let mut depth = 0;
        // From here to the resume: no allocation, no lock, no logging, nothing that can panic or return early.
        if unsafe { thread_suspend(port) } != 0 {
            return;
        }
        let same = busy.load(Ordering::SeqCst) == self.pass;
        let got = same
            && unsafe { thread_get_state(port, regs::FLAVOR, state.as_mut_ptr(), &mut count) } == 0;
        if got {
            let word = |i: usize| u64::from(state[2 * i]) | (u64::from(state[2 * i + 1]) << 32);
            out[0] = word(regs::PC) & ADDRESS_MASK;
            depth = 1;
            if let Some(lr) = regs::LR {
                out[1] = word(lr) & ADDRESS_MASK;
                depth = 2;
            }
            let mut fp = word(regs::FP);
            // Up the chain only inside the stack, aligned and upwards (no arithmetic that can overflow here).
            while depth < FRAMES && fp >= low && fp < high.saturating_sub(16) && fp % 8 == 0 {
                // SAFETY: inside the main thread's stack, which stays mapped while the thread is suspended.
                let next = unsafe { std::ptr::read_volatile(fp as *const u64) };
                let ret = unsafe { std::ptr::read_volatile((fp + 8) as *const u64) } & ADDRESS_MASK;
                if ret == 0 {
                    break;
                }
                out[depth] = ret;
                depth += 1;
                if next <= fp {
                    break;
                }
                fp = next;
            }
        }
        unsafe { thread_resume(port) };
        if got && depth > 0 {
            self.depth[self.len] = depth;
            self.len += 1;
        }
    }
}

/// `addr` as image + offset, with the symbol the image gives it, if any.
fn name(addr: u64, is_return: bool) -> String {
    // A return address points after its call: name the call.
    let at = if is_return {
        addr.saturating_sub(1)
    } else {
        addr
    };
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    if unsafe { libc::dladdr(at as *const c_void, &mut info) } == 0 || info.dli_fbase.is_null() {
        return format!("0x{addr:x}");
    }
    let image = unsafe { CStr::from_ptr(info.dli_fname) }.to_string_lossy();
    let image = image.rsplit('/').next().unwrap_or(&image).to_string();
    let offset = at.saturating_sub(info.dli_fbase as u64);
    let symbol = (!info.dli_sname.is_null())
        .then(|| {
            unsafe { CStr::from_ptr(info.dli_sname) }
                .to_string_lossy()
                .into_owned()
        })
        .map(|s| format!(" {s}+{}", at.saturating_sub(info.dli_saddr as u64)))
        .unwrap_or_default();
    format!("{image}+0x{offset:x}{symbol}")
}

/// Names one sample's frames.
fn named(samples: &Samples, i: usize) -> Vec<String> {
    // The first is where the thread was; the others (the link register's and the chain's) are return addresses.
    samples.frames[i][..samples.depth[i]]
        .iter()
        .enumerate()
        .map(|(j, &a)| name(a, j > 0))
        .collect()
}

/// Writes the stall's report (if it got a sample) and keeps its first stack for the metrics hook. `running`: the
/// stall hadn't ended when reported (`ms` is how long it had lasted then).
pub fn report(samples: &Samples, ms: u64, running: bool) {
    if samples.len == 0 {
        return;
    }
    LAST_REPORT_US.store(now_us(), Ordering::SeqCst);
    let stacks: Vec<Vec<String>> = (0..samples.len).map(|i| named(samples, i)).collect();
    let top: Vec<&str> = stacks[0].iter().take(6).map(String::as_str).collect();
    let length = if running {
        format!("{ms} ms and still running")
    } else {
        format!("{ms} ms")
    };
    crate::log::log(format!(
        "watchdog: main thread stalled {length}; top frames: {}",
        top.join(" ← ")
    ));
    // The report file first: once the metrics show this stack, its report is on disk.
    if let Some(dir) = crate::log::dir() {
        write_report(dir, &stacks, &length, samples.len);
    }
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(stacks[0].clone());
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    if all.len() == KEPT {
        all.remove(0);
    }
    all.push((ms, stacks[0].clone()));
}

/// The stall's report in the log folder, and the oldest ones pruned.
fn write_report(dir: &std::path::Path, stacks: &[Vec<String>], length: &str, samples: usize) {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut text = format!(
        "Purowser {} main thread stalled {length}, {samples} samples 100 ms apart\n",
        env!("CARGO_PKG_VERSION"),
    );
    for (i, stack) in stacks.iter().enumerate() {
        text.push_str(&format!("\nsample {}\n", i + 1));
        for frame in stack {
            text.push_str(&format!("  {frame}\n"));
        }
    }
    // io-ok: the watchdog thread, never the main thread.
    let _ = std::fs::write(dir.join(format!("stall-{stamp}.txt")), text);
    prune(dir);
}

/// Keeps the newest `KEEP` reports.
fn prune(dir: &std::path::Path) {
    // io-ok: the watchdog thread, never the main thread.
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut reports: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("stall-") && n.ends_with(".txt"))
        })
        .collect();
    if reports.len() <= KEEP {
        return;
    }
    // Their names carry the time: oldest first.
    reports.sort();
    for old in &reports[..reports.len() - KEEP] {
        // io-ok: the watchdog thread, never the main thread.
        let _ = std::fs::remove_file(old);
    }
}

/// The last stall's frames, if one was reported since the counters were reset.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // read through test hooks
pub fn last() -> Option<Vec<String>> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Every stall reported since the counters were reset: its length (ms) and its first stack.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // read through test hooks
pub fn all() -> Vec<(u64, Vec<String>)> {
    ALL.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// With the counters (`ResetStalls`): the last stack goes, and the next stall may be reported at once.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // called through test hooks
pub fn reset() {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ALL.lock().unwrap_or_else(|e| e.into_inner()).clear();
    LAST_REPORT_US.store(0, Ordering::SeqCst);
}
