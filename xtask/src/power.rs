//! Whether this Mac runs on its battery while a run measures.
//!
//! Seen on battery: the timers of windows nobody sees come late, and the same code took twice as long to look at the
//! same page as on mains (the Mac was in use as well, so not all of that need be the battery's). A test that times
//! something can fail there with nothing in its own output that says why, and a Mac can leave mains in the middle of
//! a long run. So the runs that measure say it themselves.

use std::process::Command;
use std::sync::OnceLock;

/// What to tell whoever reads a measuring run's output, when the Mac is on its battery or was at the first call (the
/// run's start).
pub fn warning() -> Option<String> {
    static AT_START: OnceLock<bool> = OnceLock::new();
    let now = on_battery();
    warning_for(*AT_START.get_or_init(|| now), now)
}

fn warning_for(at_start: bool, now: bool) -> Option<String> {
    let when = match (at_start, now) {
        (false, false) => return None,
        (true, true) => "is on its battery",
        (true, false) => "was on its battery when the run began",
        (false, true) => "went over to its battery during the run",
    };
    Some(format!(
        "this Mac {when}: tests that time something can fail there, and measured times can come out longer. Judge \
         them by a run on mains."
    ))
}

/// Not known (another system, no answer) counts as mains.
fn on_battery() -> bool {
    cfg!(target_os = "macos")
        && Command::new("pmset")
            .args(["-g", "batt"])
            .output()
            .is_ok_and(|o| draws_from_battery(&String::from_utf8_lossy(&o.stdout)))
}

/// The first line of the system's own answer names the source; the lines after it are about the battery itself.
fn draws_from_battery(answer: &str) -> bool {
    answer
        .lines()
        .next()
        .is_some_and(|l| l.contains("'Battery Power'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_battery_is_named_with_when_it_was_used_and_mains_is_not() {
        assert_eq!(warning_for(false, false), None);
        for (at_start, now, says) in [
            (true, true, "is on its battery:"),
            (true, false, "was on its battery when the run began:"),
            (false, true, "went over to its battery during the run:"),
        ] {
            let said = warning_for(at_start, now).unwrap();
            assert!(said.contains(says), "{at_start} {now}: {said}");
        }
    }

    #[test]
    fn the_source_is_read_from_the_systems_answer() {
        let on = |source: &str, state: &str| {
            draws_from_battery(&format!(
                "Now drawing from '{source}'\n -InternalBattery-0 (id=1)\t41%; {state}; 3:10 remaining present: true\n"
            ))
        };
        assert!(on("Battery Power", "discharging"));
        assert!(!on("AC Power", "charging"));
        assert!(!on("AC Power", "AC attached; not charging"));
        // A Mac without a battery, and no answer at all.
        assert!(!draws_from_battery("Now drawing from 'AC Power'\n"));
        assert!(!draws_from_battery(""));
    }
}
