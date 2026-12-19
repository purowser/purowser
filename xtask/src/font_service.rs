//! Whether this Mac's font service answers new programs at its usual speed.
//!
//! Every new program asks the font service once, before its first text: a few milliseconds. A service that has lost
//! its database (seen on a Mac that had been up for two weeks) answers each new program after 2 s instead, every
//! time, until it or the Mac restarts. Each page's process then draws its first frame 2 s late: a test that counts
//! frames fails, and pointer actions that wait for the page fall back to script. Nothing in a test's own output
//! points there, so the runs that measure say it themselves.

use std::sync::OnceLock;
use std::time::Duration;

/// A first lookup this slow is no cold start (300 ms right after the service itself starts).
const SLOW: Duration = Duration::from_secs(1);

/// What to tell whoever reads a measuring run's output, when the font service is slow. Measured once, at the first
/// call: this program's first font lookup is the one that waits.
pub fn warning() -> Option<&'static str> {
    static WARNING: OnceLock<Option<String>> = OnceLock::new();
    WARNING
        .get_or_init(|| first_lookup().and_then(warning_for))
        .as_deref()
}

fn warning_for(took: Duration) -> Option<String> {
    (took >= SLOW).then(|| {
        format!(
            "this Mac's font service took {} ms to answer a new program's first font lookup (a few ms is usual). \
             Every page's first frame comes that much late: tests that time frames or pointer moves fail. Restart \
             the Mac, or its font service alone (`kill $(pgrep -x fontd)`: it starts again by itself).",
            took.as_millis()
        )
    })
}

/// How long this program's first font lookup takes (the font service is asked then, and only then).
#[cfg(target_os = "macos")]
fn first_lookup() -> Option<Duration> {
    use std::ffi::{c_char, c_void};

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(
            allocator: *const c_void,
            text: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFRelease(object: *const c_void);
    }
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontCreateWithName(
            name: *const c_void,
            size: f64,
            matrix: *const c_void,
        ) -> *const c_void;
    }
    const UTF8: u32 = 0x0800_0100;

    let name = unsafe { CFStringCreateWithCString(std::ptr::null(), c"Helvetica".as_ptr(), UTF8) };
    if name.is_null() {
        return None;
    }
    let started = std::time::Instant::now();
    let font = unsafe { CTFontCreateWithName(name, 12.0, std::ptr::null()) };
    let took = started.elapsed();
    unsafe {
        if !font.is_null() {
            CFRelease(font);
        }
        CFRelease(name);
    }
    Some(took)
}

#[cfg(not(target_os = "macos"))]
fn first_lookup() -> Option<Duration> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stuck_font_service_is_named_with_its_time_and_a_cold_start_is_not() {
        let stuck = warning_for(Duration::from_millis(2030)).unwrap();
        assert!(stuck.contains("2030 ms"), "{stuck}");
        assert!(stuck.contains("fontd"), "{stuck}");
        assert_eq!(warning_for(Duration::from_millis(308)), None);
        assert_eq!(warning_for(Duration::from_millis(4)), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_first_lookup_is_timed() {
        assert!(first_lookup().is_some());
    }
}
