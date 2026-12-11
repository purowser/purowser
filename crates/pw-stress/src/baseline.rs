//! ST-14 baseline: the same real-site corpus in Purowser and in Safari (via `safaridriver`), measured the same
//! way: the browser's own process plus every WebKit process the kernel attributes to it.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

/// ~20 sites across categories (news, video, SPA, shop, wiki, social, docs). Network-dependent.
pub const CORPUS: &[&str] = &[
    "https://en.wikipedia.org/wiki/WebKit",
    "https://www.bbc.com/news",
    "https://www.theguardian.com/international",
    "https://www.youtube.com/",
    "https://github.com/rust-lang/rust",
    "https://www.reddit.com/r/rust/",
    "https://news.ycombinator.com/",
    "https://stackoverflow.com/questions",
    "https://www.amazon.com/",
    "https://www.ebay.com/",
    "https://developer.apple.com/documentation/webkit",
    "https://docs.rs/",
    "https://www.nytimes.com/",
    "https://www.imdb.com/",
    "https://www.booking.com/",
    "https://maps.apple.com/",
    "https://x.com/",
    "https://www.linkedin.com/",
    "https://www.npmjs.com/",
    "https://www.figma.com/",
];

#[cfg(target_os = "macos")]
mod process {
    use std::ffi::CStr;

    unsafe extern "C" {
        fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
    }

    fn footprint(pid: i32) -> u64 {
        let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
        let r = unsafe {
            libc::proc_pid_rusage(
                pid,
                libc::RUSAGE_INFO_V4,
                (&mut info as *mut libc::rusage_info_v4).cast(),
            )
        };
        if r == 0 { info.ri_phys_footprint } else { 0 }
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

    fn all_pids() -> Vec<i32> {
        let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        let mut buf = vec![0i32; n.max(0) as usize * 2 + 64];
        let n = unsafe { libc::proc_listallpids(buf.as_mut_ptr().cast(), (buf.len() * 4) as i32) };
        buf.truncate(n.max(0) as usize);
        buf
    }

    /// Total footprint (bytes) of the app whose main executable path ends with `exe_suffix`, plus its WebKit
    /// processes (attributed by the kernel's "responsible process").
    pub fn app_total(exe_suffix: &str) -> Option<u64> {
        let pids = all_pids();
        let main = pids
            .iter()
            .copied()
            .find(|&p| pid_path(p).is_some_and(|x| x.ends_with(exe_suffix)))?;
        let webkit: u64 = pids
            .iter()
            .copied()
            .filter(|&p| pid_path(p).is_some_and(|x| x.contains("com.apple.WebKit.")))
            .filter(|&p| unsafe { responsibility_get_pid_responsible_for_pid(p) } == main)
            .map(footprint)
            .sum();
        Some(footprint(main) + webkit)
    }

    /// `app_total` in its parts: the app's own process, then its WebKit processes summed by kind (`WebContent`,
    /// `GPU`, `Networking`), each with how many there are. For saying where a difference between two browsers is.
    pub fn app_parts(exe_suffix: &str) -> Option<super::Parts> {
        let pids = all_pids();
        let main = pids
            .iter()
            .copied()
            .find(|&p| pid_path(p).is_some_and(|x| x.ends_with(exe_suffix)))?;
        let mut kinds: Vec<(String, usize, u64)> = Vec::new();
        for p in pids.iter().copied() {
            let Some(path) = pid_path(p) else { continue };
            let Some((_, kind)) = path.rsplit_once("com.apple.WebKit.") else {
                continue;
            };
            if unsafe { responsibility_get_pid_responsible_for_pid(p) } != main {
                continue;
            }
            // `…/com.apple.WebKit.WebContent.xpc/Contents/MacOS/com.apple.WebKit.WebContent`
            let kind = kind.split(['.', '/']).next().unwrap_or(kind).to_string();
            match kinds.iter_mut().find(|k| k.0 == kind) {
                Some(k) => {
                    k.1 += 1;
                    k.2 += footprint(p);
                }
                None => kinds.push((kind, 1, footprint(p))),
            }
        }
        kinds.sort();
        Some((footprint(main), kinds))
    }
}

#[cfg(target_os = "linux")]
mod process {
    /// Proportional set size (bytes): private memory plus a fair share of shared pages.
    pub fn pss(pid: i32) -> u64 {
        std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
            .ok()
            .and_then(|s| {
                let line = s.lines().find(|l| l.starts_with("Pss:"))?;
                line.split_whitespace().nth(1)?.parse::<u64>().ok()
            })
            .map_or(0, |kb| kb * 1024)
    }

    fn exe(pid: i32) -> Option<String> {
        std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
    }

    fn parent(pid: i32) -> Option<i32> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The command name is in parentheses and may contain spaces: the fields after the last ')'.
        stat.rsplit_once(')')?
            .1
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    }

    fn all_pids() -> Vec<i32> {
        std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect()
    }

    fn descends_from(mut pid: i32, ancestor: i32) -> bool {
        for _ in 0..32 {
            match parent(pid) {
                Some(p) if p == ancestor => return true,
                Some(p) if p > 1 => pid = p,
                _ => return false,
            }
        }
        false
    }

    /// Total PSS (bytes) of the app whose executable path ends with `exe_suffix`, plus every process it spawned
    /// (WebKit's web, network and GPU processes).
    pub fn app_total(exe_suffix: &str) -> Option<u64> {
        let pids = all_pids();
        let main = pids
            .iter()
            .copied()
            .find(|&p| exe(p).is_some_and(|x| x.ends_with(exe_suffix)))?;
        let children: u64 = pids
            .iter()
            .copied()
            .filter(|&p| descends_from(p, main))
            .map(pss)
            .sum();
        Some(pss(main) + children)
    }

    /// Not told apart here yet.
    pub fn app_parts(_exe_suffix: &str) -> Option<super::Parts> {
        None
    }
}

pub use process::{app_parts, app_total};

/// An app's memory in its parts: its own process (bytes), then its helper processes by kind, each with how many
/// there are and their bytes together.
pub type Parts = (u64, Vec<(String, usize, u64)>);

/// Minimal W3C WebDriver client over HTTP/1.1 (no dependencies).
pub struct Driver {
    child: Child,
    port: u16,
    session: String,
}

impl Driver {
    pub fn safari() -> Result<Self, String> {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .map_err(|e| e.to_string())?
            .local_addr()
            .unwrap()
            .port();
        let child = Command::new("/usr/bin/safaridriver")
            .args(["-p", &port.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_secs(1));
        let mut d = Self {
            child,
            port,
            session: String::new(),
        };
        let r = d.req(
            "POST",
            "/session",
            json!({ "capabilities": { "alwaysMatch": { "browserName": "safari" } } }),
        )?;
        d.session = r["value"]["sessionId"]
            .as_str()
            .ok_or(format!("no session: {r}"))?
            .to_string();
        // A page that never finishes loading answers with a WebDriver timeout well before the socket's own read
        // timeout (which macOS reports as EAGAIN and which would end the run); `navigate` lets that answer pass, as a
        // person moves on from a slow page.
        let path = d.session_path("/timeouts");
        d.req(
            "POST",
            &path,
            json!({ "pageLoad": 30_000, "script": 30_000 }),
        )?;
        Ok(d)
    }

    fn req(&mut self, method: &str, path: &str, body: Value) -> Result<Value, String> {
        let body = body.to_string();
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).map_err(|e| e.to_string())?;
        s.set_read_timeout(Some(Duration::from_secs(120))).ok();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes())
            .and_then(|_| s.write_all(body.as_bytes()))
            .map_err(|e| e.to_string())?;
        let mut out = String::new();
        s.read_to_string(&mut out).map_err(|e| e.to_string())?;
        let json = out.split_once("\r\n\r\n").map(|x| x.1).unwrap_or("");
        serde_json::from_str(json).map_err(|e| format!("{e}: {json}"))
    }

    fn session_path(&self, p: &str) -> String {
        format!("/session/{}{p}", self.session)
    }

    pub fn new_tab(&mut self) -> Result<(), String> {
        let path = self.session_path("/window/new");
        let r = self.req("POST", &path, json!({ "type": "tab" }))?;
        let handle = r["value"]["handle"]
            .as_str()
            .ok_or(format!("{r}"))?
            .to_string();
        let path = self.session_path("/window");
        self.req("POST", &path, json!({ "handle": handle }))?;
        Ok(())
    }

    /// Goes to `url`; a WebDriver error answer (such as a page-load timeout) is not a failure, only a lost connection.
    pub fn navigate(&mut self, url: &str) -> Result<(), String> {
        let path = self.session_path("/url");
        self.req("POST", &path, json!({ "url": url })).map(|_| ())
    }

    pub fn eval(&mut self, js: &str) -> Result<Value, String> {
        let path = self.session_path("/execute/sync");
        self.req("POST", &path, json!({ "script": js, "args": [] }))
            .map(|r| r["value"].clone())
    }

    pub fn quit(mut self) {
        let path = format!("/session/{}", self.session);
        let _ = self.req("DELETE", &path, json!({}));
        let _ = self.child.kill();
        let _ = self.child.wait();
        // The Safari the driver started (`--automation`, never the user's own) can outlive the session: give it a
        // few seconds, then end it.
        const AUTOMATION: &str = "Safari.app/Contents/MacOS/Safari --automation";
        let running = || {
            Command::new("/usr/bin/pgrep")
                .args(["-f", AUTOMATION])
                .stdout(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        };
        for _ in 0..50 {
            if !running() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = Command::new("/usr/bin/pkill")
            .args(["-f", AUTOMATION])
            .status();
    }
}
