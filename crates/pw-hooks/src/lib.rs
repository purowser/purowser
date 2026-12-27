//! Test hook protocol (test/debug builds only; never compiled into release builds).
//!
//! JSON lines over a Unix socket. Each request is `{"id": n, "cmd": "...", ...}`; each response is
//! `{"id": n, "ok": true, "result": ...}` or `{"id": n, "ok": false, "error": "..."}`.
//! The socket lives at a short path (`$TMPDIR/pw-<hash>.sock`, Unix socket paths ≤ 104 bytes);
//! the app writes that path to `<profile>/hooks.path`.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PATH_FILE: &str = "hooks.path";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    Ping,
    /// Windows, tabs, and the last event seq.
    State,
    /// `url: None` opens the new tab page. `owner`: "human" (default) or "agent:<name>".
    OpenTab {
        url: Option<String>,
        owner: Option<String>,
        background: Option<bool>,
    },
    /// Resolves `text` like the address bar (URL or search) in the active tab.
    Navigate {
        text: String,
    },
    Back,
    Forward,
    Reload,
    Stop,
    SelectTab {
        tab: u64,
    },
    CloseTab {
        tab: u64,
    },
    ReopenClosedTab,
    ForkTab {
        tab: u64,
        owner: Option<String>,
    },
    /// Waits for an event of `kind` (committed / finished / failed / crashed) on `tab` (active tab when absent)
    /// with a seq greater than `after`.
    Wait {
        tab: Option<u64>,
        kind: String,
        after: u64,
        timeout_ms: Option<u64>,
    },
    /// Evaluates JS in the page world of `tab` (active tab when absent). Test pages only.
    Eval {
        tab: Option<u64>,
        js: String,
    },
    /// Runs a function body in the browser's own world of `tab`'s page (where its helpers live); its string result.
    EvalIsolated {
        tab: Option<u64>,
        js: String,
    },
    /// Asks WebKit to collect JavaScript garbage in the page processes now (its call for tests). Whether this
    /// WebKit has the call.
    CollectGarbage {
        tab: Option<u64>,
    },
    /// spike: connects WebKit's Web Inspector to `tab`'s page (not shown) and evaluates `js` in the inspector
    /// frontend; an error until the frontend exists.
    InspectorEval {
        tab: Option<u64>,
        js: String,
    },
    /// The types on the system's shared drag pasteboard now.
    DragPasteboardTypes,
    /// The text on the test build's own clipboard (it never uses the user's); `set` puts text there first.
    TestClipboardText {
        set: Option<String>,
    },
    /// How typed text goes on this Mac's keyboard layout: for each character of `text`, the key code and whether
    /// Shift and Option are held (`null` where the layout has no key for it).
    TestTypingKeys {
        text: String,
    },
    /// Whether WebKit's Web Inspector is connected to `tab`'s page (never connects it).
    InspectorConnected {
        tab: Option<u64>,
    },
    /// Clicks the center of the first element matching `selector` in the active tab with trusted native mouse
    /// events (spike path). `modifiers`: "cmd", "shift", "cmd+shift".
    ClickPage {
        selector: String,
        modifiers: Option<String>,
    },
    /// Moves the pointer onto the center of the first element matching `selector` in the active tab, with a native
    /// mouse-moved event to the page.
    HoverPage {
        selector: String,
    },
    /// Answers dialogs, file choosers, and external-link prompts automatically instead of showing UI, and sends
    /// downloads to `downloads_dir`. `None` fields keep their defaults (dismiss, no files, refuse, ~/Downloads).
    SetPolicy {
        accept_dialogs: Option<bool>,
        prompt_text: Option<String>,
        files: Option<Vec<String>>,
        open_external: Option<bool>,
        downloads_dir: Option<String>,
    },
    /// The app's interaction log ("dialog:confirm:…", "download_finished:<path>", …).
    Log,
    /// Suspends a background tab (releases its web view, keeps history).
    Suspend {
        tab: u64,
    },
    /// Runs the sleep policy as if the system reported `level` ("warn" / "critical" / "normal"), or as if Purowser's pages were
    /// over their memory budget ("high").
    SimulateMemoryPressure {
        level: String,
    },
    /// Memory (UI + attributed WebKit processes) and watchdog counters.
    Metrics,
    /// Blocks the main thread for `ms` (watchdog self-test).
    StallMain {
        ms: u64,
    },
    /// Clears the watchdog counters.
    ResetStalls,
    /// Sends a key-down event through `NSApp.sendEvent:` (menu key equivalents, ⌘1–⌘9). `key` is the character
    /// (e.g. "t", "1", "\t"); `modifiers` like "cmd", "cmd+shift", "ctrl".
    Key {
        key: String,
        modifiers: String,
        key_code: Option<u16>,
    },
    /// Gives keyboard focus to a UI element: "tab_strip", "address".
    Focus {
        control: String,
    },
    /// Diagnostics for drag-and-drop: the active web view's registered drag types and which view a hit test finds
    /// at its center.
    DragInfo,
    /// The window's views holding a drawn backing store: class, width, height, hidden. A command of its own, not
    /// part of `State`: it walks every view, and stress runs read the state often.
    BackingStores,
    /// Types into the address field as the user would (without submitting); suggestions appear.
    TypeAddress {
        text: String,
    },
    /// The toolbar's end: its menu's item titles in order (`null` for a separator), and the buttons' left edges
    /// (`star`, `notes`, `assistant`, `menu`) with the address field's right edge.
    ToolbarEnd,
    /// The pointer over a row of the address suggestions (`None`: off the rows), or a press on that row.
    PointAtSuggestion {
        row: Option<usize>,
        press: bool,
    },
    /// Kills `tab`'s WebContent process (SIGKILL).
    KillWebProcess {
        tab: Option<u64>,
    },
    /// The process id of `tab`'s WebContent process.
    WebProcess {
        tab: Option<u64>,
    },
    /// Writes a PNG of the window to `path`.
    Screenshot {
        path: String,
    },
    /// Writes a PNG of the tab hover card while it shows.
    TabCardShot {
        path: String,
    },
    /// Clicks a UI control (for testing the chrome): "back", "forward", "reload", "new_tab".
    Click {
        control: String,
    },
    /// Focuses the address bar and submits `text` as if typed (Enter).
    SubmitAddress {
        text: String,
    },
    /// A real left click at CSS point (x, y) of the active page, through `NSApplication sendEvent:` (the path a
    /// physical mouse takes), unlike `ClickPage`, which targets the web view directly.
    AppClick {
        x: f64,
        y: f64,
    },
    /// A real right click at CSS point (x, y) of the active page; the context menu WebKit opens chooses the item
    /// titled `title` at once.
    PageMenu {
        x: f64,
        y: f64,
        title: String,
    },
    /// The titles of the last menu `PageMenu` chose from (`null` until it opened).
    PageMenuTitles,
    /// That menu's items once it was open, as `{title, id, action, separator, hidden, items}` (`null` until then).
    PageMenuTree,
    /// The menu bar's, in the same form.
    MainMenuTree,
    /// Opens the menu bar's menu at `index` and closes it: `PageMenuTree` has it as it was open.
    MainMenuOpen {
        index: usize,
    },
    /// The menu behind the toolbar's back (`back`) or forward button, as held or right-clicked: its titles (`null`
    /// when it has none to show); with `pick`, that item is chosen.
    HistoryMenu {
        back: bool,
        pick: Option<usize>,
    },
    /// Opens the active page's site panel (as a click on the security icon) and returns its texts; with `press`,
    /// presses that button in it afterwards.
    SitePanel {
        press: Option<String>,
    },
    /// The texts of the site panel as it shows now (`null` when it isn't open); doesn't open it.
    SitePanelTexts,
    /// The open site panel's texts that don't show whole: each label whose text needs more room at its width than it
    /// has, or that reaches past the view it sits in (a card), with what it needs and has.
    SitePanelCut,
    /// A picture of the open site panel (taken from its own views, never the screen), written to `path` as PNG.
    SitePanelPicture {
        path: String,
    },
    /// Whether the window shows a sheet (the certificate viewer, a save panel …).
    HasSheet,
    /// Forgets which sites refused requests (the slower pace their origins got), as a new launch would.
    ForgetRefusals,
    /// The answers the assistant's model will give in panels opened from now on, played by a scripted provider
    /// instead of a real model (`null`: none).
    AssistantScript {
        script: serde_json::Value,
    },
    /// Puts an image (`png`, base64) on the test build's own clipboard, which stands in for the Mac's where the user's
    /// paste into the assistant's chat reads it (the Mac clipboard is the user's and is never touched by a test).
    TestClipboardImage {
        png: String,
    },
    /// Runs `js` as the body of an async function in the assistant's panel and answers with what it returns.
    AssistantCall {
        js: String,
    },
    /// The Agent Inspector of `tab` (active tab when absent): "look" (what it is told of the page, without its panel),
    /// "given" (the answers it keeps of what agents were given). With its panel, in the window: "toggle" (as the
    /// menu), "state" (where things are), "told" (what the panel shows), "press:<a button's title>", "search:<words>",
    /// "eval:<js>" (in the panel's page), "place:<ref>" (where an element shows in the window), "over:<x>,<y>" /
    /// "over:off" (the pointer over the page, in its CSS pixels), "keep:<x>,<y>" (a click there), "option:on" /
    /// "option:off" (⌥ held), "move:<x>,<y>" (a real mouse-moved event at a point of the window, through `sendEvent:`),
    /// "enters" (whether the pointer coming into the page's tracking areas is kept from it; then the same for the view
    /// over it).
    Inspector {
        tab: Option<u64>,
        action: String,
    },
    /// Does to the active page's view what WebKit does for element full screen (`on`: moved into a view of its own,
    /// sized to a screen), or gives it back as WebKit does when full screen ends. A real full screen would
    /// take over the user's display.
    PretendFullScreen {
        on: bool,
    },
    /// What reaches the user's screen from this app now, as seen from outside its pages: whether it is the active app,
    /// the key window's class, any window in the system's full screen, the system presentation options, this
    /// process's windows on screen that aren't fully transparent, and WebKit's full-screen windows (alpha, shown, key).
    ScreenWatch,
    /// Zoom In and Zoom Out on the shown page, by this factor.
    PageZoom {
        factor: f64,
    },
    /// A two-finger pinch on the shown page, as the trackpad sends one: a magnify event per step (what it adds as a
    /// share of the current magnification), the first beginning the gesture and the last ending it, 30 ms apart
    ///. Answers what each event read back as, at once; the steps arrive after.
    Pinch {
        steps: Vec<f64>,
        /// Where the fingers are, as shares of the page view's width and height from its top left (its middle
        /// when not given).
        #[serde(default)]
        at: Option<(f64, f64)>,
    },
    /// The app's windows on screen (level and size), menus and panels included. Transparent ones don't count,
    /// except in a run nobody watches, where every window is transparent.
    VisibleWindows,
    /// The downloads panel: "open", "close", "state" (whether it shows, its timer, its rows), or "cancel:<row>"
    /// (the newest is row 0).
    DownloadsPanel {
        action: String,
    },
    /// Which view a click at window point (`x`, `y` from the top left) reaches, through the title bar's own views:
    /// its class, and whether a drag there moves the window.
    HitTest {
        x: f64,
        y: f64,
    },
    /// Shows or hides the empty toolbar's own view in the title bar (the browser hides it).
    TitleBarToolbar {
        shown: bool,
    },
    /// A left click at window point (`x`, `y` from the top left), sent through the window like a real one.
    WindowClick {
        x: f64,
        y: f64,
        clicks: Option<isize>,
        /// Drag to this x (same y) before releasing: a press, a drag, a release.
        drag_to: Option<f64>,
        /// Drag to this y as well (with `drag_to`, or the same x), through a few points on the way.
        drag_to_y: Option<f64>,
        /// Hold the button this long before the drag and release, as a hand does (a click that's tracked takes
        /// ~100 ms); without it the release is already queued.
        hold_ms: Option<u64>,
    },
    /// Where the tabs are, as the View menu sets it: "top", "left" or "right"; `collapsed`: a side column of icons
    /// alone (unchanged when absent).
    TabLayout {
        layout: String,
        collapsed: Option<bool>,
    },
    /// A real scroll (a wheel event, `dy` points down) at `x`, `y` in the window's content (top-left origin), through
    /// `sendEvent:` as the trackpad's come.
    WindowScroll {
        x: f64,
        y: f64,
        dy: f64,
    },
    /// The bookmarks bar's right-click menu on bookmark `index`: its titles, choosing `title` when given.
    BookmarkBarMenu {
        index: usize,
        title: Option<String>,
    },
    /// A link or text dropped on the tab strip.
    DropOnStrip {
        text: String,
    },
    /// Clear Browsing Data without its dialog: what, and `range` "hour", "today" or "all".
    ClearData {
        history: bool,
        site_data: bool,
        cache: bool,
        /// What agents did.
        #[serde(default)]
        journal: bool,
        range: String,
    },
    /// File → Save Page As to `path` (a web archive), or File → Open File at `path` (no panels).
    SavePage {
        path: String,
    },
    OpenFile {
        path: String,
    },
    /// View → View Source ("view_source"), View → Developer → Allow Web Inspector ("allow:on" / "allow:off"), or
    /// "state" (allowed; whether the shown page can be inspected; the inspector; the page view's frame), "show" and
    /// "close" (the Web Inspector, as its own controls would), "squeeze" (the page's view made narrower, as an
    /// inspector that never gave its room back leaves it).
    Developer {
        action: String,
    },
    /// The address field's menu with `clipboard` standing in for the Mac's clipboard: "titles" (its item titles) or
    /// "paste_and_go" (choose Paste and Go / Paste and Search).
    AddressMenu {
        action: String,
        clipboard: Option<String>,
    },
    /// The titles of the history's pages matching `query`, the latest visit first (the store, not a page).
    HistoryPages {
        query: String,
    },
    /// History → Show All History: `purowser://history` in a tab.
    ShowHistory,
    /// One of the browser's own pages (`about`, …) in a tab, as its menu item opens it.
    ShowPage {
        page: String,
    },
    /// The names of the browser's own pages.
    InternalPages,
    /// Answers the sheet on the window (an alert's `button`, 0 for its first) as a click on it would.
    AnswerSheet {
        button: usize,
    },
    /// Stops (`stop: true`, SIGSTOP) or resumes (SIGCONT) a tab's web process, as macOS pausing the app does.
    SignalPage {
        tab: u64,
        stop: bool,
    },
    /// Web notifications, delivered to a stand-in in tests: "delivered" (title, site, body, tag, window, tab;
    /// the latest last) or "click:<n>" (the n-th is clicked in Notification Center).
    Notifications {
        action: String,
    },
    /// The user's saved passwords: "state" (the save offer's bar and the fill menu's usernames), "save" / "never"
    /// / "later" (answer the offer), "fill:<username>" (choose it from the fill menu), "suggest" (its Use a Strong
    /// Password), "list" (what is saved: sites
    /// and usernames, never a password), "share:on|off" (Settings → Share saved passwords with agents), and the
    /// passwords page: "page:open", or "page:<action>" (`password_actions::hook`: how authentication answers, an
    /// import without its panel, a delete as confirmed, "state").
    Passwords {
        action: String,
    },
    /// What Purowser does when an agent asks (D-42), as the settings page shows and sets it: "state" (each by name:
    /// its answer, and whether it can change), "pick:<name>=<answer>" (as the page's menu would).
    Approvals {
        action: String,
    },
    /// Saves the shown page as a paginated PDF at `path` (File → Export as PDF, without its panel).
    ExportPdf {
        path: String,
    },
    /// Drags a tab of window `window` (its index) out of the strip and drops it: onto window `onto`'s strip, or,
    /// without one, over the window's own page (away from any strip).
    TabTearOff {
        window: usize,
        tab: u64,
        onto: Option<usize>,
    },
    /// Drags a tab along the strip (or the side column) by `by` points, as a hand would, and drops it.
    TabDrag {
        tab: u64,
        by: f64,
    },
    /// Find in page: "open" (⌘F), "type:<text>" (as typed into the bar), "next", "previous", "selection" (⌘E),
    /// "close" (Escape).
    Find {
        action: String,
    },
    /// The settings page: "open" (`purowser://settings` in front), "state" (what the page reads), or
    /// "set:<key>=<value>" (what the page posts: `true` / `false` for a switch, else the value's name; a change that
    /// widens what agents may do answers `pending` and puts the browser's sheet on the window).
    SettingsPage {
        action: String,
    },
    /// The theme, as the settings page sets it: `appearance` "system" / "light" / "dark"; `accent` and `tint` a
    /// swatch ("blue", "green", "orange", "pink", "graphite"), a color of the user's own ("#rrggbb") or "none" (the system's accent; no tint). Absent:
    /// unchanged.
    Theme {
        appearance: Option<String>,
        accent: Option<String>,
        tint: Option<String>,
    },
    /// The pointer onto the bookmarks bar's `index`-th button (`Some`) or off them all (`None`), as its pill hears
    /// it; answers each button: its frame in the bar, its pill's frame and corner radius, whether the pill is lit,
    /// and whether the button draws a bezel.
    BookmarkBarHover {
        index: Option<usize>,
    },
    /// The pointer onto a tab (`Some`) or off it (`None`), as for the hover card.
    TabHover {
        tab: Option<u64>,
    },
    /// Where a tab's icon and title are drawn: the middle of each one's ink, in points from the tab's top.
    TabInk {
        tab: u64,
    },
    /// The pointer onto the new tab button (`true`) or off it, as its plate hears it; answers where the button is
    /// (its frame and middle in the strip, its plate's radius) and the middle of the first tab's icon.
    NewTabButton {
        hover: Option<bool>,
    },
    /// Opens a tab's context menu and picks the item titled `title` (as a right click and a choice would).
    TabMenu {
        tab: u64,
        title: String,
    },
    /// Presses a tab's close button (its ×), as a click on it would.
    TabClose {
        tab: u64,
    },
    /// Opens the network panel; optionally filters it, selects an exchange, and writes a PNG of it to `screenshot`.
    NetworkPanel {
        filter: Option<String>,
        select: Option<u64>,
        screenshot: Option<String>,
    },
    /// Types into the agent bar's secret field (an open `act.fill_secret` request).
    SetAgentSecret {
        text: String,
    },
    /// Types into the open site notes panel's content.
    TypeNotes {
        text: String,
    },
    /// Sets the notes panel's `title` or `tags` field.
    NotesField {
        field: String,
        text: String,
    },
    /// Notes panel: `new`, `delete`, or `select:<index>`.
    NotesAction {
        action: String,
    },
    /// The newest private window: "navigate:<text>" as typed in its address field, "eval:<js>" in its shown tab
    /// (the result as text), "assistant" (as the toolbar button), "inspector" (opens or closes the Agent Inspector),
    /// "inspector_state", "screenshot:<path>", "passwords" (whether saved
    /// passwords fill on its shown page), "close".
    PrivateWindow {
        action: String,
    },
    /// Sends a menu action (`toggleAgentControl:`, …) through the responder chain, as choosing the menu item does.
    MenuAction {
        selector: String,
    },
    /// The menu bar's entry with this action, as it is when its menu opens: `{title, enabled, ticked}`.
    MenuEntry {
        selector: String,
    },
    /// Presses a toolbar button that opens a menu ("menu", "other_bookmarks") in the window at `window` (as `State` lists
    /// them) and chooses the item titled `title`, as a person does: from inside the call that opens the menu, once it
    /// has been open for `open_ms`. Nothing comes on the screen.
    PickFromMenu {
        window: usize,
        control: String,
        title: String,
        open_ms: u64,
    },
    /// Resizes the browser window to `w` × `h` points, animated as a user's drag isn't, in `steps` steps.
    WindowSize {
        w: f64,
        h: f64,
        steps: Option<u32>,
    },
    /// The shown tab's recording as a test (`format`: "js" or "pytest"), as Export Recording as Test… writes it;
    /// returns `{code, entries}`.
    ExportRecording {
        format: String,
        name: String,
    },
    /// Covers the window with an opaque window of the app's own (`cover: false` takes it away), so the window
    /// counts as occluded (the state's `occluded`) whatever else the screen shows. macOS keeps titled windows from
    /// moving entirely off screen, so moving it away is no substitute.
    CoverWindow {
        cover: bool,
    },
    Quit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub command: Command,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub result: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The ledger of the WebKit stores test runs made (`~/Library/Caches/purowser-tests/stores.txt`, one store id a
/// line): `cargo xtask clean-stores --delete` removes the stores it names that a run left behind, and no other.
pub fn store_ledger() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Caches/purowser-tests/stores.txt"))
}

/// A profile's WebKit store id, as `datastore.id` holds it (lowercase), when it is one.
pub fn store_id(profile: &Path) -> Option<String> {
    let id = std::fs::read_to_string(profile.join("datastore.id")).ok()?;
    let id = id.trim().to_ascii_lowercase();
    (id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then_some(id)
}

/// Notes a test profile's store in the ledger, once: the test build's app does it as it opens the profile (so a
/// run killed before it could clean up still leaves the store named), and the test harness again as it removes
/// it. Only a profile under the temporary folder is a test's: any other (a person's own) is never noted, so never
/// removed.
pub fn note_test_store(profile: &Path) {
    let temp = std::env::temp_dir();
    if let Some(ledger) = store_ledger() {
        note_store_in(&ledger, profile, &[temp.as_path(), Path::new("/tmp")]);
    }
}

fn note_store_in(ledger: &Path, profile: &Path, temp_roots: &[&Path]) {
    use std::io::Write;
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let profile = real(profile);
    if !temp_roots.iter().any(|t| profile.starts_with(real(t))) {
        return;
    }
    let Some(id) = store_id(&profile) else {
        return;
    };
    let known = std::fs::read_to_string(ledger).unwrap_or_default();
    if known.lines().any(|l| l.trim() == id) {
        return;
    }
    if let Some(dir) = ledger.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(ledger)
    {
        let _ = writeln!(file, "{id}");
    }
}

#[cfg(test)]
mod ledger_tests {
    use super::*;

    #[test]
    fn only_a_profile_under_a_temporary_folder_is_noted_and_once() {
        let base = std::env::temp_dir().join(format!("pw-ledger-{}", std::process::id()));
        let temp = base.join("tmp");
        let mine = base.join("home/Library/Application Support/Purowser/default");
        let test = temp.join("profile");
        let id = "0f8a6c1e-3b2d-4e5f-9a7b-1c2d3e4f5a6b";
        for (dir, id) in [(&mine, "11111111-2222-3333-4444-555555555555"), (&test, id)] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("datastore.id"), id.to_uppercase()).unwrap();
        }
        let ledger = base.join("stores.txt");
        note_store_in(&ledger, &mine, &[&temp]);
        assert!(
            !ledger.exists(),
            "a profile outside the temporary folder isn't a test's"
        );
        note_store_in(&ledger, &test, &[&temp]);
        note_store_in(&ledger, &test, &[&temp]);
        assert_eq!(std::fs::read_to_string(&ledger).unwrap(), format!("{id}\n"));
        std::fs::remove_dir_all(&base).unwrap();
    }
}

/// Short socket path for a profile directory (FNV-1a of the canonical path).
pub fn socket_path(profile: &Path) -> PathBuf {
    let canonical = profile
        .canonicalize()
        .unwrap_or_else(|_| profile.to_path_buf());
    let mut h: u64 = 0xcbf29ce484222325;
    for b in canonical.to_string_lossy().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    let tmp = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    tmp.join(format!("pw-{h:016x}.sock"))
}

/// Blocking client used by integration tests and the stress runner.
pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
}

impl Client {
    /// Connects to the app using `<profile>/hooks.path`, retrying until `timeout`.
    pub fn connect(profile: &Path, timeout: Duration) -> std::io::Result<Self> {
        let start = Instant::now();
        loop {
            let attempt = std::fs::read_to_string(profile.join(PATH_FILE))
                .and_then(|p| UnixStream::connect(p.trim()));
            match attempt {
                Ok(stream) => {
                    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
                    let writer = stream.try_clone()?;
                    return Ok(Self {
                        reader: BufReader::new(stream),
                        writer,
                        next_id: 1,
                    });
                }
                Err(e) if start.elapsed() > timeout => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    pub fn call(&mut self, command: Command) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let line = serde_json::to_string(&Request { id, command }).map_err(|e| e.to_string())?;
        writeln!(self.writer, "{line}").map_err(|e| e.to_string())?;
        let mut buf = String::new();
        self.reader.read_line(&mut buf).map_err(|e| e.to_string())?;
        let resp: Response = serde_json::from_str(&buf).map_err(|e| format!("{e}: {buf}"))?;
        if resp.ok {
            Ok(resp.result)
        } else {
            Err(resp.error.unwrap_or_default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_roundtrip() {
        let r = Request {
            id: 7,
            command: Command::Wait {
                tab: Some(2),
                kind: "finished".into(),
                after: 3,
                timeout_ms: None,
            },
        };
        let s = serde_json::to_string(&r).unwrap();
        assert!(s.contains(r#""cmd":"wait""#), "{s}");
        let back: Request = serde_json::from_str(&s).unwrap();
        assert_eq!(back.id, 7);
        assert!(matches!(
            back.command,
            Command::Wait {
                tab: Some(2),
                after: 3,
                ..
            }
        ));
    }

    #[test]
    fn socket_path_is_short() {
        let deep = PathBuf::from(
            "/Users/someone/Library/Application Support/Purowser/profiles/a-very-long-name/x/y/z",
        );
        assert!(socket_path(&deep).as_os_str().len() < 104);
    }
}
