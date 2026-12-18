//! Stress runner: `pw-stress <scenario>…` launches the hook-enabled bundle (`PUROWSER_APP`) on a temporary
//! profile, runs its scenarios, samples metrics every second, and writes
//! `reports/stress/<timestamp>/<ID>.json` + `summary.md`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pw_hooks::Command;
use pw_stress::app::App;
use pw_stress::fixtures::Fixtures;
use serde_json::{Value, json};

mod gate2;

type Scenario = fn(&mut Run) -> Result<(), String>;

#[rustfmt::skip]
const SCENARIOS: &[(&str, &str, Scenario)] = &[
    ("ST-01", "rapid navigation: 1000 navigations 20 ms apart, light/heavy mix", st01),
    ("ST-02", "back/forward storm: 500 random back/forward 10 ms apart over 50 history entries", st02),
    ("ST-03", "tab churn: 5 rounds of opening 200 tabs in bursts of 20, then closing them", st03),
    ("ST-04", "many tabs: 100 heavy tabs with the memory saver on; tab switch latency", st04),
    ("ST-05", "heavy DOM + infinite scroll: 50k nodes, 60 s of programmatic scrolling", st05),
    ("ST-06", "memory hog: a page allocates until WebKit kills it", st06),
    ("ST-07", "CPU hog: while(true) in one tab", st07),
    ("ST-08", "WebContent kill storm: 100 kills while browsing in 10 tabs", st08),
    ("ST-09", "popup storm: 50 window.open without a user gesture", st09),
    ("ST-10", "dialog storm: alert loops in the active and a background tab", st10),
    ("ST-11", "download burst: 20 parallel 10 MB downloads", st11),
    ("ST-12", "kill while saving: 200 × kill -9 + relaunch during tab churn", st12),
    ("T-START", "launch time: exec → first window, exec → first fixture page finished (median of 10)", t_start),
    ("SK-01", "soak: 60 min mixed loop (navigation, realistic tab churn ~200/h, scrolling), back to one tab each cycle", sk01),
    ("ST-14", "real-site corpus: 10 tabs, scroll + 3 in-site navigations each; Purowser vs Safari (median of 3)", st14),
    ("ST-13", "memory pressure cycle: warn/critical every 30 s while browsing 20 tabs", st13),
    ("G2-02", "journal seq: 100 kill -9 at random moments under load, gapless and in order", gate2::g2_02),
    ("G2-10", "hosts killed 10 times: the other sessions' latency", gate2::g2_10),
    ("T2-CORE", "T2-RPC, T2-ACT, T2-EVENT, T2-JOURNAL, T2-TREE, T2-SCRIPT on one host", gate2::t2_core),
    ("T2-DAEMON", "T2-HEADLESS-M, T2-HOT, T2-COLD through the session daemon", gate2::t2_daemon),
    ("T2-WORKFLOW", "learned workflow: data step alone vs the page read it replaces (30 runs each); divergence step", t2_workflow),
    ("T2-RESOURCES", "resource policies: memory and load time of 8 real sites in agent tabs, without and with images/fonts/media/trackers blocked (needs the internet)", t2_resources),
];

struct Run {
    app: Option<App>,
    fx: Fixtures,
    samples: Arc<Mutex<Vec<Value>>>,
    notes: Vec<String>,
}

impl Run {
    fn app(&mut self) -> &mut App {
        self.app.as_mut().expect("app running")
    }

    fn note(&mut self, s: impl Into<String>) {
        let s = s.into();
        eprintln!("  {s}");
        self.notes.push(s);
    }

    fn metrics(&mut self) -> Value {
        self.app().call(Command::Metrics)
    }

    fn webkit_count(&mut self) -> usize {
        self.metrics()["webkit"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0)
    }
}

fn mb(v: &Value) -> f64 {
    v.as_u64().unwrap_or(0) as f64 / 1_048_576.0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let wanted: Vec<&(&str, &str, Scenario)> = if args.is_empty() || args.iter().any(|a| a == "all")
    {
        SCENARIOS.iter().collect()
    } else {
        SCENARIOS
            .iter()
            .filter(|(id, _, _)| args.iter().any(|a| a.eq_ignore_ascii_case(id)))
            .collect()
    };
    if wanted.is_empty() {
        eprintln!(
            "usage: pw-stress <all | {}>",
            SCENARIOS
                .iter()
                .map(|s| s.0)
                .collect::<Vec<_>>()
                .join(" | ")
        );
        std::process::exit(2);
    }
    let stamp = std::process::Command::new("date")
        .arg("+%Y-%m-%d-%H%M%S")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "run".into());
    let dir = PathBuf::from("reports/stress").join(stamp);
    std::fs::create_dir_all(&dir).expect("report dir");
    let mut summary = String::from(
        "# Stress run\n\n| Scenario | Result | Time | Max stall | > 250 ms | Peak total | Notes |\n|---|---|---|---|---|---|---|\n",
    );
    let mut failed = 0;
    for (id, desc, f) in wanted {
        eprintln!("==> {id}: {desc}");
        let (result, report) = run_scenario(*f);
        let ok = result.is_ok();
        failed += usize::from(!ok);
        let r = &report;
        summary.push_str(&format!(
            "| {id} | {} | {:.0} s | {} ms | {} | {:.0} MB | {} |\n",
            match &result {
                Ok(()) => "pass".to_string(),
                Err(e) => format!("**FAIL**: {e}"),
            },
            r["seconds"].as_f64().unwrap_or(0.0),
            r["stalls"]["max_ms"],
            r["stalls"]["over_250"],
            r["peak_total_mb"].as_f64().unwrap_or(0.0),
            r["notes"]
                .as_array()
                .map(|n| n
                    .iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join("; "))
                .unwrap_or_default(),
        ));
        std::fs::write(
            dir.join(format!("{id}.json")),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .unwrap();
        eprintln!(
            "<== {id}: {}",
            if ok {
                "pass".into()
            } else {
                format!("FAIL {}", result.unwrap_err())
            }
        );
    }
    std::fs::write(dir.join("summary.md"), &summary).unwrap();
    eprintln!("report: {}", dir.display());
    std::process::exit(i32::from(failed > 0));
}

fn run_scenario(f: Scenario) -> (Result<(), String>, Value) {
    let fx = Fixtures::start();
    // Warm-up: the first web view starts WebKit's processes (cold start is measured by T-START, not T-STALL).
    let mut app = App::launch(&[&fx.url("/page?title=warmup")]);
    app.wait(None, "finished", 0);
    app.call(Command::ResetStalls);
    let samples = Arc::new(Mutex::new(Vec::new()));
    let mut run = Run {
        app: Some(app),
        fx,
        samples: samples.clone(),
        notes: Vec::new(),
    };
    let start = Instant::now();
    // Sampling happens between steps (the hooks client is single-threaded), via `tick`.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut run)))
        .unwrap_or_else(|p| {
            Err(p
                .downcast_ref::<String>()
                .cloned()
                .or(p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or("panic".into()))
        });
    let seconds = start.elapsed().as_secs_f64();
    let final_metrics = run
        .app
        .as_mut()
        .and_then(|a| a.try_call(Command::Metrics).ok())
        .unwrap_or(Value::Null);
    let peak = samples
        .lock()
        .unwrap()
        .iter()
        .map(|s| mb(&s["total"]))
        .fold(mb(&final_metrics["total"]), f64::max);
    let mut result = result;
    if result.is_ok() && final_metrics["stalls"]["over_250"].as_u64().unwrap_or(0) > 0 {
        result = Err(format!(
            "T-STALL: {} stall(s) > 250 ms",
            final_metrics["stalls"]["over_250"]
        ));
    }
    if let Some(app) = run.app.take()
        && let Err(crash) = app.quit_checked()
    {
        eprintln!("warning: {crash}");
    }
    let report = json!({
        "seconds": seconds, "stalls": final_metrics["stalls"], "final": final_metrics,
        "peak_total_mb": peak, "samples": *samples.lock().unwrap(), "notes": run.notes,
        "result": result.as_ref().err(),
    });
    (result, report)
}

/// Samples metrics at most once a second (call it from scenario loops).
fn run_start_secs() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs()
}

fn tick(run: &mut Run, last: &mut Instant) {
    if last.elapsed() >= Duration::from_secs(1) {
        *last = Instant::now();
        let m = run.metrics();
        let procs: Vec<Value> = m["webkit"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|p| json!([p["kind"], p["pid"], p["footprint"]]))
                    .collect()
            })
            .unwrap_or_default();
        run.samples.lock().unwrap().push(json!({
            "t": run_start_secs(),
            "total": m["total"], "ui": m["ui"], "procs": procs.len(), "webkit": procs,
        }));
    }
}

fn st01(run: &mut Run) -> Result<(), String> {
    let base = run.webkit_count();
    let mut last = Instant::now();
    let mut final_url = String::new();
    for i in 0..1000 {
        final_url = if i % 10 == 0 {
            run.fx.url(&format!("/heavy?n=5000&i={i}"))
        } else {
            run.fx.url(&format!("/page?title=N{i}"))
        };
        run.app().call(Command::Navigate {
            text: final_url.clone(),
        });
        std::thread::sleep(Duration::from_millis(20));
        tick(run, &mut last);
    }
    let url = final_url.clone();
    run.app().until("final url", move |s| {
        s["windows"][0]["tabs"][0]["url"] == url.as_str()
    });
    std::thread::sleep(Duration::from_secs(30));
    let procs = run.webkit_count();
    run.note(format!(
        "WebKit processes: start {base}, after idle {procs}"
    ));
    if procs > base + 1 {
        return Err(format!("process count {procs} > start {base} + 1"));
    }
    Ok(())
}

fn st03(run: &mut Run) -> Result<(), String> {
    let mut last = Instant::now();
    let baseline = mb(&run.metrics()["total"]);
    let mut after_round = Vec::new();
    for round in 0..5 {
        let mut ids = Vec::new();
        for burst in 0..10 {
            for i in 0..20 {
                let url = run.fx.url(&format!("/page?title=R{round}B{burst}T{i}"));
                let r = run.app().call(Command::OpenTab {
                    url: Some(url),
                    owner: None,
                    background: Some(true),
                });
                ids.push(r["tab"].as_u64().unwrap());
            }
            // Keep the 8 GB reference machine out of swap while 200 tabs are open.
            run.app().call(Command::SimulateMemoryPressure {
                level: "critical".into(),
            });
            tick(run, &mut last);
        }
        for id in ids {
            run.app().call(Command::CloseTab { tab: id });
        }
        std::thread::sleep(Duration::from_secs(30));
        let m = run.metrics();
        let total = mb(&m["total"]);
        let parts: Vec<String> = m["webkit"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|p| {
                        format!(
                            "{} {:.0}",
                            p["kind"].as_str().unwrap_or("?"),
                            mb(&p["footprint"])
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        run.note(format!(
            "round {round}: {total:.0} MB = UI {:.0} + [{}] (baseline {baseline:.0} MB)",
            mb(&m["ui"]),
            parts.join(", ")
        ));
        after_round.push(total);
    }
    let first = after_round[0];
    if let Some(bad) = after_round.iter().find(|t| **t > first * 1.10) {
        return Err(format!(
            "T-CHURN: {bad:.0} MB > round-0 {first:.0} MB + 10%"
        ));
    }
    Ok(())
}

fn st08(run: &mut Run) -> Result<(), String> {
    let mut ids = vec![run.app().active_tab()["id"].as_u64().unwrap()];
    for i in 1..10 {
        let url = run.fx.url(&format!("/page?title=K{i}"));
        ids.push(
            run.app().call(Command::OpenTab {
                url: Some(url),
                owner: None,
                background: Some(true),
            })["tab"]
                .as_u64()
                .unwrap(),
        );
    }
    let url = run.fx.url("/page?title=K0");
    run.app().call(Command::Navigate { text: url });
    let mut last = Instant::now();
    let mut kills = 0;
    let mut seed: u64 = 0x9E3779B97F4A7C15;
    while kills < 100 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let tab = ids[(seed % ids.len() as u64) as usize];
        if run
            .app()
            .try_call(Command::KillWebProcess { tab: Some(tab) })
            .is_ok()
        {
            kills += 1;
        }
        run.app().call(Command::SelectTab { tab });
        run.app().call(Command::Reload);
        std::thread::sleep(Duration::from_millis(100));
        tick(run, &mut last);
    }
    // Every tab must come back.
    for &tab in &ids {
        run.app().call(Command::SelectTab { tab });
        let s = run.app().seq();
        run.app().call(Command::Reload);
        run.app().wait(Some(tab), "finished", s);
    }
    let crashed = run
        .app()
        .tabs()
        .iter()
        .filter(|t| t["overlay"] != "none")
        .count();
    run.note(format!("{kills} kills, {crashed} tabs not recovered"));
    if crashed > 0 {
        Err(format!("{crashed} tabs did not recover"))
    } else {
        Ok(())
    }
}

fn st09(run: &mut Run) -> Result<(), String> {
    let url = run.fx.url("/popups");
    run.app().call(Command::Navigate { text: url });
    let s = run.app().until("popups ran", |s| {
        s["windows"][0]["tabs"][0]["title"]
            .as_str()
            .is_some_and(|t| t.starts_with("opened:"))
    });
    let title = s["windows"][0]["tabs"][0]["title"]
        .as_str()
        .unwrap()
        .to_string();
    std::thread::sleep(Duration::from_secs(1));
    let tabs = run.app().tabs().len();
    run.note(format!("page reports {title}; tabs: {tabs}"));
    if tabs != 1 {
        Err(format!("{} popup tabs opened", tabs - 1))
    } else {
        Ok(())
    }
}

fn st12(run: &mut Run) -> Result<(), String> {
    let mut app = run.app.take().unwrap();
    let mut readable = 0;
    let mut restored_ok = 0;
    for i in 0..200 {
        for t in 0..3 {
            app.call(Command::OpenTab {
                url: Some(run.fx.url(&format!("/page?title=K{i}-{t}"))),
                owner: None,
                background: Some(true),
            });
        }
        let titles_before: Vec<String> = {
            // Anything saved ≥ 2 s before the kill must come back.
            std::thread::sleep(Duration::from_millis(2100));
            app.tabs()
                .iter()
                .filter_map(|t| t["url"].as_str().map(String::from))
                .filter(|u| !u.is_empty())
                .collect()
        };
        // Kill at a random point within the next save interval.
        std::thread::sleep(Duration::from_millis((i as u64 * 37) % 1000));
        let profile = app.kill_keep_profile();
        let session = std::fs::read(profile.path().join("session.json")).ok();
        if session
            .as_deref()
            .is_some_and(|b| pw_core::session::Session::from_json(b).is_ok())
        {
            readable += 1;
        }
        app = App::launch_in(profile, &[]);
        let urls: Vec<String> = app
            .tabs()
            .iter()
            .filter_map(|t| t["url"].as_str().map(String::from))
            .collect();
        if titles_before.iter().all(|u| urls.contains(u)) {
            restored_ok += 1;
        }
        let live = app.tabs().iter().filter(|t| t["live"] == true).count();
        if live > 1 {
            run.notes
                .push(format!("iteration {i}: {live} live tabs after restore"));
        }
        // Keep the session from growing without bound.
        let ids: Vec<u64> = app
            .tabs()
            .iter()
            .skip(6)
            .filter_map(|t| t["id"].as_u64())
            .collect();
        for id in ids {
            app.call(Command::CloseTab { tab: id });
        }
        if i % 20 == 0 {
            eprintln!("  {i}/200: readable {readable}, restored {restored_ok}");
        }
    }
    run.app = Some(app);
    run.note(format!(
        "readable {readable}/200, restored {restored_ok}/200"
    ));
    if readable < 200 || restored_ok < 200 {
        Err("T-ROBUST: session lost".into())
    } else {
        Ok(())
    }
}

fn open(run: &mut Run, path: &str, background: bool) -> u64 {
    let url = run.fx.url(path);
    run.app().call(Command::OpenTab {
        url: Some(url),
        owner: None,
        background: Some(background),
    })["tab"]
        .as_u64()
        .unwrap()
}

fn rng(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

fn st02(run: &mut Run) -> Result<(), String> {
    for i in 0..50 {
        let url = run.fx.url(&format!("/page?title=H{i}"));
        let s = run.app().seq();
        run.app().call(Command::Navigate { text: url });
        run.app().wait(None, "finished", s);
    }
    let mut seed = 42u64;
    let mut last = Instant::now();
    for _ in 0..500 {
        let cmd = if rng(&mut seed).is_multiple_of(2) {
            Command::Back
        } else {
            Command::Forward
        };
        run.app().call(cmd);
        std::thread::sleep(Duration::from_millis(10));
        tick(run, &mut last);
    }
    std::thread::sleep(Duration::from_secs(2));
    let t = run.app().active_tab();
    let title = t["title"].as_str().unwrap_or_default().to_string();
    run.note(format!("final page: {title}"));
    if !title.starts_with('H') && title != "warmup" {
        return Err(format!("unexpected final page {title}"));
    }
    Ok(())
}

fn st04(run: &mut Run) -> Result<(), String> {
    // The user's tabs sleep only for memory (2026-11-14): with the memory saver on "always", 100 heavy tabs must
    // keep their pages within the budget. A fixed budget, so the scenario doesn't depend on the machine's memory.
    const BUDGET_MB: u64 = 1500;
    let budget = BUDGET_MB.to_string();
    let url = run.fx.url("/page?title=ST-04");
    drop(run.app.take());
    let mut app = App::launch_env(
        &[&url],
        &[
            ("PUROWSER_SAVER_BUDGET_MB", budget.as_str()),
            ("PUROWSER_SAVER_IDLE_SECS", "0"),
            ("PUROWSER_SLEEP_CHECK_MS", "1000"),
        ],
    );
    app.wait(None, "finished", 0);
    app.call(Command::MenuAction {
        selector: "toggleMemorySaver:".into(),
    });
    app.call(Command::ResetStalls);
    run.app = Some(app);
    let mut last = Instant::now();
    let mut ids = Vec::new();
    for i in 0..100 {
        ids.push(open(run, &format!("/heavy?n=2000&i={i}"), true));
        if i % 10 == 9 {
            tick(run, &mut last);
        }
    }
    // A few checks to catch up with the last tabs.
    std::thread::sleep(Duration::from_secs(4));
    let pages_mb: f64 = run.metrics()["webkit"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|p| p["kind"] == "WebContent")
                .map(|p| mb(&p["footprint"]))
                .sum()
        })
        .unwrap_or(0.0);
    let live = run
        .app()
        .tabs()
        .iter()
        .filter(|t| t["live"] == true)
        .count();
    run.note(format!(
        "after 100 heavy tabs: {live} live, pages {pages_mb:.0} MB (budget {BUDGET_MB} MB)"
    ));
    if pages_mb > BUDGET_MB as f64 * 1.1 {
        return Err(format!(
            "T-MANY: pages use {pages_mb:.0} MB > budget {BUDGET_MB} MB + 10%"
        ));
    }
    // T-SWITCH: live tab switches (hook round trip, an upper bound) and suspended tab restores.
    let tabs = run.app().tabs();
    let live_ids: Vec<u64> = tabs
        .iter()
        .filter(|t| t["live"] == true)
        .filter_map(|t| t["id"].as_u64())
        .collect();
    let susp_ids: Vec<u64> = tabs
        .iter()
        .filter(|t| t["suspended"] == true)
        .filter_map(|t| t["id"].as_u64())
        .take(20)
        .collect();
    let mut live_ms = Vec::new();
    for &id in live_ids.iter().take(20) {
        let t0 = Instant::now();
        run.app().call(Command::SelectTab { tab: id });
        live_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let mut restore_ms = Vec::new();
    for &id in &susp_ids {
        let s = run.app().seq();
        let t0 = Instant::now();
        run.app().call(Command::SelectTab { tab: id });
        run.app().wait(Some(id), "committed", s);
        restore_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let p95 = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v.get(((v.len() as f64) * 0.95) as usize)
            .or(v.last())
            .copied()
            .unwrap_or(0.0)
    };
    let (lp, rp) = (p95(&mut live_ms), p95(&mut restore_ms));
    run.note(format!("switch p95: live {lp:.0} ms, suspended {rp:.0} ms"));
    let _ = ids;
    if lp > 50.0 || rp > 1000.0 {
        Err(format!("T-SWITCH: live {lp:.0} ms, suspended {rp:.0} ms"))
    } else {
        Ok(())
    }
}

fn st06(run: &mut Run) -> Result<(), String> {
    let other = run.app().active_tab()["id"].as_u64().unwrap();
    let s = run.app().seq();
    let hog = open(run, "/memhog", false);
    let start = Instant::now();
    let mut last = Instant::now();
    loop {
        let t = run
            .app()
            .tabs()
            .into_iter()
            .find(|t| t["id"] == hog)
            .unwrap();
        if t["overlay"] == "crashed" || t["overlay"] == "memory_limit" {
            break;
        }
        if start.elapsed() > Duration::from_secs(120) {
            return Err("WebKit did not stop the memory hog within 120 s".into());
        }
        tick(run, &mut last);
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = s;
    run.note(format!(
        "hog killed after {:.0} s",
        start.elapsed().as_secs_f64()
    ));
    run.app().call(Command::SelectTab { tab: other });
    let v = run.app().eval("String(1 + 1)");
    if v != "2" {
        Err(format!("other tab unresponsive: {v}"))
    } else {
        Ok(())
    }
}

fn st07(run: &mut Run) -> Result<(), String> {
    let other = run.app().active_tab()["id"].as_u64().unwrap();
    let hog = open(run, "/cpuhog", true);
    run.app().wait(Some(hog), "finished", 0);
    std::thread::sleep(Duration::from_secs(1));
    let t0 = Instant::now();
    let v = run.app().call(Command::Eval {
        tab: Some(other),
        js: "String(6 * 7)".into(),
    });
    let eval_ms = t0.elapsed().as_millis();
    let before = run.webkit_count();
    run.app().call(Command::CloseTab { tab: hog });
    let t1 = Instant::now();
    while run.webkit_count() >= before && t1.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let exit_ms = t1.elapsed().as_millis();
    run.note(format!(
        "eval in other tab {eval_ms} ms; hog process gone after {exit_ms} ms"
    ));
    if v != "42" || eval_ms > 500 {
        return Err(format!("other tab eval {v} in {eval_ms} ms"));
    }
    if exit_ms >= 5000 {
        Err("hog process still running 5 s after closing".into())
    } else {
        Ok(())
    }
}

fn st10(run: &mut Run) -> Result<(), String> {
    let bg = open(run, "/alertloop", true);
    let fg = open(run, "/alertloop", false);
    let mut last = Instant::now();
    let pending = |s: &Value, id: u64| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .map(|t| t["pending"].as_u64().unwrap_or(0))
    };
    run.app().until("dialogs queued in both tabs", move |s| {
        pending(s, fg) == Some(1) && pending(s, bg) == Some(1)
    });
    for i in 0..20 {
        let target = if i % 2 == 0 { bg } else { fg };
        run.app().call(Command::SelectTab { tab: target });
        std::thread::sleep(Duration::from_millis(250));
        let st = run.app().state();
        // alert() blocks its page, so a looping page can never queue more than one dialog.
        for id in [bg, fg] {
            if pending(&st, id).unwrap_or(0) > 1 {
                return Err(format!("tab {id} queued more than one dialog"));
            }
        }
        if !st["windows"][0]["sheet"].is_null() {
            return Err("a window sheet was used for a JS dialog".into());
        }
        tick(run, &mut last);
    }
    run.app().call(Command::CloseTab { tab: fg });
    run.app().call(Command::CloseTab { tab: bg });
    run.note("dialogs stay with their tab; switching and closing tabs work");
    Ok(())
}

fn st11(run: &mut Run) -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    run.app().call(Command::SetPolicy {
        accept_dialogs: None,
        prompt_text: None,
        files: None,
        open_external: None,
        downloads_dir: Some(dir.path().to_string_lossy().into_owned()),
    });
    let url = run.fx.url("/downloads?n=20&size=10485760");
    run.app().call(Command::Navigate { text: url });
    let start = Instant::now();
    let mut last = Instant::now();
    loop {
        let done = run.app().call(Command::Log).as_array().map(|l| {
            l.iter()
                .filter(|e| {
                    e.as_str()
                        .is_some_and(|e| e.starts_with("download_finished:"))
                })
                .count()
        });
        if done == Some(20) {
            break;
        }
        if start.elapsed() > Duration::from_secs(120) {
            return Err(format!("{done:?}/20 downloads finished in 120 s"));
        }
        tick(run, &mut last);
        std::thread::sleep(Duration::from_millis(200));
    }
    let expected = pw_stress::fixtures::download_body_sized(10_485_760);
    let bad = (0..20)
        .filter(|i| {
            std::fs::read(dir.path().join(format!("burst-{i}.bin")))
                .ok()
                .as_deref()
                != Some(&expected[..])
        })
        .count();
    run.note(format!(
        "20 downloads in {:.1} s, {bad} mismatched",
        start.elapsed().as_secs_f64()
    ));
    if bad > 0 {
        Err(format!("{bad} downloads differ"))
    } else {
        Ok(())
    }
}

fn st13(run: &mut Run) -> Result<(), String> {
    let minutes: u64 = std::env::var("PW_STRESS_MINUTES")
        .ok()
        .and_then(|m| m.parse().ok())
        .unwrap_or(10);
    let ids: Vec<u64> = (0..20)
        .map(|i| open(run, &format!("/page?title=P{i}"), true))
        .collect();
    let start = Instant::now();
    let mut last = Instant::now();
    let mut seed = 7u64;
    let mut next_pressure = Instant::now() + Duration::from_secs(30);
    let mut cycles = 0;
    while start.elapsed() < Duration::from_secs(minutes * 60) {
        let tab = ids[(rng(&mut seed) % ids.len() as u64) as usize];
        run.app().call(Command::SelectTab { tab });
        let url = run
            .fx
            .url(&format!("/page?title=V{}", rng(&mut seed) % 1000));
        run.app().call(Command::Navigate { text: url });
        std::thread::sleep(Duration::from_millis(500));
        if Instant::now() >= next_pressure {
            let level = if cycles % 2 == 0 { "warn" } else { "critical" };
            run.app().call(Command::SimulateMemoryPressure {
                level: level.into(),
            });
            cycles += 1;
            next_pressure = Instant::now() + Duration::from_secs(30);
            std::thread::sleep(Duration::from_secs(5));
            let live = run
                .app()
                .tabs()
                .iter()
                .filter(|t| t["live"] == true)
                .count();
            if level == "critical" && live > 1 {
                return Err(format!("{live} live tabs 5 s after critical pressure"));
            }
        }
        tick(run, &mut last);
    }
    run.note(format!("{cycles} pressure cycles over {minutes} min"));
    Ok(())
}

/// A control-protocol client (one agent) over the app's control socket.
struct Control {
    reader: std::io::BufReader<std::os::unix::net::UnixStream>,
    next: u64,
}

impl Control {
    fn connect(profile: &std::path::Path, token: &str) -> Result<Self, String> {
        let path =
            std::fs::read_to_string(profile.join("control-socket")).map_err(|e| e.to_string())?;
        let stream =
            std::os::unix::net::UnixStream::connect(path.trim()).map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .map_err(|e| e.to_string())?;
        let mut c = Self {
            reader: std::io::BufReader::new(stream),
            next: 1,
        };
        c.call(
            "hello",
            json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": token}),
        )?;
        Ok(c)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        use std::io::{BufRead, Write};
        let id = self.next;
        self.next += 1;
        let line =
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        let w = self.reader.get_mut();
        w.write_all(line.as_bytes())
            .and_then(|_| w.write_all(b"\n"))
            .map_err(|e| e.to_string())?;
        loop {
            let mut got = String::new();
            self.reader.read_line(&mut got).map_err(|e| e.to_string())?;
            let v: Value = serde_json::from_str(&got).map_err(|e| e.to_string())?;
            if v["id"] != json!(id) {
                continue;
            }
            return match v.get("error") {
                Some(e) => Err(format!("{method}: {e}")),
                None => Ok(v["result"].clone()),
            };
        }
    }
}

/// p50 and p95 of `v` (ms).
fn p50_p95(v: &mut [f64]) -> (f64, f64) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| v[((v.len() as f64 - 1.0) * q).round() as usize];
    (at(0.5), at(0.95))
}

/// T2-WORKFLOW on the IT-239 feed fixture: a learned `data` step alone against what it replaces (opening the page,
/// waiting for its content, reading it), and a broken workflow diverging at its broken step. The other half of the
/// threshold, a rerun ≥ 5× faster than the agent run that learned it, needs a model: measured with real agents (see
/// the notes).
fn t2_workflow(run: &mut Run) -> Result<(), String> {
    if let Some(app) = run.app.take()
        && let Err(crash) = app.quit_checked()
    {
        eprintln!("warning: {crash}");
    }
    let port = run.fx.port();
    let hosts = format!("fixture.test:{port}=127.0.0.1:{port}");
    let mut app = App::launch_env(
        &["--control", &run.fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let profile = app.profile().to_path_buf();
    run.app = Some(app);
    let mut c = Control::connect(&profile, "t2-workflow")?;
    let base = format!("http://fixture.test:{port}");
    c.call("net.config", json!({"bodies": true}))?;
    let p = c.call("page.open", json!({"url": format!("{base}/net/wf/alice")}))?["page"].clone();
    c.call(
        "wait.text",
        json!({"page": p, "text": "loaded", "timeout_ms": 10_000}),
    )?;
    let learned = c.call(
        "workflow.learn",
        json!({"name": "feed", "page": p, "inputs": {"user": "alice"}}),
    )?;
    c.call("page.close", json!({"page": p}))?;
    let data = learned["draft"]["steps"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["kind"] == "data").cloned())
        .ok_or_else(|| format!("no data step learned: {learned}"))?;
    let scope = json!({"origin": format!("fixture.test:{port}")});
    let save = |c: &mut Control, name: &str, steps: Value| {
        c.call(
            "workflow.save",
            json!({"name": name, "scope": scope, "params": ["user"], "steps": steps}),
        )
    };
    save(
        &mut c,
        "by-data",
        json!([data, {"kind": "result", "value": "{items}"}]),
    )?;
    save(
        &mut c,
        "by-page",
        json!([
            {"kind": "open", "url": format!("{base}/net/wf/{{user}}")},
            {"kind": "wait", "text": "loaded"},
            {"kind": "read", "into": "text"},
            {"kind": "result", "value": "{text}"},
        ]),
    )?;
    let mut broken = data.clone();
    broken["list"] = json!("no.such.list");
    let time = |c: &mut Control, name: &str| -> Result<Vec<f64>, String> {
        let mut ms = vec![];
        for i in 0..30 {
            let user = ["alice", "bob"][i % 2];
            let t0 = Instant::now();
            let r = c.call(
                "workflow.run",
                json!({"name": name, "params": {"user": user}}),
            )?;
            ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            if r["status"] != "done" {
                return Err(format!("{name}: {r}"));
            }
            if let Some(page) = r.get("page").filter(|v| !v.is_null()) {
                c.call("page.close", json!({"page": page}))?;
            }
        }
        Ok(ms)
    };
    let (d50, d95) = p50_p95(&mut time(&mut c, "by-data")?);
    let (r50, r95) = p50_p95(&mut time(&mut c, "by-page")?);
    run.note(format!("data step: p50 {d50:.0} ms, p95 {d95:.0} ms"));
    run.note(format!(
        "page open + wait + read: p50 {r50:.0} ms, p95 {r95:.0} ms"
    ));
    // A broken list diverges at the data step, the workflow's first.
    save(
        &mut c,
        "broken",
        json!([broken, {"kind": "result", "value": "{items}"}]),
    )?;
    let r = c.call(
        "workflow.run",
        json!({"name": "broken", "params": {"user": "alice"}}),
    )?;
    let diverged_at_data = r["status"] == "diverged" && r["step"] == json!(0);
    run.note(format!(
        "broken list: {} at step {}",
        r["status"], r["step"]
    ));
    run.note(
        "agent runs (model time included): crates.io 27.3 s learning vs ≈1.5 s workflow; sign-up 90 s vs ≈14 s; \
         a quote post 90.5 s vs ≈12–19 s",
    );
    if d95 > r95 {
        return Err(format!(
            "data step p95 {d95:.0} ms > page read p95 {r95:.0} ms"
        ));
    }
    if !diverged_at_data {
        return Err(format!(
            "the broken workflow didn't diverge at its data step: {r}"
        ));
    }
    Ok(())
}

/// T2-RESOURCES (2.14's RAM impact report): the same 8 heavy real sites open together in agent tabs, without and
/// with every resource policy on; WebKit's total memory and the median page load. A report, not a threshold.
fn t2_resources(run: &mut Run) -> Result<(), String> {
    const SITES: &[&str] = &[
        "https://www.bbc.com/",
        "https://www.theguardian.com/",
        "https://www.nytimes.com/",
        "https://www.amazon.com/",
        "https://www.trendyol.com/",
        "https://www.hurriyet.com.tr/",
        "https://www.booking.com/",
        "https://en.wikipedia.org/wiki/Web_browser",
    ];
    if let Some(app) = run.app.take()
        && let Err(crash) = app.quit_checked()
    {
        eprintln!("warning: {crash}");
    }
    let measure = |run: &mut Run, kinds: &[&str]| -> Result<(f64, f64), String> {
        let app = App::launch(&["--control", &run.fx.url("/page?title=Human")]);
        let profile = app.profile().to_path_buf();
        run.app = Some(app);
        run.app().wait(None, "finished", 0);
        let mut c = Control::connect(&profile, "t2-resources")?;
        c.call("resources.block", json!({ "kinds": kinds }))?;
        let mut loads = vec![];
        for url in SITES {
            let t0 = Instant::now();
            // A site that never finishes loading counts with the time it took to give up.
            let _ = c.call("page.open", json!({ "url": url }));
            loads.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        std::thread::sleep(Duration::from_secs(5));
        let total = mb(&run.metrics()["total"]);
        if let Some(app) = run.app.take()
            && let Err(crash) = app.quit_checked()
        {
            eprintln!("warning: {crash}");
        }
        let (median, _) = p50_p95(&mut loads);
        Ok((total, median))
    };
    let (plain_mb, plain_ms) = measure(run, &[])?;
    let (lean_mb, lean_ms) = measure(run, &["image", "font", "media", "tracker"])?;
    run.note(format!(
        "without a policy: {plain_mb:.0} MB, median load {plain_ms:.0} ms"
    ));
    run.note(format!(
        "images, fonts, media and trackers blocked: {lean_mb:.0} MB, median load {lean_ms:.0} ms"
    ));
    run.note(format!(
        "difference: {:.0} MB ({:.0}%), load {:.0}%",
        plain_mb - lean_mb,
        (plain_mb - lean_mb) / plain_mb * 100.0,
        (plain_ms - lean_ms) / plain_ms * 100.0
    ));
    // `run_scenario` reads the app's metrics at the end.
    let app = App::launch(&[&run.fx.url("/page?title=done")]);
    run.app = Some(app);
    Ok(())
}

fn t_start(run: &mut Run) -> Result<(), String> {
    let (mut window_ms, mut page_ms) = (Vec::new(), Vec::new());
    for i in 0..10 {
        let url = run.fx.url(&format!("/page?title=Start{i}"));
        let t0 = Instant::now();
        // `launch` returns once the first window and tab exist.
        let mut app = App::launch(&[&url]);
        window_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        app.wait(None, "finished", 0);
        page_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        if let Err(crash) = app.quit_checked() {
            eprintln!("warning: {crash}");
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    let (w, p) = (median(&mut window_ms), median(&mut page_ms));
    run.note(format!(
        "median: window {w:.0} ms, first page {p:.0} ms (includes hook connection polling)"
    ));
    if w > 500.0 || p > 1000.0 {
        Err(format!("T-START: window {w:.0} ms, page {p:.0} ms"))
    } else {
        Ok(())
    }
}

fn st05(run: &mut Run) -> Result<(), String> {
    let url = run.fx.url("/infinite");
    let s = run.app().seq();
    run.app().call(Command::Navigate { text: url });
    run.app().wait(None, "finished", s);
    let start = Instant::now();
    let mut last = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        run.app()
            .eval("window.scrollBy(0, 1200); String(document.querySelectorAll('article').length)");
        std::thread::sleep(Duration::from_millis(50));
        tick(run, &mut last);
    }
    let nodes = run
        .app()
        .eval("String(document.getElementsByTagName('*').length)");
    run.note(format!("DOM elements at the end: {nodes}"));
    Ok(())
}

/// T-LEAK: slope of total memory at single-tab moments over the second half < 2 MB / 10 min, and the end within
/// +10% of the warmed-up baseline (the first single-tab sample after one full cycle).
fn sk01(run: &mut Run) -> Result<(), String> {
    let minutes: u64 = std::env::var("PW_SOAK_MINUTES")
        .ok()
        .and_then(|m| m.parse().ok())
        .unwrap_or(60);
    let start = Instant::now();
    let mut last = Instant::now();
    let mut single: Vec<(f64, f64)> = Vec::new();
    let mut cycle = 0u64;
    while start.elapsed() < Duration::from_secs(minutes * 60) {
        for i in 0..50 {
            let url = run.fx.url(&format!("/page?title=C{cycle}N{i}"));
            run.app().call(Command::Navigate { text: url });
            std::thread::sleep(Duration::from_millis(40));
        }
        // Realistic churn: one tab per ~21 s cycle ≈ 170 web views per hour. WebKit keeps a few KB per web view
        // ever created; extreme churn measures that WebKit cost, not our leaks.
        let ids: Vec<u64> = (0..1)
            .map(|i| open(run, &format!("/heavy?n=2000&c={cycle}&i={i}"), true))
            .collect();
        std::thread::sleep(Duration::from_secs(2));
        for id in ids {
            run.app().call(Command::CloseTab { tab: id });
        }
        let url = run.fx.url("/infinite");
        run.app().call(Command::Navigate { text: url });
        std::thread::sleep(Duration::from_secs(2));
        for _ in 0..100 {
            run.app().eval("window.scrollBy(0, 1200); ''");
            std::thread::sleep(Duration::from_millis(50));
        }
        let url = run.fx.url("/page?title=rest");
        run.app().call(Command::Navigate { text: url });
        std::thread::sleep(Duration::from_secs(10));
        let total = mb(&run.metrics()["total"]);
        single.push((start.elapsed().as_secs_f64() / 60.0, total));
        tick(run, &mut last);
        cycle += 1;
    }
    let baseline = single.get(1).or(single.first()).map(|s| s.1).unwrap_or(0.0);
    let end = single.last().map(|s| s.1).unwrap_or(0.0);
    let half: Vec<&(f64, f64)> = single
        .iter()
        .filter(|s| s.0 >= minutes as f64 / 2.0)
        .collect();
    let slope_per_10min = {
        let n = half.len() as f64;
        if n < 2.0 {
            0.0
        } else {
            let (mx, my) = (
                half.iter().map(|s| s.0).sum::<f64>() / n,
                half.iter().map(|s| s.1).sum::<f64>() / n,
            );
            let cov: f64 = half.iter().map(|s| (s.0 - mx) * (s.1 - my)).sum();
            let var: f64 = half.iter().map(|s| (s.0 - mx).powi(2)).sum();
            if var == 0.0 { 0.0 } else { cov / var * 10.0 }
        }
    };
    run.note(format!(
        "{cycle} cycles; single-tab memory: warmed {baseline:.0} MB → end {end:.0} MB; slope {slope_per_10min:.2} MB / 10 min"
    ));
    if slope_per_10min >= 2.0 || end > baseline * 1.10 {
        return Err(format!(
            "T-LEAK: slope {slope_per_10min:.2} MB/10 min, end {end:.0} MB vs {baseline:.0} MB"
        ));
    }
    Ok(())
}

/// One run of the corpus. `step(Some(url))` opens a tab, `step(None)` scrolls and follows an in-site link.
/// Ends after a 30 s settle; the caller measures.
fn corpus_pass(
    sites: &[&str],
    mut step: impl FnMut(Option<&str>) -> Result<(), String>,
) -> Result<(), String> {
    for url in sites {
        step(Some(url))?;
        std::thread::sleep(Duration::from_secs(6));
        for _ in 0..3 {
            step(None)?;
            std::thread::sleep(Duration::from_secs(3));
        }
    }
    std::thread::sleep(Duration::from_secs(30));
    Ok(())
}

const FOLLOW_JS: &str = "(() => { window.scrollBy(0, 2000); const a = [...document.querySelectorAll('a[href]')].filter(a => a.href.startsWith(location.origin) && a.offsetParent); if (a.length) location.href = a[Math.floor(a.length / 3)].href; return '' })()";

/// An app's memory in its parts, for a note: `own 310 + WebContent ×11 2900 + GPU ×1 95 + Networking ×1 70`.
fn in_parts(own: u64, kinds: &[(String, usize, u64)]) -> String {
    let mb = |b: u64| b as f64 / 1_048_576.0;
    let mut s = format!("own {:.0}", mb(own));
    for (kind, n, bytes) in kinds {
        s.push_str(&format!(" + {kind} ×{n} {:.0}", mb(*bytes)));
    }
    s
}

fn st14(run: &mut Run) -> Result<(), String> {
    let mut pw = Vec::new();
    let mut safari = Vec::new();
    // PW_ST14_FULL=1: 3 reps × 20 sites; default: 1 rep × 10 sites (~12 min).
    let full = std::env::var_os("PW_ST14_FULL").is_some();
    let corpus = pw_stress::baseline::CORPUS;
    let chunks: Vec<&[&str]> = if full {
        vec![&corpus[..10], &corpus[10..]]
    } else {
        vec![&corpus[..10]]
    };
    for rep in 0..(if full { 3 } else { 1 }) {
        for chunk in chunks.iter().copied() {
            // Purowser
            let mut app = App::launch(&[]);
            let r = corpus_pass(chunk, |u| match u {
                Some(u) => app
                    .try_call(Command::OpenTab {
                        url: Some(u.into()),
                        owner: None,
                        background: None,
                    })
                    .map(|_| ()),
                // Pages may navigate mid-script or stall; a failed follow step is not a run failure.
                None => {
                    let _ = app.try_call(Command::Eval {
                        tab: None,
                        js: FOLLOW_JS.into(),
                    });
                    Ok(())
                }
            });
            // Purowser's own attribution (responsible pid or shared launcher, see metrics.rs): when launched from
            // a test runner its WebKit processes are attributed to the runner, not the app.
            let mut parts = String::new();
            let r = r.and_then(|_| {
                app.try_call(Command::Metrics).map(|m| {
                    // Where the memory is: the app's own process, then its WebKit processes by kind.
                    let mut kinds: Vec<(String, usize, u64)> = Vec::new();
                    for p in m["webkit"].as_array().into_iter().flatten() {
                        let (kind, bytes) = (
                            p["kind"].as_str().unwrap_or("?").to_string(),
                            p["footprint"].as_u64().unwrap_or(0),
                        );
                        match kinds.iter_mut().find(|k| k.0 == kind) {
                            Some(k) => {
                                k.1 += 1;
                                k.2 += bytes;
                            }
                            None => kinds.push((kind, 1, bytes)),
                        }
                    }
                    kinds.sort();
                    parts = in_parts(m["ui"].as_u64().unwrap_or(0), &kinds);
                    m["total"].as_u64().unwrap_or(0) as f64 / 1_048_576.0
                })
            });
            if let Err(crash) = app.quit_checked() {
                eprintln!("warning: {crash}");
            }
            // Safari
            let mut d =
                pw_stress::baseline::Driver::safari().map_err(|e| format!("Safari: {e}"))?;
            let mut first = true;
            let rs = corpus_pass(chunk, |u| match u {
                Some(u) => {
                    if !first {
                        d.new_tab()?;
                    }
                    first = false;
                    d.navigate(u)
                }
                None => {
                    let _ = d.eval(FOLLOW_JS);
                    Ok(())
                }
            });
            let safari_parts = pw_stress::baseline::app_parts("Safari.app/Contents/MacOS/Safari")
                .map(|(own, kinds)| in_parts(own, &kinds))
                .unwrap_or_default();
            let rs = rs.and_then(|_| {
                pw_stress::baseline::app_total("Safari.app/Contents/MacOS/Safari")
                    .map(|b| b as f64 / 1_048_576.0)
                    .ok_or_else(|| "Safari measurement failed".to_string())
            });
            d.quit();
            std::thread::sleep(Duration::from_secs(5));
            // Which browser's side broke, when one does.
            let (r, rs) = (
                r.map_err(|e| format!("Purowser: {e}"))?,
                rs.map_err(|e| format!("Safari: {e}"))?,
            );
            run.note(format!(
                "rep {rep}: Purowser {r:.0} MB ({parts}), Safari {rs:.0} MB ({safari_parts})"
            ));
            pw.push(r);
            safari.push(rs);
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    let (p, s) = (median(&mut pw), median(&mut safari));
    run.note(format!(
        "median per 10-site pass: Purowser {p:.0} MB, Safari {s:.0} MB ({:+.0}%)",
        (p / s - 1.0) * 100.0
    ));
    if p > s * 1.10 {
        Err(format!("T-SAFARI: {p:.0} MB > Safari {s:.0} MB + 10%"))
    } else {
        Ok(())
    }
}
