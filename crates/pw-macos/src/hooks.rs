//! Test hook server (`--features test-hooks` only). Protocol: `pw-hooks`.
//!
//! A background thread reads JSON lines from a Unix socket; every command runs on the main thread via the main
//! dispatch queue. Asynchronous commands (eval, screenshot) reply through a channel; `wait` polls.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use objc2::MainThreadMarker;
use objc2::Message;
use objc2::msg_send;
use objc2_app_kit::NSApplication;
use pw_core::tabs::{Owner, TabId};
use pw_hooks::{Command, PATH_FILE, Request, Response};
use serde_json::{Value, json};

use crate::window::Shared;

type Reply = Result<Value, String>;

/// The hooks' socket, to take away at quit: it is outside the profile (a short path), where nothing else clears it.
static SOCKET: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// At quit: the socket goes (a browser ended at once leaves it; the test harness takes it then).
pub fn stop() {
    if let Some(socket) = SOCKET.get() {
        let _ = std::fs::remove_file(socket);
    }
}

pub fn start(profile: &Path) -> std::io::Result<()> {
    let socket = pw_hooks::socket_path(profile);
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    let _ = SOCKET.set(socket.clone());
    std::fs::write(profile.join(PATH_FILE), socket.to_string_lossy().as_bytes())?;
    eprintln!("[hooks] listening on {}", socket.display());
    std::thread::Builder::new()
        .name("pw-hooks".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let Ok(mut writer) = stream.try_clone() else {
                    continue;
                };
                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else { break };
                    let response = match serde_json::from_str::<Request>(&line) {
                        Ok(req) => {
                            let id = req.id;
                            let quit = matches!(req.command, Command::Quit);
                            let result = handle(req.command);
                            let r = to_response(id, result);
                            if quit {
                                let _ = writeln!(
                                    writer,
                                    "{}",
                                    serde_json::to_string(&r).unwrap_or_default()
                                );
                                on_main(|mtm| {
                                    NSApplication::sharedApplication(mtm).terminate(None);
                                    Ok(Value::Null)
                                })
                                .ok();
                                return;
                            }
                            r
                        }
                        Err(e) => to_response(0, Err(format!("bad request: {e}"))),
                    };
                    if writeln!(
                        writer,
                        "{}",
                        serde_json::to_string(&response).unwrap_or_default()
                    )
                    .is_err()
                    {
                        break;
                    }
                }
            }
        })?;
    Ok(())
}

fn to_response(id: u64, result: Reply) -> Response {
    match result {
        Ok(result) => Response {
            id,
            ok: true,
            result,
            error: None,
        },
        Err(e) => Response {
            id,
            ok: false,
            result: Value::Null,
            error: Some(e),
        },
    }
}

/// Runs `f` on the main thread and waits for its result (on this background thread only).
fn on_main(f: impl FnOnce(MainThreadMarker) -> Reply + Send + 'static) -> Reply {
    let (tx, rx) = mpsc::channel();
    dispatch2::DispatchQueue::main().exec_async(move || {
        let mtm = MainThreadMarker::new().expect("main thread");
        let _ = tx.send(f(mtm));
    });
    rx.recv_timeout(Duration::from_secs(30))
        .map_err(|_| "main thread did not respond within 30 s".to_string())?
}

/// Like `on_main`, but `f` replies later through the sender (async WebKit completions).
fn on_main_async(
    timeout: Duration,
    f: impl FnOnce(MainThreadMarker, mpsc::Sender<Reply>) + Send + 'static,
) -> Reply {
    let (tx, rx) = mpsc::channel();
    dispatch2::DispatchQueue::main().exec_async(move || {
        let mtm = MainThreadMarker::new().expect("main thread");
        f(mtm, tx);
    });
    rx.recv_timeout(timeout)
        .map_err(|_| format!("no reply within {} ms", timeout.as_millis()))?
}

/// What is chosen in the next menu a toolbar button opens (`Command::PickFromMenu`), and what came of it.
struct MenuPick {
    title: String,
    open: Duration,
    chosen: Option<Result<(), String>>,
}

thread_local! {
    static MENU_PICK: std::cell::RefCell<Option<MenuPick>> = const { std::cell::RefCell::new(None) };
}

/// Stands in for `menu` on the screen, inside the call that opens it. An expected pick is chosen once the menu has been
/// open for its time, the run loop turning meanwhile as it does under an open menu. With none expected, a test's menu
/// closes unchanged (`false`: no test, the menu opens).
pub fn plays_menu(menu: &objc2_app_kit::NSMenu) -> bool {
    use objc2_foundation::{NSDate, NSRunLoop};
    let pick = MENU_PICK.with(|p| {
        let p = p.borrow();
        p.as_ref()
            .filter(|p| p.chosen.is_none())
            .map(|p| (p.title.clone(), p.open))
    });
    let Some((title, open)) = pick else {
        return crate::app::background_mode();
    };
    let until = Instant::now() + open;
    while Instant::now() < until {
        let turned = NSRunLoop::mainRunLoop().runMode_beforeDate(
            unsafe { objc2_app_kit::NSEventTrackingRunLoopMode },
            &NSDate::dateWithTimeIntervalSinceNow(0.02),
        );
        if !turned {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    menu.update();
    let index = menu
        .itemArray()
        .iter()
        .position(|i| i.title().to_string() == title && i.isEnabled());
    if let Some(i) = index {
        menu.performActionForItemAtIndex(i as isize);
    }
    let chosen = index.map(|_| ()).ok_or_else(|| {
        let items: Vec<String> = menu
            .itemArray()
            .iter()
            .map(|i| format!("{}{}", i.title(), if i.isEnabled() { "" } else { " (off)" }))
            .collect();
        format!("no item {title:?} to choose in the menu: {items:?}")
    });
    MENU_PICK.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            p.chosen = Some(chosen);
        }
    });
    true
}

/// Presses `control` in the window at `window` and answers the menu it opens with `title`.
fn pick_from_menu(
    mtm: MainThreadMarker,
    window: usize,
    control: &str,
    title: String,
    open: Duration,
) -> Reply {
    // Borrowed only to find the button, as for `Click`.
    let (button, window) = {
        let w = crate::app::with_state(|s| s.windows.get(window).cloned())
            .flatten()
            .ok_or_else(|| format!("no window {window}"))?;
        let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
        let button = w
            .control(control)
            .ok_or_else(|| format!("unknown control {control}"))?;
        (button, w.ns_window().retain())
    };
    // The window a person presses in is the key one (with none, the window's own commands can't be chosen).
    crate::unseen::play_key(mtm, &window);
    MENU_PICK.with(|p| {
        *p.borrow_mut() = Some(MenuPick {
            title,
            open,
            chosen: None,
        });
    });
    unsafe { button.performClick(None) };
    MENU_PICK
        .with(|p| p.borrow_mut().take())
        .and_then(|p| p.chosen)
        .unwrap_or_else(|| Err(format!("{control} opened no menu")))
        .map(|()| Value::Null)
}

fn inspector(tab: Option<u64>, action: &str) -> Reply {
    let (verb, about) = action.split_once(':').unwrap_or((action, ""));
    let about = about.to_string();
    let at = |s: &str| -> Option<(f64, f64)> {
        let (x, y) = s.split_once(',')?;
        Some((x.parse().ok()?, y.parse().ok()?))
    };
    let in_panel = |js: String| {
        on_main_async(Duration::from_secs(15), move |mtm, tx| {
            let answer = tx.clone();
            let called = target_window(mtm).and_then(|w| {
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.inspector_eval(&js, move |r| {
                    let _ = answer.send(r.map(Value::String));
                });
                Ok(())
            });
            if let Err(e) = called {
                let _ = tx.send(Err(e));
            }
        })
    };
    let quoted = || serde_json::to_string(&about).unwrap_or_default();
    match verb {
        "toggle" => {
            return with_window(|w| {
                w.toggle_inspector();
                Ok(Value::Null)
            });
        }
        "state" => return with_window(|w| Ok(w.inspector_state())),
        "enters" => return with_window(|w| Ok(json!(w.inspector_enters()))),
        "told" => {
            let text = in_panel("window.pwInspector.told()".into())?;
            return serde_json::from_str(text.as_str().unwrap_or_default())
                .map_err(|e| e.to_string());
        }
        "press" => return in_panel(format!("window.pwInspector.press({})", quoted())),
        "search" => return in_panel(format!("window.pwInspector.search({}), 0", quoted())),
        "eval" => return in_panel(about),
        "place" => {
            let node = about.parse().map_err(|_| "a number".to_string())?;
            return with_window(move |w| Ok(json!(w.inspected_place(node))));
        }
        "over" => {
            let at = at(&about);
            return with_window(move |w| {
                w.inspector_point(at);
                Ok(Value::Null)
            });
        }
        "keep" => {
            let (x, y) = at(&about).ok_or("a point")?;
            return with_window(move |w| {
                w.inspector_press(x, y);
                Ok(Value::Null)
            });
        }
        "option" => {
            return with_window(move |w| {
                w.inspector_option(about == "on");
                Ok(Value::Null)
            });
        }
        "move" => {
            let (x, y) = at(&about).ok_or("a point")?;
            return on_main(move |mtm| {
                use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
                let window = {
                    let w = target_window(mtm)?;
                    let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                    w.ns_window().retain()
                };
                let h = window
                    .contentView()
                    .map(|v| v.bounds().size.height)
                    .unwrap_or(0.0);
                let now = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
                let ev = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    NSEventType::MouseMoved, objc2_foundation::NSPoint::new(x, h - y), NSEventModifierFlags::empty(), now, window.windowNumber(), None, 0, 0, 0.0,
                )
                .ok_or("could not create event")?;
                NSApplication::sharedApplication(mtm).sendEvent(&ev);
                Ok(Value::Null)
            });
        }
        _ => {}
    }
    let (tx, rx) = mpsc::channel();
    on_main(move |mtm| {
        let w = target_window(mtm)?;
        let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
        let tab = tab.map(TabId).or(w.active_tab()).ok_or("no tab")?;
        let owner = match w.tab_owner(tab) {
            Some(Owner::Agent(a)) => Some(a),
            _ => None,
        };
        let _ = tx.send((crate::control::page_id(w.id(), tab), owner));
        Ok(Value::Null)
    })?;
    let (page, owner) = rx.recv().map_err(|e| e.to_string())?;
    match verb {
        "look" => crate::control::look::look(&page, owner.as_deref())
            .map_err(|e| e.message)
            .and_then(|l| serde_json::to_value(l).map_err(|e| e.to_string())),
        "steps" => {
            let (rows, work) = crate::control::steps::rows(&page);
            Ok(json!({ "rows": rows, "work": work }))
        }
        "show" => {
            // A step's id, and which side of it: `12,after`.
            let (id, side) = about.split_once(',').ok_or("a step and a side")?;
            let id = id.parse().map_err(|_| "a number".to_string())?;
            let shown = crate::control::steps::show(&page, id, side == "after");
            // Its picture by what it holds: two of one page are the same when nothing on them differs.
            let picture = shown
                .as_ref()
                .and_then(|s| s.scene.as_ref()?.picture.as_ref())
                .map(|p| {
                    use std::hash::{DefaultHasher, Hash, Hasher};
                    let mut hash = DefaultHasher::new();
                    p.hash(&mut hash);
                    let begins: String = p.iter().take(4).map(|b| format!("{b:02x}")).collect();
                    json!({ "bytes": p.len(), "begins": begins, "hash": format!("{:x}", hash.finish()) })
                });
            let mut shown = json!(shown);
            if let Some(o) = shown.as_object_mut() {
                o.insert("picture".into(), json!(picture));
            }
            Ok(shown)
        }
        other => Err(format!("unknown inspector action {other:?}")),
    }
}

/// The window commands act on: the key window, else the first one.
fn target_window(mtm: MainThreadMarker) -> Result<Shared, String> {
    crate::app::key_window(mtm)
        .or_else(|| crate::app::with_state(|s| s.windows.first().cloned()).flatten())
        .ok_or_else(|| "no window".to_string())
}

fn owner(s: Option<&str>) -> Owner {
    match s.and_then(|s| s.strip_prefix("agent:")) {
        Some(name) => Owner::Agent(name.to_string()),
        None => Owner::Human,
    }
}

fn with_window(
    f: impl FnOnce(&mut crate::window::BrowserWindow) -> Reply + Send + 'static,
) -> Reply {
    on_main(move |mtm| {
        let w = target_window(mtm)?;
        let mut w = w.try_borrow_mut().map_err(|_| "window busy".to_string())?;
        f(&mut w)
    })
}

fn handle(command: Command) -> Reply {
    match command {
        Command::Ping => Ok(json!("pong")),
        Command::State => on_main(|mtm| Ok(state(mtm))),
        Command::OpenTab {
            url,
            owner: o,
            background,
        } => with_window(move |w| {
            let resolved = url
                .as_deref()
                .and_then(|u| pw_core::input::resolve(u, pw_core::input::DEFAULT_SEARCH));
            let id = w.open_tab(
                owner(o.as_deref()),
                resolved.as_ref().map(|r| r.url()),
                !background.unwrap_or(false),
            );
            Ok(json!({ "tab": id.0 }))
        }),
        Command::Navigate { text } => with_window(move |w| {
            w.navigate(&text);
            Ok(Value::Null)
        }),
        Command::Back => with_window(|w| {
            w.go_back();
            Ok(Value::Null)
        }),
        Command::Forward => with_window(|w| {
            w.go_forward();
            Ok(Value::Null)
        }),
        Command::Reload => with_window(|w| {
            w.reload();
            Ok(Value::Null)
        }),
        Command::Stop => with_window(|w| {
            w.stop();
            Ok(Value::Null)
        }),
        Command::SelectTab { tab } => with_window(move |w| {
            w.select_tab(TabId(tab));
            Ok(Value::Null)
        }),
        Command::CloseTab { tab } => with_window(move |w| {
            w.close_tab(TabId(tab));
            Ok(Value::Null)
        }),
        Command::ReopenClosedTab => with_window(|w| {
            w.reopen_closed_tab();
            Ok(Value::Null)
        }),
        Command::ForkTab { tab, owner: o } => with_window(move |w| {
            let id = w
                .fork_tab(TabId(tab), owner(o.as_deref()))
                .ok_or("tab has no page to fork")?;
            Ok(json!({ "tab": id.0 }))
        }),
        Command::Wait {
            tab,
            kind,
            after,
            timeout_ms,
        } => {
            let deadline = Instant::now() + Duration::from_millis(timeout_ms.unwrap_or(10_000));
            loop {
                let kind_c = kind.clone();
                // Errors (no window yet during launch, window busy) are retried until the deadline.
                let found = with_window(move |w| {
                    let tab = tab.map(TabId).or(w.active_tab()).ok_or("no tab")?;
                    let snap = w
                        .tab_snapshots()
                        .into_iter()
                        .find(|t| t.id == tab.0)
                        .ok_or("no such tab")?;
                    let hit = snap
                        .events
                        .iter()
                        .find(|e| e.seq > after && e.kind == kind_c)
                        .map(|e| e.seq);
                    Ok(json!(hit))
                })
                .unwrap_or(Value::Null);
                if !found.is_null() {
                    return Ok(json!({ "seq": found }));
                }
                if Instant::now() > deadline {
                    return Err(format!("timeout waiting for {kind}"));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        Command::EvalIsolated { tab, js } => {
            on_main_async(Duration::from_secs(15), move |mtm, tx| {
                let page = target_window(mtm).and_then(|w| {
                    let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                    let tab = tab.map(TabId).or(w.active_tab()).ok_or("no tab")?;
                    w.page_of(tab).ok_or_else(|| "tab has no page".to_string())
                });
                match page {
                    Ok(page) => page.call_isolated(&js, move |r| {
                        let _ = tx.send(r.map(Value::String));
                    }),
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            })
        }
        Command::CollectGarbage { tab } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            let tab = tab.map(TabId).or(w.active_tab()).ok_or("no tab")?;
            let page = w
                .page_of(tab)
                .ok_or_else(|| "tab has no page".to_string())?;
            Ok(json!(page.collect_garbage()))
        }),
        Command::Eval { tab, js } => on_main_async(Duration::from_secs(15), move |mtm, tx| {
            let page = target_window(mtm).and_then(|w| {
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                let tab = tab.map(TabId).or(w.active_tab()).ok_or("no tab")?;
                w.page_of(tab).ok_or_else(|| "tab has no page".to_string())
            });
            match page {
                Ok(page) => page.eval_gesture(&js, move |r| {
                    let _ = tx.send(r.map(Value::String));
                }),
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            }
        }),
        Command::TestClipboardText { set } => {
            on_main(move |_| Ok(Value::String(crate::clipboard::test_text(set.as_deref()))))
        }
        Command::TestTypingKeys { text } => on_main(move |_| {
            let map = crate::keyboard::typing_map().unwrap_or_default();
            Ok(Value::Array(
                text.chars()
                    .map(|c| {
                        map.get(&c).map_or(Value::Null, |k| {
                            serde_json::json!({ "code": k.code, "shift": k.shift, "option": k.option })
                        })
                    })
                    .collect(),
            ))
        }),
        Command::DragPasteboardTypes => on_main(move |_| {
            let pb = objc2_app_kit::NSPasteboard::pasteboardWithName(unsafe {
                objc2_app_kit::NSPasteboardNameDrag
            });
            let types: Vec<Value> = pb
                .types()
                .map(|t| t.iter().map(|x| Value::String(x.to_string())).collect())
                .unwrap_or_default();
            Ok(Value::Array(types))
        }),
        Command::InspectorConnected { tab } => on_main(move |mtm| {
            let page = target_window(mtm).and_then(|w| {
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                let tab = tab.map(TabId).or(w.active_tab()).ok_or("no tab")?;
                w.page_of(tab).ok_or_else(|| "tab has no page".to_string())
            })?;
            let connected: bool = unsafe {
                let insp: *mut objc2::runtime::AnyObject = msg_send![page.webview(), _inspector];
                !insp.is_null() && msg_send![insp, isConnected]
            };
            Ok(Value::Bool(connected))
        }),
        Command::InspectorEval { tab, js } => {
            on_main_async(Duration::from_secs(15), move |mtm, tx| {
                let page = target_window(mtm).and_then(|w| {
                    let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                    let tab = tab.map(TabId).or(w.active_tab()).ok_or("no tab")?;
                    w.page_of(tab).ok_or_else(|| "tab has no page".to_string())
                });
                let page = match page {
                    Ok(p) => p,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                };
                // SPI, test builds only.
                let frontend: Option<objc2::rc::Retained<objc2_web_kit::WKWebView>> = unsafe {
                    let insp: *mut objc2::runtime::AnyObject =
                        msg_send![page.webview(), _inspector];
                    if insp.is_null() {
                        let _ = tx.send(Err("no inspector".into()));
                        return;
                    }
                    let connected: bool = msg_send![insp, isConnected];
                    if !connected {
                        let _: () = msg_send![insp, connect];
                    }
                    msg_send![insp, inspectorWebView]
                };
                let Some(frontend) = frontend else {
                    let _ = tx.send(Err("no frontend yet".into()));
                    return;
                };
                let done = std::cell::Cell::new(Some(tx));
                let block = block2::RcBlock::new(
                    move |res: *mut objc2::runtime::AnyObject,
                          err: *mut objc2_foundation::NSError| {
                        let Some(tx) = done.take() else { return };
                        if let Some(e) = unsafe { err.as_ref() } {
                            let _ = tx.send(Err(e.localizedDescription().to_string()));
                            return;
                        }
                        let text = unsafe { res.as_ref() }.map(|r| {
                            let d: objc2::rc::Retained<objc2_foundation::NSString> =
                                unsafe { msg_send![r, description] };
                            d.to_string()
                        });
                        let _ = tx.send(Ok(Value::String(text.unwrap_or_default())));
                    },
                );
                unsafe {
                    frontend.evaluateJavaScript_completionHandler(
                        &objc2_foundation::NSString::from_str(&js),
                        Some(&block),
                    )
                };
            })
        }
        Command::KillWebProcess { tab } => with_window(move |w| {
            let tab = tab.map(TabId).or(w.active_tab()).ok_or("no tab")?;
            let page = w.page_of(tab).ok_or("tab has no page")?;
            // SPI, test builds only.
            let pid: i32 = unsafe { msg_send![page.webview(), _webProcessIdentifier] };
            if pid <= 0 {
                return Err("no web process".into());
            }
            unsafe { libc::kill(pid, libc::SIGKILL) };
            Ok(json!({ "pid": pid }))
        }),
        Command::WebProcess { tab } => with_window(move |w| {
            let tab = tab.map(TabId).or(w.active_tab()).ok_or("no tab")?;
            let page = w.page_of(tab).ok_or("tab has no page")?;
            Ok(json!(page.web_process_id().ok_or("no web process")?))
        }),
        Command::ClickPage {
            selector,
            modifiers,
        } => click_page(selector, modifiers.unwrap_or_default(), false),
        Command::HoverPage { selector } => click_page(selector, String::new(), true),
        Command::SetPolicy {
            accept_dialogs,
            prompt_text,
            files,
            open_external,
            downloads_dir,
        } => on_main(move |_| {
            crate::requests::set_auto_policy(Some(crate::requests::AutoPolicy {
                accept_dialogs: accept_dialogs.unwrap_or(false),
                prompt_text,
                files: files
                    .unwrap_or_default()
                    .into_iter()
                    .map(Into::into)
                    .collect(),
                open_external: open_external.unwrap_or(false),
            }));
            crate::requests::set_downloads_dir(downloads_dir.map(Into::into));
            Ok(Value::Null)
        }),
        Command::Suspend { tab } => with_window(move |w| {
            if w.suspend_tab(TabId(tab)) {
                Ok(Value::Null)
            } else {
                Err("tab can't be suspended (active, already suspended, or unknown)".into())
            }
        }),
        Command::SimulateMemoryPressure { level } => on_main(move |_| {
            let pressure = match level.as_str() {
                "high" => pw_core::suspend::Pressure::High,
                "warn" => pw_core::suspend::Pressure::Warn,
                "critical" => pw_core::suspend::Pressure::Critical,
                "normal" => pw_core::suspend::Pressure::Normal,
                other => return Err(format!("unknown level {other}")),
            };
            Ok(json!({ "suspended": crate::memory::apply(pressure) }))
        }),
        Command::Metrics => {
            // Sampling is safe off the main thread; it reads process info only.
            let m = crate::metrics::sample();
            let wd = &crate::metrics::WATCHDOG;
            use std::sync::atomic::Ordering::Relaxed;
            Ok(json!({
                "ui": m.ui,
                "total": m.total(),
                "webkit": m.webkit.iter().map(|p| json!({ "pid": p.pid, "kind": p.kind, "footprint": p.footprint })).collect::<Vec<_>>(),
                "stalls": {
                    "over_50": wd.over_50.load(Relaxed), "over_100": wd.over_100.load(Relaxed),
                    "over_250": wd.over_250.load(Relaxed), "max_ms": wd.max_ms.load(Relaxed),
                    "iterations": wd.iterations.load(Relaxed),
                },
                "released": { "pages": wd.released.load(Relaxed), "most_in_a_pass": wd.released_most.load(Relaxed) },
                "page_delegates": crate::page::delegates_alive(),
            }))
            .map(|mut v| {
                // The main thread's stack in the last stall over 250 ms, when there was one; and every stall's
                // length and first frames (`PUROWSER_STALL_SAMPLE_MS` samples shorter ones too).
                if let Some(stack) = crate::stall::last() {
                    v["stalls"]["last_stack"] = json!(stack);
                }
                let all = crate::stall::all();
                if !all.is_empty() {
                    v["stalls"]["stacks"] = json!(all
                        .iter()
                        .map(|(ms, frames)| json!({ "ms": ms, "frames": frames.iter().take(24).collect::<Vec<_>>() }))
                        .collect::<Vec<_>>());
                }
                v
            })
        }
        Command::StallMain { ms } => on_main(move |_| {
            std::thread::sleep(Duration::from_millis(ms));
            Ok(Value::Null)
        }),
        Command::ResetStalls => {
            crate::metrics::WATCHDOG.reset();
            crate::stall::reset();
            Ok(Value::Null)
        }
        Command::Key {
            key,
            modifiers,
            key_code,
        } => {
            // Key equivalents only reach an active app (as with a real keyboard), so this test command activates
            // it. Never in a run nobody watches: that took the user's keyboard from whatever they were doing,
            // for a window they can't see. There the window counts as key without the app coming forward.
            on_main(move |mtm| {
                let w = target_window(mtm)?;
                let window = w
                    .try_borrow()
                    .map_err(|_| "window busy".to_string())?
                    .ns_window()
                    .retain();
                if crate::unseen::on() {
                    crate::unseen::play_key(mtm, &window);
                } else {
                    #[allow(deprecated)]
                    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
                    window.makeKeyAndOrderFront(None);
                }
                Ok(Value::Null)
            })?;
            on_main(move |mtm| {
                use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
                let w = target_window(mtm)?;
                let window_number = w
                    .try_borrow()
                    .map_err(|_| "window busy".to_string())?
                    .ns_window()
                    .windowNumber();
                let mut flags = NSEventModifierFlags::empty();
                for (name, flag) in [
                    ("cmd", NSEventModifierFlags::Command),
                    ("shift", NSEventModifierFlags::Shift),
                    ("ctrl", NSEventModifierFlags::Control),
                    ("alt", NSEventModifierFlags::Option),
                ] {
                    if modifiers.split('+').any(|m| m == name) {
                        flags |= flag;
                    }
                }
                let chars = objc2_foundation::NSString::from_str(&key);
                let ev = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown, objc2_foundation::NSPoint::new(0.0, 0.0), flags, objc2_foundation::NSProcessInfo::processInfo().systemUptime(), window_number, None,
                &chars, &chars, false, key_code.unwrap_or(0),
            )
            .ok_or("could not create key event")?;
                NSApplication::sharedApplication(mtm).sendEvent(&ev);
                Ok(Value::Null)
            })
        }
        Command::Focus { control } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            if w.focus_control(&control) {
                Ok(Value::Null)
            } else {
                Err(format!("can't focus {control}"))
            }
        }),
        Command::DragInfo => with_window(|w| Ok(json!(w.drag_info()))),
        Command::BackingStores => with_window(|w| Ok(json!(w.backing_stores()))),
        Command::TypeAddress { text } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            w.address_bar().type_text(mtm, &text);
            Ok(Value::Null)
        }),
        Command::ToolbarEnd => with_window(|w| Ok(w.toolbar_end())),
        Command::PointAtSuggestion { row, press } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            Ok(json!(w.address_bar().point_at_suggestion(row, press)))
        }),
        Command::Log => on_main(|_| Ok(json!(crate::requests::log_entries()))),
        Command::Screenshot { path } => on_main_async(Duration::from_secs(15), move |mtm, tx| {
            let window = match target_window(mtm) {
                Ok(w) => w,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            };
            let w = window.borrow();
            w.capture_png(move |png| {
                let r = match png {
                    Some(bytes) => std::fs::write(&path, bytes)
                        .map(|_| Value::Null)
                        .map_err(|e| e.to_string()),
                    None => Err("capture failed".into()),
                };
                let _ = tx.send(r);
            });
        }),
        Command::TabCardShot { path } => on_main(move |_| {
            let png = crate::tab_card::png().ok_or_else(|| "no card shows".to_string())?;
            std::fs::write(&path, png)
                .map(|_| Value::Null)
                .map_err(|e| e.to_string())
        }),
        Command::Click { control } => on_main(move |mtm| {
            // Borrow only to find the button: clicking runs the real action, which borrows the window itself.
            let button = {
                let w = target_window(mtm)?;
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.control(&control)
                    .ok_or_else(|| format!("unknown control {control}"))?
            };
            if !button.isEnabled() {
                return Err(format!("control {control} is disabled"));
            }
            unsafe { button.performClick(None) };
            Ok(Value::Null)
        }),
        Command::SubmitAddress { text } => on_main(move |mtm| {
            // Release the borrow before typing: the submit handler borrows the window itself.
            let field = {
                let w = target_window(mtm)?;
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.address_bar().field()
            };
            crate::address::submit_as_typed(&field, &text);
            Ok(Value::Null)
        }),
        Command::AppClick { x, y } => on_main(move |mtm| {
            use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
            let page = {
                let w = target_window(mtm)?;
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.active_tab()
                    .and_then(|t| w.page_of(t))
                    .ok_or("no active page")?
            };
            let wv = page.webview();
            let page_window = wv.window().ok_or("page is not in a window")?;
            let h = wv.bounds().size.height;
            let local = if wv.isFlipped() { (x, y) } else { (x, h - y) };
            let in_page_window =
                wv.convertPoint_toView(objc2_foundation::NSPoint::new(local.0, local.1), None);
            // A real click there lands in the browser window, wherever the page is drawn from (watched through the
            // agent stage, which takes no mouse:).
            let window = target_window(mtm)?
                .try_borrow()
                .map_err(|_| "window busy".to_string())?
                .ns_window()
                .retain();
            let in_window =
                window.convertPointFromScreen(page_window.convertPointToScreen(in_page_window));
            // The user clicks in a window that is theirs. (One that isn't key takes a click only to become key.)
            crate::unseen::play_key(mtm, &window);
            for ty in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
                let ev = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    ty, in_window, NSEventModifierFlags::empty(), 0.0, window.windowNumber(), None, 0, 1, 1.0,
                )
                .ok_or("could not create event")?;
                NSApplication::sharedApplication(mtm).sendEvent(&ev);
            }
            Ok(Value::Null)
        }),
        Command::PageMenu { x, y, title } => on_main(move |mtm| {
            use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
            let page = {
                let w = target_window(mtm)?;
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.active_tab()
                    .and_then(|t| w.page_of(t))
                    .ok_or("no active page")?
            };
            let wv = page.webview();
            let window = wv.window().ok_or("page is not in a window")?;
            let h = wv.bounds().size.height;
            let local = if wv.isFlipped() { (x, y) } else { (x, h - y) };
            let in_window =
                wv.convertPoint_toView(objc2_foundation::NSPoint::new(local.0, local.1), None);
            crate::webview::pick_next_menu_item(title);
            for ty in [NSEventType::RightMouseDown, NSEventType::RightMouseUp] {
                let ev = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    ty, in_window, NSEventModifierFlags::empty(), 0.0, window.windowNumber(), None, 0, 1, 1.0,
                )
                .ok_or("could not create event")?;
                NSApplication::sharedApplication(mtm).sendEvent(&ev);
            }
            Ok(Value::Null)
        }),
        Command::SitePanel { press } => on_main(move |mtm| {
            {
                let w = target_window(mtm)?;
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.show_site_panel();
            }
            let texts = crate::site_panel::texts().ok_or("no site panel")?;
            if let Some(title) = press
                && !crate::site_panel::press(&title)
            {
                return Err(format!("no button {title:?} in {texts:?}"));
            }
            Ok(json!(texts))
        }),
        Command::SitePanelTexts => on_main(move |_| Ok(json!(crate::site_panel::texts()))),
        Command::SitePanelCut => on_main(move |_| {
            crate::site_panel::cut_texts()
                .map(|c| json!(c))
                .ok_or_else(|| "no site panel".into())
        }),
        Command::SitePanelPicture { path } => on_main(move |_| {
            let png = crate::site_panel::picture().ok_or("no site panel")?;
            std::fs::write(&path, png).map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }),
        Command::HasSheet => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            Ok(json!(w.has_sheet()))
        }),
        Command::VisibleWindows => on_main(move |_| Ok(json!(visible_windows()))),
        Command::HistoryMenu { back, pick } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let menu = w
                .try_borrow()
                .map_err(|_| "window busy".to_string())?
                .history_menu(back);
            let Some(menu) = menu else {
                return Ok(Value::Null);
            };
            let titles: Vec<String> = (0..menu.numberOfItems())
                .filter_map(|i| menu.itemAtIndex(i))
                .map(|i| i.title().to_string())
                .collect();
            if let Some(i) = pick {
                menu.performActionForItemAtIndex(i as isize);
            }
            Ok(json!(titles))
        }),
        Command::PageMenuTitles => {
            on_main(move |_| Ok(json!(crate::webview::picked_menu_titles())))
        }
        Command::PageMenuTree => on_main(move |_| Ok(json!(crate::webview::opened_menu()))),
        Command::MainMenuTree => on_main(move |mtm| {
            let menu = NSApplication::sharedApplication(mtm).mainMenu();
            Ok(json!(menu.map(|m| crate::webview::menu_tree(&m))))
        }),
        Command::MainMenuOpen { index } => on_main(move |mtm| {
            let bar = NSApplication::sharedApplication(mtm).mainMenu();
            let item = bar.and_then(|m| m.itemAtIndex(index as isize));
            let menu = item.and_then(|i| i.submenu()).ok_or("no such menu")?;
            crate::webview::open_and_close(&menu);
            add_window_places(mtm, &menu);
            crate::webview::look_again(&menu);
            Ok(Value::Null)
        }),
        Command::DownloadsPanel { action } => match action.as_str() {
            "open" => with_window(|w| {
                if !w.downloads_indicator_visible() {
                    return Err("the downloads button shows after the first download".into());
                }
                if !w.downloads_panel_open() {
                    w.toggle_downloads();
                }
                Ok(Value::Null)
            }),
            "close" => on_main(|_| {
                crate::downloads_panel::close();
                Ok(Value::Null)
            }),
            // Its own command, not part of `State`: reading the rows samples every running download.
            "state" => on_main(|_| Ok(crate::downloads_panel::hook_state())),
            a => {
                let a = a.to_string();
                on_main(move |_| {
                    if crate::downloads_panel::hook_action(&a) {
                        Ok(Value::Null)
                    } else {
                        Err(format!("unknown downloads panel action {a}"))
                    }
                })
            }
        },
        Command::HitTest { x, y } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            let window = w.ns_window();
            let content = window.contentView().ok_or("no content view")?;
            // From the frame view (the content view's superview): the title bar's views get their say too.
            let frame = unsafe { content.superview() }.ok_or("no frame view")?;
            let h = frame.bounds().size.height;
            let point = objc2_foundation::NSPoint::new(x, h - y);
            let hit = frame.hitTest(point).ok_or("nothing at that point")?;
            // The views it sits in, up to the frame view, and where it is.
            let mut chain = Vec::new();
            let mut up = unsafe { hit.superview() };
            while let Some(v) = up {
                chain.push(v.class().name().to_string_lossy().to_string());
                up = unsafe { v.superview() };
            }
            let f = hit.frame();
            let lights = w
                .ns_window()
                .standardWindowButton(objc2_app_kit::NSWindowButton::CloseButton)
                .map(|b| {
                    let r = b.convertRect_toView(b.bounds(), None);
                    [
                        r.origin.x,
                        h - r.origin.y - r.size.height,
                        r.size.width,
                        r.size.height,
                    ]
                });
            // Where the last one ends.
            let lights_end = w
                .ns_window()
                .standardWindowButton(objc2_app_kit::NSWindowButton::ZoomButton)
                .map(|b| {
                    let r = b.convertRect_toView(b.bounds(), None);
                    r.origin.x + r.size.width
                });
            Ok(json!({
                "lights": lights,
                "lights_end": lights_end,
                "class": hit.class().name().to_string_lossy(),
                "moves_window": hit.mouseDownCanMoveWindow(),
                "chain": chain,
                "frame": [f.origin.x, f.origin.y, f.size.width, f.size.height],
                "subviews": hit.subviews().len(),
            }))
        }),
        Command::TitleBarToolbar { shown } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            if shown {
                crate::window::show_title_bar_toolbar(w.ns_window());
            } else {
                crate::window::uncover_title_bar(w.ns_window());
            }
            Ok(Value::Null)
        }),
        Command::WindowClick {
            x,
            y,
            clicks,
            drag_to,
            drag_to_y,
            hold_ms,
        } => on_main(move |mtm| {
            use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
            let window = {
                let w = target_window(mtm)?;
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.ns_window().retain()
            };
            let h = window
                .contentView()
                .map(|v| v.bounds().size.height)
                .unwrap_or(0.0);
            let number = window.windowNumber();
            let event = move |ty, x: f64, y: f64| {
                NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    ty, objc2_foundation::NSPoint::new(x, h - y), NSEventModifierFlags::empty(), 0.0, number, None, 0, clicks.unwrap_or(1), 1.0,
                )
                .ok_or("could not create event")
            };
            let (end_x, end_y) = (drag_to.unwrap_or(x), drag_to_y.unwrap_or(y));
            let down = event(NSEventType::LeftMouseDown, x, y)?;
            let mut rest = Vec::new();
            if drag_to_y.is_some() {
                for step in 1..=6 {
                    let t = step as f64 / 6.0;
                    rest.push(event(
                        NSEventType::LeftMouseDragged,
                        x + (end_x - x) * t,
                        y + (end_y - y) * t,
                    )?);
                }
            } else if drag_to.is_some() {
                rest.push(event(NSEventType::LeftMouseDragged, end_x, y)?);
            }
            rest.push(event(NSEventType::LeftMouseUp, end_x, end_y)?);
            let app = NSApplication::sharedApplication(mtm);
            // Through the queue, as a real press comes: the event loop makes it the current event (controls look at
            // it), and a direct `sendEvent` wouldn't.
            app.postEvent_atStart(&down, false);
            match hold_ms {
                // The drag and release wait in the queue: a control that tracks the mouse after the press (a text
                // field, a window drag) finds them there instead of waiting for a real one.
                None => {
                    for e in &rest {
                        app.postEvent_atStart(e, false);
                    }
                }
                // Posted later by a timer that runs while the press is tracked (common modes).
                Some(ms) => {
                    let rest = std::cell::RefCell::new(rest);
                    let block = block2::RcBlock::new(
                        move |_t: std::ptr::NonNull<objc2_foundation::NSTimer>| {
                            let app = NSApplication::sharedApplication(mtm);
                            for e in rest.borrow_mut().drain(..) {
                                app.postEvent_atStart(&e, false);
                            }
                        },
                    );
                    let timer = unsafe {
                        objc2_foundation::NSTimer::timerWithTimeInterval_repeats_block(
                            ms as f64 / 1000.0,
                            false,
                            &block,
                        )
                    };
                    unsafe {
                        objc2_foundation::NSRunLoop::mainRunLoop()
                            .addTimer_forMode(&timer, objc2_foundation::NSRunLoopCommonModes)
                    };
                }
            }
            Ok(Value::Null)
        }),
        Command::TabLayout { layout, collapsed } => on_main(move |_| {
            let layout = pw_core::settings::TabLayout::parse(&layout)
                .ok_or_else(|| format!("unknown tab layout: {layout}"))?;
            let rail = collapsed.unwrap_or(crate::app::tab_layout().1);
            crate::app::set_tab_layout(layout, rail);
            Ok(Value::Null)
        }),
        Command::WindowSize { w, h, steps } => on_main(move |mtm| {
            let window = {
                let win = target_window(mtm)?;
                let win = win.try_borrow().map_err(|_| "window busy".to_string())?;
                win.ns_window().retain()
            };
            let start = window.frame();
            let n = steps.unwrap_or(1).max(1);
            for i in 1..=n {
                let t = i as f64 / n as f64;
                let size = objc2_foundation::NSSize::new(
                    start.size.width + (w - start.size.width) * t,
                    start.size.height + (h - start.size.height) * t,
                );
                // The top left stays put, as when the bottom right corner is dragged.
                let top = start.origin.y + start.size.height;
                let frame = objc2_foundation::NSRect::new(
                    objc2_foundation::NSPoint::new(start.origin.x, top - size.height),
                    size,
                );
                window.setFrame_display(frame, true);
            }
            Ok(Value::Null)
        }),
        Command::WindowScroll { x, y, dy } => on_main(move |mtm| {
            let window = {
                let w = target_window(mtm)?;
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.ns_window().retain()
            };
            let event = scroll_event(&window, x, y, dy).ok_or("could not make a scroll event")?;
            NSApplication::sharedApplication(mtm).sendEvent(&event);
            let at = event.locationInWindow();
            Ok(json!({
                "window": event.windowNumber(),
                "expected": window.windowNumber(),
                "x": at.x,
                "y": at.y,
                "dy": event.scrollingDeltaY(),
                "type": event.r#type().0,
            }))
        }),
        Command::BookmarkBarMenu { index, title } => on_main(move |mtm| {
            // The bookmark a right click on that button finds (the real lookup by position).
            let url = {
                let w = target_window(mtm)?;
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.bookmark_hit(index)
                    .ok_or("no bookmark under that button")?
            };
            let menu = crate::bookmark_menu::bookmark_menu(mtm, &url);
            let titles: Vec<String> = menu
                .itemArray()
                .iter()
                .map(|i| i.title().to_string())
                .collect();
            if let Some(title) = title {
                let i = titles
                    .iter()
                    .position(|t| *t == title)
                    .ok_or(format!("no item {title:?} in {titles:?}"))?;
                menu.performActionForItemAtIndex(i as isize);
            }
            Ok(json!(titles))
        }),
        Command::DropOnStrip { text } => with_window(move |w| {
            w.drop_on_strip(&text);
            Ok(Value::Null)
        }),
        Command::ClearData {
            history,
            site_data,
            cache,
            journal,
            range,
        } => on_main(move |mtm| {
            let range = crate::clear_data::Range::parse(&range).ok_or("unknown range")?;
            let what = crate::clear_data::What {
                history,
                site_data,
                cache,
                journal,
            };
            crate::clear_data::clear(mtm, what, range, || {});
            Ok(Value::Null)
        }),
        Command::SavePage { path } => with_window(move |w| {
            w.save_page(std::path::Path::new(&path));
            Ok(Value::Null)
        }),
        Command::OpenFile { path } => with_window(move |w| {
            w.open_file(std::path::Path::new(&path));
            Ok(Value::Null)
        }),
        Command::Developer { action } => with_window(move |w| match action.as_str() {
            "view_source" => {
                w.view_source();
                Ok(Value::Null)
            }
            "allow:on" | "allow:off" => {
                crate::app::set_web_inspector(action == "allow:on");
                Ok(Value::Null)
            }
            "show" => {
                w.show_web_inspector();
                Ok(Value::Null)
            }
            "squeeze" => {
                w.squeeze_shown_view();
                Ok(Value::Null)
            }
            "close" => {
                if let Some(p) = w.active_tab().and_then(|t| w.page_of(t)) {
                    p.close_inspector();
                }
                Ok(Value::Null)
            }
            // The console takes the keys: the inspector's own view becomes the window's first responder.
            "console" => {
                if let Some(p) = w.active_tab().and_then(|t| w.page_of(t)) {
                    p.focus_inspector_console();
                }
                if let Some(content) = w.ns_window().contentView() {
                    let page = w.active_tab().and_then(|t| w.page_of(t));
                    let mut stack = vec![content];
                    while let Some(v) = stack.pop() {
                        let is_web: bool = unsafe {
                            objc2::msg_send![&*v, isKindOfClass: <objc2_web_kit::WKWebView as objc2::ClassType>::class()]
                        };
                        let ours = page.as_ref().is_some_and(|p| {
                            std::ptr::eq(
                                std::ptr::from_ref::<objc2_app_kit::NSView>(&v),
                                std::ptr::from_ref(&**p.webview()).cast(),
                            )
                        });
                        if is_web && !ours {
                            w.ns_window().makeFirstResponder(Some(&v));
                            break;
                        }
                        stack.extend(v.subviews().iter());
                    }
                }
                Ok(Value::Null)
            }
            "state" => Ok(json!({
                "first_responder": w.ns_window().firstResponder().map(|r| {
                    let view: Option<&objc2_app_kit::NSView> = r.downcast_ref();
                    json!({
                        "class": r.class().name().to_string_lossy().to_string(),
                        "in_window": view.is_none_or(|v| v.window().is_some()),
                    })
                }),
                "page_view": w.shown_view(),
                "allowed": crate::app::web_inspector_allowed(),
                "inspectable": w.active_inspectable(),
                "inspector": { "shown": w.active_inspector().0, "docked": w.active_inspector().1 },
                "visible_windows": objc2_app_kit::NSApplication::sharedApplication(objc2::MainThreadMarker::new().expect("main"))
                    .windows().iter().filter(|x| x.isVisible()).map(|x| x.title().to_string()).collect::<Vec<_>>(),
            })),
            other => Err(format!("unknown developer action: {other}")),
        }),
        Command::AddressMenu { action, clipboard } => with_window(move |w| {
            crate::address::set_test_clipboard(clipboard);
            let field = w.address_bar().field();
            match action.as_str() {
                "titles" => Ok(json!(crate::address::menu_titles_for(&field))),
                "editor_open" => {
                    let menu = crate::address::editor_menu(&field).ok_or("no menu")?;
                    crate::webview::open_and_close(&menu);
                    Ok(Value::Null)
                }
                "editor_menu" => {
                    let menu = crate::address::editor_menu(&field);
                    Ok(json!(menu.map(|m| crate::webview::menu_tree(&m))))
                }
                "paste_and_go" => Ok(json!(crate::address::paste_and_go(&field))),
                other => Err(format!("unknown address menu action: {other}")),
            }
        }),
        Command::HistoryPages { query } => on_main(move |_| {
            let titles = crate::app::with_state(|s| s.history.recent(&query, 5000))
                .unwrap_or_default()
                .into_iter()
                .map(|e| e.title)
                .collect::<Vec<_>>();
            Ok(json!(titles))
        }),
        Command::ShowPage { page } => on_main(move |mtm| {
            crate::app::show_internal_page(mtm, &format!("purowser://{page}"));
            Ok(Value::Null)
        }),
        Command::InternalPages => Ok(json!(crate::internal_pages::names())),
        Command::ShowHistory => on_main(move |mtm| {
            crate::app::show_internal_page(mtm, crate::internal_pages::HISTORY);
            Ok(Value::Null)
        }),
        Command::AnswerSheet { button } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            let window = w.ns_window();
            let sheet = window.attachedSheet().ok_or("no sheet")?;
            window.endSheet_returnCode(
                &sheet,
                objc2_app_kit::NSAlertFirstButtonReturn + button as isize,
            );
            Ok(Value::Null)
        }),
        Command::SignalPage { tab, stop } => {
            with_window(move |w| Ok(json!(w.signal_page(pw_core::tabs::TabId(tab), stop))))
        }
        Command::Notifications { action } => on_main(move |_| {
            if action == "delivered" {
                return Ok(crate::notifications::hook_delivered());
            }
            match action
                .strip_prefix("click:")
                .and_then(|n| n.parse::<usize>().ok())
            {
                Some(n) => Ok(json!(crate::notifications::hook_click(n))),
                None => Err(format!("unknown notifications action: {action}")),
            }
        }),
        Command::Approvals { action } => on_main(move |mtm| match action.as_str() {
            "state" => {
                let st = crate::internal_settings::state();
                let mut all = serde_json::Map::new();
                for a in st["approvals"].as_array().into_iter().flatten() {
                    all.insert(
                        a["name"].as_str().unwrap_or_default().to_string(),
                        json!({ "answer": a["answer"], "enabled": a["fixed"] == false }),
                    );
                }
                Ok(json!({ "approvals": all }))
            }
            other => match other.strip_prefix("pick:").and_then(|p| p.split_once('=')) {
                // As the page's menu would: the same route.
                Some((name, answer)) => Ok(crate::internal_settings::set(
                    mtm,
                    &json!({ "setting": "approval", "name": name, "value": answer }),
                )),
                None => Err(format!("unknown approvals action: {other}")),
            },
        }),
        Command::Passwords { action } => {
            if let Some(a) = action.strip_prefix("page:") {
                let a = a.to_string();
                return on_main(move |mtm| match a.as_str() {
                    "open" => {
                        crate::app::show_internal_page(mtm, "purowser://passwords");
                        Ok(Value::Null)
                    }
                    other => crate::password_actions::hook(mtm, other),
                });
            }
            match action.as_str() {
                "list" => on_main(|_| {
                    Ok(json!(
                        crate::passwords::list("")
                            .into_iter()
                            .map(|s| json!({ "site": s.site, "username": s.username }))
                            .collect::<Vec<_>>()
                    ))
                }),
                // How often the key was asked for (with the Keychain, each one a question to the user).
                "keys:asked" => Ok(json!(crate::secret_key::test_asked())),
                // The key stand-in answers as a user who pressed Deny (or gives it again).
                "keys:deny" | "keys:allow" => {
                    crate::secret_key::test_deny(action == "keys:deny");
                    Ok(Value::Null)
                }
                "share:on" | "share:off" => {
                    let on = action == "share:on";
                    on_main(move |_| {
                        crate::app::set_share_passwords(on);
                        Ok(Value::Null)
                    })
                }
                _ => with_window(move |w| {
                    use crate::window::PasswordAnswer as A;
                    match action.as_str() {
                        "state" => Ok(w.password_state()),
                        "save" => Ok(json!(w.answer_password_offer(A::Save))),
                        "never" => Ok(json!(w.answer_password_offer(A::Never))),
                        "later" => Ok(json!(w.answer_password_offer(A::Later))),
                        "suggest" => Ok(json!(w.choose_suggest())),
                        other => match other.strip_prefix("fill:") {
                            Some(u) => Ok(json!(w.choose_fill(u))),
                            None => Err(format!("unknown passwords action: {other}")),
                        },
                    }
                }),
            }
        }
        Command::ExportPdf { path } => with_window(move |w| {
            if w.export_pdf(std::path::Path::new(&path)) {
                Ok(Value::Null)
            } else {
                Err("the print operation failed".into())
            }
        }),
        Command::TabTearOff { window, tab, onto } => on_main(move |_| {
            let windows = crate::app::with_state(|s| s.windows.clone()).unwrap_or_default();
            let source = windows.get(window).ok_or("no such window")?.clone();
            let at = match onto {
                Some(n) => windows
                    .get(n)
                    .ok_or("no such window")?
                    .try_borrow()
                    .map_err(|_| "window busy".to_string())?
                    .strip_screen_center()
                    .ok_or("no strip")?,
                None => {
                    let f = source
                        .try_borrow()
                        .map_err(|_| "window busy".to_string())?
                        .ns_window()
                        .frame();
                    objc2_foundation::NSPoint::new(
                        f.origin.x + f.size.width / 2.0,
                        f.origin.y + f.size.height / 3.0,
                    )
                }
            };
            source
                .try_borrow()
                .map_err(|_| "window busy".to_string())?
                .simulate_tear_off(pw_core::tabs::TabId(tab), at);
            Ok(Value::Null)
        }),
        Command::TabDrag { tab, by } => with_window(move |w| {
            w.drag_tab(tab, by);
            Ok(Value::Null)
        }),
        Command::Find { action } => with_window(move |w| {
            match action.as_str() {
                "open" => w.show_find(),
                "next" => w.find_step(false),
                "previous" => w.find_step(true),
                "selection" => w.use_selection_for_find(),
                "close" => w.close_find_from_hooks(),
                other => match other.strip_prefix("type:") {
                    Some(text) => w.type_find(text),
                    None => return Err(format!("unknown find action: {other}")),
                },
            }
            Ok(Value::Null)
        }),
        Command::SettingsPage { action } => on_main(move |mtm| match action.as_str() {
            "open" => {
                crate::app::show_internal_page(mtm, "purowser://settings");
                Ok(Value::Null)
            }
            "state" => Ok(crate::internal_settings::state()),
            // The Undo Import button of a profile (`import_undo:<id>`), as the page posts it.
            other if other.starts_with("import_undo:") => Ok(crate::internal_settings::post(
                "import_undo",
                &json!({ "id": &other["import_undo:".len()..] }),
            )
            .unwrap_or(Value::Null)),
            // The import button of a profile (`import:<id>`), as the page posts it.
            other if other.starts_with("import:") => Ok(crate::internal_settings::post(
                "import",
                &json!({ "id": &other["import:".len()..] }),
            )
            .unwrap_or(Value::Null)),
            other => match other.strip_prefix("set:").and_then(|p| p.split_once('=')) {
                // What the page posts: `true` / `false` for a switch, else the value's name.
                Some((key, value)) => {
                    let value = match value {
                        "true" => json!(true),
                        "false" => json!(false),
                        v => json!(v),
                    };
                    Ok(crate::internal_settings::set(
                        mtm,
                        &json!({ "setting": key, "value": value }),
                    ))
                }
                None => Err(format!("unknown settings action: {other}")),
            },
        }),
        Command::Theme {
            appearance,
            accent,
            tint,
        } => on_main(move |mtm| {
            use pw_core::settings::{Appearance, Swatch, parse};
            let swatch = |s: Option<String>| -> Result<Option<Option<Swatch>>, String> {
                match s.as_deref() {
                    None => Ok(None),
                    Some("none") => Ok(Some(None)),
                    Some(name) => Swatch::named(name)
                        .map(|s| Some(Some(s)))
                        .ok_or_else(|| format!("unknown swatch: {name}")),
                }
            };
            let appearance = match appearance.as_deref() {
                None => None,
                Some(name) => Some(
                    parse::<Appearance>(name)
                        .ok_or_else(|| format!("unknown appearance: {name}"))?,
                ),
            };
            crate::app::set_theme(mtm, appearance, swatch(accent)?, swatch(tint)?);
            Ok(Value::Null)
        }),
        Command::TabInk { tab } => with_window(move |w| {
            w.tab_strip()
                .ink_middles(TabId(tab))
                .ok_or_else(|| format!("no tab {tab}"))
        }),
        Command::NewTabButton { hover } => with_window(move |w| {
            if let Some(on) = hover {
                w.tab_strip().hover_new_tab(on);
            }
            Ok(w.tab_strip().new_tab_state())
        }),
        Command::BookmarkBarHover { index } => with_window(move |w| Ok(w.hover_bookmark(index))),
        Command::TabHover { tab } => with_window(move |w| {
            w.hover_tab(tab.map(TabId));
            Ok(Value::Null)
        }),
        Command::TabClose { tab } => on_main(move |mtm| {
            // Borrow only to find the button: pressing it runs the real action, which borrows the window itself.
            let button = {
                let w = target_window(mtm)?;
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.tab_strip()
                    .close_button(TabId(tab))
                    .ok_or_else(|| format!("no tab {tab}"))?
            };
            let pressed: objc2::runtime::Bool =
                unsafe { msg_send![&*button, accessibilityPerformPress] };
            Ok(json!(pressed.as_bool()))
        }),
        Command::TabMenu { tab, title } => on_main(move |mtm| {
            // Build the menu with the window borrowed, pick outside it: the item's action borrows the window.
            let menu = {
                let w = target_window(mtm)?;
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                w.tab_context_menu(TabId(tab)).ok_or("no such tab")?
            };
            let titles: Vec<String> = menu
                .itemArray()
                .iter()
                .map(|i| i.title().to_string())
                .collect();
            let index = titles
                .iter()
                .position(|t| *t == title)
                .ok_or(format!("no item {title:?} in {titles:?}"))?;
            menu.performActionForItemAtIndex(index as isize);
            Ok(json!(titles))
        }),
        Command::NetworkPanel {
            filter,
            select,
            screenshot,
        } => on_main(move |mtm| {
            crate::network_panel::test_drive(mtm, filter.as_deref(), select, screenshot.as_deref())
        }),
        Command::SetAgentSecret { text } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            if w.set_agent_secret(&text) {
                Ok(Value::Null)
            } else {
                Err("no secret request is shown".into())
            }
        }),
        Command::NotesField { field, text } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            w.notes_panel()
                .ok_or("the notes panel is not open")?
                .set_field(&field, &text);
            Ok(Value::Null)
        }),
        Command::NotesAction { action } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            let panel = w.notes_panel().ok_or("the notes panel is not open")?;
            if panel.action(&action) {
                Ok(Value::Null)
            } else {
                Err(format!("unknown action {action}"))
            }
        }),
        Command::TypeNotes { text } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            let panel = w.notes_panel().ok_or("the notes panel is not open")?;
            panel.insert(&text);
            Ok(Value::Null)
        }),
        Command::ExportRecording { format, name } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            let r = w.recording().ok_or("no recording in the shown tab")?;
            let format = match format.as_str() {
                "js" => pw_protocol::methods::ExportFormat::Js,
                _ => pw_protocol::methods::ExportFormat::Pytest,
            };
            let code =
                crate::control::recording_to_test(&r.entries, r.heading.as_deref(), format, &name);
            Ok(json!({ "code": code, "entries": r.entries, "heading": r.heading }))
        }),
        Command::PrivateWindow { action } => {
            let window = on_main(|_| {
                crate::app::with_state(|s| {
                    s.windows
                        .iter()
                        .rev()
                        .find(|w| w.try_borrow().is_ok_and(|w| w.is_private()))
                        .cloned()
                })
                .flatten()
                .map(|w| json!(w.borrow().id()))
                .ok_or_else(|| "no private window".to_string())
            })?
            .as_u64()
            .unwrap_or_default() as usize;
            let find = move || {
                crate::app::with_state(|s| {
                    s.windows
                        .iter()
                        .find(|w| w.try_borrow().is_ok_and(|w| w.id() == window))
                        .cloned()
                })
                .flatten()
                .ok_or_else(|| "the private window is gone".to_string())
            };
            if let Some(path) = action.strip_prefix("screenshot:") {
                let path = path.to_string();
                return on_main_async(Duration::from_secs(15), move |_, tx| {
                    let w = match find() {
                        Ok(w) => w,
                        Err(e) => {
                            let _ = tx.send(Err(e));
                            return;
                        }
                    };
                    let w = w.borrow();
                    w.capture_png(move |png| {
                        let _ = tx.send(match png {
                            Some(bytes) => std::fs::write(&path, bytes)
                                .map(|_| Value::Null)
                                .map_err(|e| e.to_string()),
                            None => Err("no picture".into()),
                        });
                    });
                });
            }
            if action == "passwords" {
                return on_main(move |_| {
                    let w = find()?;
                    let page = w.borrow().active_page().ok_or("no page")?;
                    Ok(json!(page.passwords_enabled()))
                });
            }
            if let Some(js) = action.strip_prefix("eval:") {
                let js = js.to_string();
                let (tx, rx) = std::sync::mpsc::channel();
                on_main(move |_| {
                    let w = find()?;
                    let page = w.borrow().active_page().ok_or("no page")?;
                    page.eval_gesture(&js, move |r| {
                        let _ = tx.send(r);
                    });
                    Ok(Value::Null)
                })?;
                let r = rx
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|_| "no answer".to_string())?;
                return r.map(Value::String).map_err(|e| e.to_string());
            }
            on_main(move |_| {
                let w = find()?;
                match action.as_str() {
                    "assistant" => w.borrow_mut().toggle_assistant_for_test(),
                    "inspector" => w.borrow_mut().toggle_inspector(),
                    "inspector_state" => return Ok(w.borrow().inspector_state()),
                    "close" => w.borrow().ns_window().performClose(None),
                    other => match other.strip_prefix("navigate:") {
                        Some(text) => w.borrow_mut().navigate(text),
                        None => return Err(format!("unknown private window action: {other}")),
                    },
                }
                Ok(Value::Null)
            })
        }
        Command::MenuAction { selector } => on_main(move |mtm| {
            let sel = objc2::runtime::Sel::register(
                &std::ffi::CString::new(selector).map_err(|e| e.to_string())?,
            );
            let sent = unsafe {
                NSApplication::sharedApplication(mtm).sendAction_to_from(sel, None, None)
            };
            if sent {
                Ok(Value::Null)
            } else {
                Err("no responder handled the action".into())
            }
        }),
        // Pressed from the run loop, as a mouse does it: under a block of the main queue the queue would stand still while
        // the menu is open.
        Command::PickFromMenu {
            window,
            control,
            title,
            open_ms,
        } => on_main_async(Duration::from_millis(open_ms + 10_000), move |mtm, tx| {
            crate::window::defer(move || {
                let open = Duration::from_millis(open_ms);
                let _ = tx.send(pick_from_menu(mtm, window, &control, title, open));
            });
        }),
        Command::MenuEntry { selector } => on_main(move |mtm| {
            let sel = objc2::runtime::Sel::register(
                &std::ffi::CString::new(selector).map_err(|e| e.to_string())?,
            );
            let bar = NSApplication::sharedApplication(mtm)
                .mainMenu()
                .ok_or("no menu bar")?;
            for menu in bar.itemArray().iter().filter_map(|i| i.submenu()) {
                let item = menu.itemArray().iter().find(|i| i.action() == Some(sel));
                if let Some(item) = item {
                    menu.update();
                    return Ok(json!({
                        "title": item.title().to_string(),
                        "enabled": item.isEnabled(),
                        "ticked": item.state() == 1,
                    }));
                }
            }
            Err("no entry in the menu bar has this action".into())
        }),
        Command::CoverWindow { cover } => on_main(move |mtm| {
            use objc2::MainThreadOnly;
            use objc2_app_kit::{NSBackingStoreType, NSColor, NSWindow, NSWindowStyleMask};
            thread_local! {
                static COVER: std::cell::OnceCell<objc2::rc::Retained<NSWindow>> = const { std::cell::OnceCell::new() };
            }
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            let target = w.ns_window();
            // A run nobody watches shows no curtain either: the desktop picture covers the window instead.
            if crate::unseen::on() {
                crate::unseen::cover(target, cover);
                return Ok(Value::Null);
            }
            COVER.with(|c| {
                let curtain = c.get_or_init(|| {
                    let curtain = unsafe {
                        NSWindow::initWithContentRect_styleMask_backing_defer(
                            NSWindow::alloc(mtm),
                            target.frame(),
                            NSWindowStyleMask::Borderless,
                            NSBackingStoreType::Buffered,
                            false,
                        )
                    };
                    unsafe { curtain.setReleasedWhenClosed(false) };
                    curtain.setOpaque(true);
                    curtain.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
                    curtain.setIgnoresMouseEvents(true);
                    curtain.setExcludedFromWindowsMenu(true);
                    curtain
                });
                if cover {
                    curtain.setFrame_display(target.frame(), true);
                    curtain.orderWindow_relativeTo(
                        objc2_app_kit::NSWindowOrderingMode::Above,
                        target.windowNumber(),
                    );
                } else {
                    curtain.orderOut(None);
                }
            });
            Ok(Value::Null)
        }),
        Command::ForgetRefusals => {
            crate::control::forget_refusals();
            Ok(Value::Null)
        }
        Command::AssistantScript { script } => on_main(move |_| {
            crate::assistant::set_script((!script.is_null()).then_some(script));
            Ok(Value::Null)
        }),
        Command::TestClipboardImage { png } => on_main(move |_| {
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(png)
                .map_err(|e| e.to_string())?;
            crate::clipboard::put_test_image(&bytes);
            Ok(Value::Null)
        }),
        Command::AssistantCall { js } => on_main_async(Duration::from_secs(15), move |mtm, tx| {
            let done = {
                let tx = tx.clone();
                move |r: Result<String, String>| {
                    let _ = tx.send(r.map(Value::String));
                }
            };
            let called = target_window(mtm).and_then(|w| {
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                let panel = w.assistant().ok_or("the assistant is closed")?;
                panel.call_async(&js, done);
                Ok(())
            });
            if let Err(e) = called {
                let _ = tx.send(Err(e));
            }
        }),
        Command::Inspector { tab, action } => inspector(tab, &action),
        Command::ScreenWatch => on_main(move |mtm| {
            let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
            let windows = app.windows();
            let full: Vec<Value> = windows
                .iter()
                .filter(|w| crate::app::is_webkit_full_screen(w))
                .map(|w| json!({"alpha": w.alphaValue(), "visible": w.isVisible(), "key": w.isKeyWindow()}))
                .collect();
            Ok(json!({
                "active": app.isActive(),
                "key": app.keyWindow().map(|w| w.class().name().to_string_lossy().into_owned()),
                "full_screen_style": windows.iter().any(|w| w.styleMask().contains(objc2_app_kit::NSWindowStyleMask::FullScreen)),
                "presentation": app.currentSystemPresentationOptions().0,
                "opaque": opaque_windows(),
                "webkit_full_screen": full,
            }))
        }),
        Command::PretendFullScreen { on } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            w.try_borrow_mut()
                .map_err(|_| "window busy".to_string())?
                .pretend_full_screen(on)?;
            Ok(Value::Null)
        }),
        Command::PageZoom { factor } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            w.try_borrow_mut()
                .map_err(|_| "window busy".to_string())?
                .zoom(Some(factor));
            Ok(Value::Null)
        }),
        Command::Pinch { steps, at } => on_main(move |mtm| {
            let w = target_window(mtm)?;
            let (window, view) = {
                let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
                let view = w.shown_webview().ok_or("no page shown")?;
                let window: objc2::rc::Retained<objc2_app_kit::NSWindow> = w.ns_window().retain();
                (window, view)
            };
            let n = steps.len();
            let mut read = Vec::new();
            for (i, delta) in steps.into_iter().enumerate() {
                // Began, Changed, Ended (Quartz's gesture phases).
                let phase = if i == 0 {
                    1
                } else if i + 1 == n {
                    4
                } else {
                    2
                };
                let event = magnify_event(&window, &view, delta, phase, at.unwrap_or((0.5, 0.5)))
                    .ok_or("no magnify event")?;
                read.push(serde_json::json!({ "type": event.r#type().0, "magnification": event.magnification(), "phase": event.phase().0 }));
                let view = view.clone();
                let send =
                    block2::RcBlock::new(move |_: std::ptr::NonNull<objc2_foundation::NSTimer>| {
                        let _: () = unsafe { msg_send![&*view, magnifyWithEvent: &*event] };
                    });
                unsafe {
                    objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(
                        0.03 * i as f64,
                        false,
                        &send,
                    );
                }
            }
            Ok(Value::Array(read))
        }),
        Command::Quit => Ok(Value::Null),
    }
}

/// A magnify event over `view` (at `at`: shares of its width and height from its top left): what a trackpad pinch
/// sends (a Quartz gesture event: zoom, `delta`, in gesture phase `phase`), placed on `window` (test hooks only).
fn magnify_event(
    window: &objc2_app_kit::NSWindow,
    view: &objc2_web_kit::WKWebView,
    delta: f64,
    phase: i64,
    at: (f64, f64),
) -> Option<objc2::rc::Retained<objc2_app_kit::NSEvent>> {
    #[allow(non_snake_case)]
    unsafe extern "C" {
        fn CGEventCreate(source: *const std::ffi::c_void) -> *mut std::ffi::c_void;
        fn CGEventSetType(event: *mut std::ffi::c_void, kind: u32);
        fn CGEventSetDoubleValueField(event: *mut std::ffi::c_void, field: u32, value: f64);
    }
    let b = view.bounds();
    // The web view is flipped: `at` from its top left is a point in its own coordinates.
    let mid = view.convertPoint_toView(
        objc2_foundation::NSPoint::new(b.size.width * at.0, b.size.height * at.1),
        None,
    );
    let on_screen = window.convertPointToScreen(mid);
    let screen_h = objc2_app_kit::NSScreen::screens(objc2::MainThreadOnly::mtm(window))
        .firstObject()?
        .frame()
        .size
        .height;
    let global = objc2_foundation::NSPoint::new(on_screen.x, screen_h - on_screen.y);
    unsafe {
        let cg = CGEventCreate(std::ptr::null());
        if cg.is_null() {
            return None;
        }
        // A gesture event (kCGSEventGesture), of the zoom kind (kIOHIDEventTypeZoom), its value and phase.
        CGEventSetType(cg, 29);
        CGEventSetIntegerValueField(cg, 110, 8);
        CGEventSetDoubleValueField(cg, 113, delta);
        CGEventSetIntegerValueField(cg, 132, phase);
        CGEventSetLocation(cg, global);
        CGEventSetIntegerValueField(cg, 91, window.windowNumber() as i64);
        CGEventSetIntegerValueField(cg, 92, window.windowNumber() as i64);
        let make: unsafe extern "C" fn(
            *const objc2::runtime::AnyClass,
            objc2::runtime::Sel,
            *mut std::ffi::c_void,
        ) -> *mut objc2_app_kit::NSEvent =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let event = make(objc2::class!(NSEvent), objc2::sel!(eventWithCGEvent:), cg);
        let event = objc2::rc::Retained::retain(event);
        CFRelease(cg);
        let event = event?;
        let can: bool =
            msg_send![&*event, respondsToSelector: objc2::sel!(_eventRelativeToWindow:)];
        if !can {
            return Some(event);
        }
        let placed: Option<objc2::rc::Retained<objc2_app_kit::NSEvent>> =
            msg_send![&*event, _eventRelativeToWindow: window];
        placed.or(Some(event))
    }
}

/// Finds the element's center via JS, then sends mouse down/up straight to the WKWebView (not via the window, so
/// the click is trusted and the window's key state is untouched —).
/// A click on the element matching `selector`, or (`hover`) the pointer moved onto it, with native events to the
/// page's web view.
fn click_page(selector: String, modifiers: String, hover: bool) -> Reply {
    let js = format!(
        "(() => {{ const e = document.querySelector({sel}); if (!e) return ''; e.scrollIntoView({{block:'center'}}); \
         const r = e.getBoundingClientRect(); return (r.left + r.width / 2) + ',' + (r.top + r.height / 2); }})()",
        sel = serde_json::to_string(&selector).unwrap_or_default()
    );
    let point = handle(Command::Eval { tab: None, js })?;
    let point = point.as_str().unwrap_or_default().to_string();
    // For a hover: the link the element is (or is in), as the page's own hit test names it.
    let link = if hover {
        let js = format!(
            "(() => {{ const e = document.querySelector({sel}); const a = e && e.closest('a[href]'); \
             return a ? a.href : ''; }})()",
            sel = serde_json::to_string(&selector).unwrap_or_default()
        );
        handle(Command::Eval { tab: None, js })?
            .as_str()
            .map(str::to_string)
    } else {
        None
    };
    let (x, y) = point
        .split_once(',')
        .and_then(|(x, y)| Some((x.parse::<f64>().ok()?, y.parse::<f64>().ok()?)))
        .ok_or_else(|| format!("no element matches {selector}"))?;
    on_main(move |mtm| {
        use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
        let page = {
            let w = target_window(mtm)?;
            let w = w.try_borrow().map_err(|_| "window busy".to_string())?;
            w.active_tab()
                .and_then(|t| w.page_of(t))
                .ok_or("no active page")?
        };
        let wv = page.webview();
        let window = wv.window().ok_or("page is not in a window")?;
        // CSS coordinates are top-left based; map them into the view's own coordinate system, then to the window.
        let h = wv.bounds().size.height;
        let local = if wv.isFlipped() { (x, y) } else { (x, h - y) };
        let in_window =
            wv.convertPoint_toView(objc2_foundation::NSPoint::new(local.0, local.1), None);
        let mut flags = NSEventModifierFlags::empty();
        if modifiers.contains("cmd") {
            flags |= NSEventModifierFlags::Command;
        }
        if modifiers.contains("shift") {
            flags |= NSEventModifierFlags::Shift;
        }
        if hover {
            // As the pointer itself would: WebKit drops a mouse-moved event in a window that doesn't take them (a
            // real pointer's come through the view's tracking area instead), and one older than the last it saw.
            window.setAcceptsMouseMovedEvents(true);
            let now = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
            let ev = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                NSEventType::MouseMoved, in_window, flags, now, window.windowNumber(), None, 0, 0, 0.0,
            )
            .ok_or("could not create event")?;
            window.makeFirstResponder(Some(wv));
            if crate::unseen::on() {
                // No pointer move reaches a page of an app that isn't the active one, by design here: neither
                // through the app nor handed to the web view, even with its window playing key (tried both). The
                // page is told what WebKit's hit test would tell it: the link there. So in such a run the test
                // covers the strip, not WebKit's callback (seen working with the app really active, and by hand).
                page.pointer_over(link.filter(|l| !l.is_empty()));
            } else {
                // Through the app, as a real move comes.
                NSApplication::sharedApplication(mtm).sendEvent(&ev);
            }
            return Ok(json!({ "x": x, "y": y }));
        }
        for ty in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
            let ev = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                ty, in_window, flags, 0.0, window.windowNumber(), None, 0, 1, 1.0,
            )
            .ok_or("could not create event")?;
            unsafe {
                if ty == NSEventType::LeftMouseDown {
                    let _: () = msg_send![wv, mouseDown: &*ev];
                } else {
                    let _: () = msg_send![wv, mouseUp: &*ev];
                }
            }
        }
        Ok(json!({ "x": x, "y": y }))
    })
}

/// The theme in force and the app's appearance (`null`: the system's).
fn theme_state(mtm: MainThreadMarker) -> Value {
    let (appearance, accent, tint) = crate::theme::current();
    let name = |s: Option<pw_core::settings::Swatch>| s.map(pw_core::settings::Swatch::name);
    let app = NSApplication::sharedApplication(mtm)
        .appearance()
        .map(|a| a.name().to_string());
    json!({
        "appearance": format!("{appearance:?}").to_lowercase(),
        "accent": name(accent),
        "tint": name(tint),
        "app": app,
    })
}

fn state(mtm: MainThreadMarker) -> Value {
    let key = crate::app::key_window(mtm);
    let windows: Vec<Value> = crate::app::with_state(|s| {
        s.windows
            .iter()
            .filter_map(|w| {
                let is_key = key.as_ref().is_some_and(|k| std::rc::Rc::ptr_eq(k, w));
                let w = w.try_borrow().ok()?;
                let tabs: Vec<Value> = w
                    .tab_snapshots()
                    .into_iter()
                    .map(|t| {
                        json!({
                            "id": t.id, "active": t.active, "owner": t.owner, "url": t.url, "title": t.title,
                            "loading": t.loading, "overlay": t.overlay, "game": t.game, "can_go_back": t.can_go_back,
                            "can_go_forward": t.can_go_forward, "live": t.live, "suspended": t.suspended, "pending": t.pending, "muted": t.muted, "pinned": t.pinned, "icon": w.tab_icon(pw_core::tabs::TabId(t.id)), "icon_href": w.tab_icon_href(pw_core::tabs::TabId(t.id)), "sound": w.sound_icon(t.id).map(|(kind, frame)| json!({ "kind": kind, "frame": frame })), "says": w.tab_says(t.id), "frame": w.tab_frame(t.id), "clips": w.tab_clips(t.id), "close_frame": w.close_frame(t.id), "sleep_icon": w.sleep_icon(t.id), "media_held": w.tab_media_held(pw_core::tabs::TabId(t.id)), "storage_access": w.tab_storage_access(pw_core::tabs::TabId(t.id)), "needs_you": w.tab_needs_you(pw_core::tabs::TabId(t.id)),
                            "events": t.events.iter().map(|e| json!([e.seq, e.kind])).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                let (name, collapsed, [strip, address, content]) = w.layout_frames();
                let layout = json!({ "tabs": name, "collapsed": collapsed, "strip": strip, "address": address, "content": content });
                let (find_open, find_text, find_count) = w.find_state();
                let find = json!({ "open": find_open, "text": find_text, "count": find_count });
                Some(json!({ "address": w.address_bar().text(), "address_secure": w.address_bar().secure(), "address_editing": w.address_bar().is_editing(), "address_selection": w.address_bar().selection(), "frame": { "w": w.ns_window().frame().size.width, "h": w.ns_window().frame().size.height, "x": w.ns_window().frame().origin.x, "y": w.ns_window().frame().origin.y }, "suggestions": w.address_bar().suggestion_urls(), "suggestion_kinds": w.address_bar().suggestion_kinds(), "suggestion_selected": w.address_bar().suggestion_selection().map(|(row, pointer)| json!({ "row": row, "pointer": pointer })), "suggestion_highlighted": w.address_bar().suggestion_highlighted(), "downloads_indicator": w.downloads_indicator_visible(), "tinted": w.tinted(), "solid": w.solid(), "find": find, "downloads_badge": w.download_badge_state().map(|(ring, fraction, tint)| json!({ "ring": ring, "fraction": fraction, "tint": tint })), "strip_layouts": w.strip_layouts(), "layout": layout, "sheet": w.sheet_tab().map(|t| t.0), "responder_tab": w.responder_tab().map(|t| t.0), "notes_open": w.notes_panel().is_some(), "site": w.active_site(), "agent_bar": w.agent_bar_text(), "agent_bar_shown_all": w.send_shown_all(), "agent_bar_buttons": w.agent_bar_buttons(), "link_shown": w.link_shown(), "page_view": w.shown_view(), "assistant": w.assistant().map(|a| json!({ "ready": a.ready(), "process": a.process(), "width": a.view().frame().size.width, "agent": w.assistant_modes().0, "yolo": w.assistant_modes().1 })), "watch": w.watch_state(), "memory_bar": w.memory_bar_text(), "hang_bar": w.hang_text(), "id": w.id(), "key": is_key, "occluded": !w.ns_window().occlusionState().contains(objc2_app_kit::NSWindowOcclusionState::Visible), "title": w.ns_window().title().to_string(), "private": w.is_private(), "chrome": w.chrome_shown(), "other_bookmarks_menu": w.other_bookmarks_menu_titles(&s.bookmarks), "new_tab_page": w.new_tab_page_state(), "plus_frame": w.plus_frame(), "movable": w.ns_window().isMovable(), "tabs": tabs }))
            })
            .collect()
    })
    .unwrap_or_default();
    // Note text is read after the window loop: the state is borrowed while windows are listed.
    let mut windows = windows;
    for w in windows.iter_mut() {
        let notes: Vec<Value> = w["site"]
            .as_str()
            .and_then(|site| {
                crate::app::with_state(|s| {
                    s.site_notes
                        .notes(site)
                        .iter()
                        .map(|n| json!({ "title": n.title, "tags": n.tags, "content": n.content }))
                        .collect()
                })
            })
            .unwrap_or_default();
        w["site_notes"] = json!(notes);
    }
    let bookmarks: Vec<String> =
        crate::app::with_state(|s| s.bookmarks.items().iter().map(|b| b.url.clone()).collect())
            .unwrap_or_default();
    {
        let downloads = crate::requests::download_status();
        json!({
            "seq": crate::window::last_event_seq(), "windows": windows, "seen_windows": crate::unseen::seen(mtm), "menus_shown": crate::unseen::menus_shown(), "menus_kept": crate::kept_menus::kept(), "kept_beeps": crate::unseen::kept_beeps(), "holds_keyboard": crate::unseen::holds_keyboard(mtm), "muted": crate::unseen::muted(), "bookmarks": bookmarks, "dock_badge": crate::app::dock_badge(),
            "app_active": NSApplication::sharedApplication(mtm).isActive(),
            // The interface's language, and the menu bar's titles as built in it.
            "ui_language": pw_i18n::language(),
            "menu_titles": NSApplication::sharedApplication(mtm).mainMenu().map(|m| {
                m.itemArray().iter().map(|i| i.title().to_string()).collect::<Vec<_>>()
            }),
            "activation_policy": NSApplication::sharedApplication(mtm).activationPolicy().0,
            "network_panel": crate::network_panel::state().map(|(visible, rows)| json!({"visible": visible, "rows": rows})),
            "popovers": { "site": crate::site_panel::popover_id(), "notes": crate::notes_panel::popover_id() },
            "tab_card": crate::tab_card::texts(),
            "tab_card_refreshes": crate::tab_card::refreshes(),
            "motion_allowed": crate::ui::motion_allowed(),
            "tab_card_fits": crate::tab_card::fits(),
            "usage_samples": crate::internal_usage::samples(),
            "theme": theme_state(mtm),
            "fades": crate::ui::fades_started(),
            "downloads": { "active": downloads.active, "last": downloads.last_finished.map(|p| p.to_string_lossy().into_owned()) },
            // WebKit's changes to what is typed, as it has them now (one state for every page).
            "typing_changes": crate::app::any_webview().map(|wv| crate::typing_changes::state(mtm, &wv).into_iter().collect::<std::collections::BTreeMap<_, _>>()),
        })
    }
}

/// This process's windows on screen with any alpha at all (a run nobody watches keeps every one at 0).
fn opaque_windows() -> usize {
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *mut AnyObject;
    }
    let raw = unsafe { CGWindowListCopyWindowInfo(1, 0) };
    let Some(list) = (unsafe {
        objc2::rc::Retained::from_raw(raw.cast::<NSArray<NSDictionary<NSString, AnyObject>>>())
    }) else {
        return 0;
    };
    let me = f64::from(std::process::id());
    let num = |d: &NSDictionary<NSString, AnyObject>, k: &str| -> f64 {
        d.objectForKey(&NSString::from_str(k))
            .and_then(|o| o.downcast::<NSNumber>().ok())
            .map_or(0.0, |n| n.doubleValue())
    };
    list.iter()
        .filter(|d| num(d, "kCGWindowOwnerPID") == me && num(d, "kCGWindowAlpha") > 0.0)
        .count()
}

/// This process's windows on screen and not fully transparent, as the window server lists them (menus, popovers and
/// panels included, which `NSApp.windows` may not list): layer and size.
fn visible_windows() -> Vec<String> {
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *mut AnyObject;
    }
    const ON_SCREEN_ONLY: u32 = 1;
    let raw = unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY, 0) };
    let Some(list) = (unsafe {
        objc2::rc::Retained::from_raw(raw.cast::<NSArray<NSDictionary<NSString, AnyObject>>>())
    }) else {
        return Vec::new();
    };
    let me = i64::from(std::process::id());
    let num = |d: &NSDictionary<NSString, AnyObject>, k: &str| -> f64 {
        d.objectForKey(&NSString::from_str(k))
            .and_then(|o| o.downcast::<NSNumber>().ok())
            .map_or(0.0, |n| n.doubleValue())
    };
    // In a run nobody watches every window is transparent (`unseen`): there, "on screen" is all that tells a window
    // that came up from one that didn't.
    let shows = |alpha: f64| alpha > 0.0 || crate::unseen::on();
    let mut out: Vec<String> = list
        .iter()
        .filter(|d| num(d, "kCGWindowOwnerPID") as i64 == me && shows(num(d, "kCGWindowAlpha")))
        .map(|d| {
            let size = d
                .objectForKey(&NSString::from_str("kCGWindowBounds"))
                .and_then(|o| o.downcast::<NSDictionary>().ok())
                .map(|b| {
                    // SAFETY: the window server's bounds are a dictionary of string keys to numbers.
                    let b: &NSDictionary<NSString, AnyObject> = unsafe { b.cast_unchecked() };
                    format!("{}x{}", num(b, "Width"), num(b, "Height"))
                })
                .unwrap_or_default();
            format!("layer={} {size}", num(&d, "kCGWindowLayer"))
        })
        .collect();
    out.sort();
    out
}

#[allow(non_snake_case)]
unsafe extern "C" {
    fn CGEventCreateScrollWheelEvent(
        source: *const std::ffi::c_void,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
        ...
    ) -> *mut std::ffi::c_void;
    fn CGEventSetLocation(event: *mut std::ffi::c_void, point: objc2_foundation::NSPoint);
    fn CGEventSetIntegerValueField(event: *mut std::ffi::c_void, field: u32, value: i64);
    fn CFRelease(cf: *const std::ffi::c_void);
}

/// A wheel event over `window` at `x`, `y` (content, top-left origin), `dy` points down: a Quartz event (AppKit makes
/// no scroll events itself) placed on that window.
fn scroll_event(
    window: &objc2_app_kit::NSWindow,
    x: f64,
    y: f64,
    dy: f64,
) -> Option<objc2::rc::Retained<objc2_app_kit::NSEvent>> {
    let content = window.contentView()?;
    let h = content.bounds().size.height;
    let in_window = content.convertPoint_toView(objc2_foundation::NSPoint::new(x, h - y), None);
    let on_screen = window.convertPointToScreen(in_window);
    let screen_h = objc2_app_kit::NSScreen::screens(objc2::MainThreadOnly::mtm(window))
        .firstObject()?
        .frame()
        .size
        .height;
    // Quartz's global coordinates start at the top left of the main screen.
    let global = objc2_foundation::NSPoint::new(on_screen.x, screen_h - on_screen.y);
    unsafe {
        // Pixel units; one wheel; negative is down.
        let cg = CGEventCreateScrollWheelEvent(std::ptr::null(), 0, 1, -(dy as i32));
        if cg.is_null() {
            return None;
        }
        CGEventSetLocation(cg, global);
        // The window under the pointer, and the one that can take it (kCGMouseEventWindowUnderMousePointer…).
        CGEventSetIntegerValueField(cg, 91, window.windowNumber() as i64);
        CGEventSetIntegerValueField(cg, 92, window.windowNumber() as i64);
        // Untyped: objc2 checks argument encodings, and a CGEventRef isn't one it knows.
        let make: unsafe extern "C" fn(
            *const objc2::runtime::AnyClass,
            objc2::runtime::Sel,
            *mut std::ffi::c_void,
        ) -> *mut objc2_app_kit::NSEvent =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let event = make(objc2::class!(NSEvent), objc2::sel!(eventWithCGEvent:), cg);
        // Autoreleased: retained for the caller.
        let event = objc2::rc::Retained::retain(event);
        CFRelease(cg);
        let event = event?;
        // Made outside the window server it belongs to no window: AppKit's own retargeting gives it this one (and a
        // location in it), as a real scroll over the window has (test hooks only; private).
        let can: bool =
            msg_send![&*event, respondsToSelector: objc2::sel!(_eventRelativeToWindow:)];
        if !can {
            return None;
        }
        let placed: Option<objc2::rc::Retained<objc2_app_kit::NSEvent>> =
            msg_send![&*event, _eventRelativeToWindow: window];
        placed
    }
}

/// What AppKit adds to the Window menu while it opens for a person (macOS 26), as it does it: item by item, the
/// submenu made whole and given to an item that is in the menu already. A menu that never opens (`kept_menus`) gets
/// none of it from AppKit.
fn add_window_places(mtm: MainThreadMarker, menu: &objc2_app_kit::NSMenu) {
    use objc2_app_kit::{NSMenu, NSMenuItem};
    const LATE: &[(&str, &str)] = &[
        ("Minimize All", "miniaturizeAll:"),
        ("Zoom All", "zoomAll:"),
        ("Fill", "_zoomFill:"),
        ("Center", "_zoomCenter:"),
        (
            "Remove Window from Set",
            "_removeWindowFromStageManagerSet:",
        ),
        ("Arrange in Front", "alternateArrangeInFront:"),
    ];
    const PLACES: &[(&str, &str)] = &[
        ("Halves", ""),
        ("Left", "_zoomLeft:"),
        ("Right", "_zoomRight:"),
        ("Top", "_zoomTop:"),
        ("Bottom", "_zoomBottom:"),
        ("", ""),
        ("Quarters", ""),
        ("Top Left", "_zoomTopLeft:"),
        ("Top Right", "_zoomTopRight:"),
        ("Bottom Left", "_zoomBottomLeft:"),
        ("Bottom Right", "_zoomBottomRight:"),
        ("", ""),
        ("Arrange", ""),
        ("Left & Right", "_zoomLeftAndRight:"),
        ("Left & Quarters", "_zoomLeftThreeUp:"),
        ("Right & Left", "_zoomRightAndLeft:"),
        ("Right & Quarters", "_zoomRightThreeUp:"),
        ("Top & Bottom", "_zoomTopAndBottom:"),
        ("Top & Quarters", "_zoomTopThreeUp:"),
        ("Bottom & Top", "_zoomBottomAndTop:"),
        ("Bottom & Quarters", "_zoomBottomThreeUp:"),
        ("Quarters", "_zoomQuarters:"),
        ("", ""),
        ("Return to Previous Size", "_zoomUntile:"),
    ];
    let has = |a: &str| {
        menu.itemArray()
            .iter()
            .any(|i| i.action().is_some_and(|s| s.name().to_string_lossy() == a))
    };
    if !has("performZoom:") || has("_zoomFill:") {
        return;
    }
    let made = |(title, action): &(&str, &str)| {
        if title.is_empty() {
            return NSMenuItem::separatorItem(mtm);
        }
        let item = NSMenuItem::new(mtm);
        item.setTitle(&objc2_foundation::NSString::from_str(title));
        if !action.is_empty() {
            let name = std::ffi::CString::new(*action).expect("no NUL");
            unsafe { item.setAction(Some(objc2::runtime::Sel::register(&name))) };
        }
        item
    };
    for late in LATE {
        menu.addItem(&made(late));
    }
    let parent = made(&("Move & Resize", ""));
    menu.addItem(&parent);
    for _ in 0..2 {
        let places = NSMenu::new(mtm);
        for place in PLACES {
            places.addItem(&made(place));
        }
        parent.setSubmenu(Some(&places));
    }
}
