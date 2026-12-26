//! A picture of a whole page (`page.screenshot` with `full`, D-71): the page is gone down once, so that what loads as it
//! comes near does, then its view is made as tall as the page with the page laid out as it was (`webview::stretch`),
//! painted, and put back. Nobody sees it tall: an agent's page is out of sight, and one the user looks at has a picture
//! of itself over it meanwhile.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

/// The most of a page that is in one picture, in CSS pixels.
const MOST: f64 = 20_000.0;

/// So much longer a page may be than its picture without a word: one that changes all the time is, by some pixels.
const A_LITTLE: f64 = 50.0;

/// Down the page a screen at a time and back to where it was: its height (`high`), whether a part of it scrolls in its place
/// (`inside`), and how wide its scroll bar is (`bar`). The document keeps where it stood, for `BACK`.
const DOWN: &str = "
    const top = document.scrollingElement || document.documentElement, most = {most};
    const frame = () => new Promise(r => { requestAnimationFrame(() => requestAnimationFrame(r)); setTimeout(r, 100); });
    const from = { left: scrollX, top: scrollY, behavior: 'instant' }, until = performance.now() + 6000;
    if (top.scrollHeight > innerHeight + 1) {
        try {
            for (let at = 0; at < Math.min(top.scrollHeight, most) && performance.now() < until; at += innerHeight) {
                scrollTo({ left: from.left, top: at, behavior: 'instant' });
                await frame();
            }
            await pictures(3000);
        } finally {
            scrollTo(from);
        }
        await frame();
    }
    globalThis.__pwStood = [scrollX, scrollY, innerHeight];
    {nudge}
    let inside = false;
    if (top.scrollHeight <= innerHeight + 8) {
        for (let e = document.elementFromPoint(innerWidth / 2, innerHeight / 2); e && e !== top && !inside; e = e.parentElement || e.getRootNode().host) {
            inside = e.scrollHeight > e.clientHeight + 40 && e.clientWidth * e.clientHeight > innerWidth * innerHeight / 3
                && /auto|scroll|overlay/.test(getComputedStyle(e).overflowY);
        }
    }
    return JSON.stringify({ high: Math.max(top.scrollHeight, innerHeight), inside, bar: innerWidth - top.clientWidth });";

/// What is fixed to the window's lower edge is put at the tall view's only when the page scrolls: from here it does, to its
/// top. (Else such a bar stays where the first screen had it, unless something about it changes: some pages one way,
/// some the other.)
const NUDGE: &str = "if (scrollY < 1) scrollTo({ left: scrollX, top: 1, behavior: 'instant' });";

/// Once the page has its tall view, and is at its top: its height now.
const TALL: &str = "
    const top = document.scrollingElement || document.documentElement;
    const frame = () => new Promise(r => { requestAnimationFrame(() => requestAnimationFrame(r)); setTimeout(r, 100); });
    const until = performance.now() + 1000;
    while (innerHeight < {high} - 2 && performance.now() < until) await frame();
    scrollTo({ left: 0, top: 0, behavior: 'instant' });
    await frame();
    await pictures(2000);
    await frame();
    return JSON.stringify({ high: top.scrollHeight });";

/// Once its view is its own again: where it stood (a view as tall as the page has nothing to scroll), and painted so. Not
/// a document that came meanwhile.
const BACK: &str = "
    if (!globalThis.__pwStood) return false;
    const [left, top, high] = globalThis.__pwStood;
    delete globalThis.__pwStood;
    const frame = () => new Promise(r => { requestAnimationFrame(() => requestAnimationFrame(r)); setTimeout(r, 100); });
    const until = performance.now() + 1000;
    while (innerHeight > high + 2 && performance.now() < until) await frame();
    scrollTo({ left, top, behavior: 'instant' });
    await frame();
    return true;";

/// Waits for the pictures that are on their way (not those a carousel keeps beside the page).
const PICTURES: &str = "
    const pictures = async (ms) => {
        const until = performance.now() + ms;
        const comes = (i) => { if (i.complete) return false; const r = i.getBoundingClientRect(); return r.width > 1 && r.right > 0 && r.left < innerWidth; };
        while (performance.now() < until && [...document.images].some(comes)) await new Promise(r => setTimeout(r, 50));
    };";

#[derive(serde::Deserialize)]
struct Measured {
    high: f64,
    #[serde(default)]
    inside: bool,
    #[serde(default)]
    bar: f64,
}

fn measured(agent: &AgentId, page: &PageId, script: &str, secs: u64) -> Rpc<Measured> {
    let said = isolated_for(
        agent,
        page,
        format!("{PICTURES}{script}"),
        Duration::from_secs(secs),
    )?;
    serde_json::from_str(&said)
        .map_err(|_| RpcError::new(ErrorKind::EngineCrashed, "the page couldn't be measured"))
}

/// The page, and whether the user looks at it; or why it can't be pictured whole. Main thread.
fn ready(agent: &AgentId, page: &PageId) -> Rpc<(std::rc::Rc<Page>, bool)> {
    let live = live_page(agent, page)?;
    let view = live.0.webview();
    let no = |why: &str| {
        let how = "take the picture without `full`";
        Err(RpcError::new(
            ErrorKind::NotActionable,
            format!("{why}: {how}"),
        ))
    };
    if unsafe { view.fullscreenState() } != objc2_web_kit::WKFullscreenState::NotInFullscreen {
        return no("the page shows something in full screen");
    }
    if unsafe { view.magnification() } != 1.0 {
        return no("the user has zoomed into this page with a pinch");
    }
    let shown = owned(agent, page)?.is_shown().map_err(|_| busy())?;
    Ok((live.0, shown))
}

/// A page whose view is tall. Main thread.
struct Held {
    page: std::rc::Rc<Page>,
    /// What the user sees meanwhile.
    over: Option<objc2::rc::Retained<objc2_app_kit::NSView>>,
}

thread_local! {
    static HELD: RefCell<HashMap<PageId, Held>> = RefCell::new(HashMap::new());
}

/// A page as tall as what is on it. It is back in its place when this goes, however the call ends.
pub(super) struct Tall<'a> {
    agent: &'a AgentId,
    page: &'a PageId,
    /// The call is over: nothing is to be made tall any more (the main thread may be behind).
    over: Arc<AtomicBool>,
    viewport: Option<[f64; 4]>,
    bar: f64,
    pub(super) cut: Option<m::Cut>,
}

impl<'a> Tall<'a> {
    pub(super) fn of(agent: &'a AgentId, page: &'a PageId) -> Rpc<Self> {
        // It is scrolled: not under the user's hands, and not for nothing.
        not_taken_over(agent, page)?;
        let (a, p) = (agent.clone(), page.clone());
        on_main(move |_| ready(&a, &p).map(|_| ()))?;
        let viewport = place_of(agent, page).map(|at| at.viewport);
        let down = DOWN
            .replace("{most}", &MOST.to_string())
            .replace("{nudge}", NUDGE);
        let page_is = measured(agent, page, &down, 14)?;
        let mut tall = Self {
            agent,
            page,
            over: Arc::default(),
            viewport,
            bar: page_is.bar,
            cut: page_is.inside.then_some(m::Cut::Inside),
        };
        let mut high = page_is.high;
        // Once more where it is longer now that it is tall (what loads by its window's height).
        for last in [false, true] {
            let shown = high.min(MOST);
            tall.to(shown)?;
            let script = TALL.replace("{high}", &shown.to_string());
            high = measured(agent, page, &script, 6)?.high;
            if high <= shown + 1.0 {
                break;
            }
            if last || shown == MOST {
                // (A few lines more at the end are none that anyone misses.)
                tall.cut = (high > shown + A_LITTLE).then_some(m::Cut::Long);
                break;
            }
            isolated_for(agent, page, NUDGE.into(), Duration::from_secs(2))?;
        }
        Ok(tall)
    }

    /// Has the view show `high` CSS pixels of the page.
    fn to(&self, high: f64) -> Rpc<()> {
        let (agent, id, over) = (self.agent.clone(), self.page.clone(), self.over.clone());
        let bar = self.bar;
        on_main_async(Duration::from_secs(10), move |_, tx| {
            let (page, shown) = match ready(&agent, &id) {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            };
            let covered = HELD.with(|h| h.borrow().contains_key(&id));
            let live = page.clone();
            let stretch = move |still: Option<objc2::rc::Retained<objc2_app_kit::NSView>>| {
                let view = live.webview();
                if over.load(Ordering::SeqCst) || !crate::webview::stretch(view, high.ceil(), bar) {
                    if let Some(still) = still {
                        still.removeFromSuperview();
                    }
                    let _ = tx.send(Err(RpcError::new(
                        ErrorKind::Unsupported,
                        "this macOS can't picture a whole page: scroll, and take a picture of each \
                         screen",
                    )));
                    return;
                }
                HELD.with(|h| {
                    let mut held = h.borrow_mut();
                    let held = held.entry(id).or_insert(Held {
                        page: live.clone(),
                        over: None,
                    });
                    if still.is_some() {
                        held.over = still;
                    }
                });
                let _ = tx.send(Ok(()));
            };
            match shown && !covered {
                true => page.stand_in(stretch),
                false => stretch(None),
            }
        })
    }

    /// The picture, and where the page stood before it was made tall.
    pub(super) fn shot(&self, jpeg: bool, max_width: f64) -> Rpc<Taken> {
        let failed = || RpcError::new(ErrorKind::EngineCrashed, "the page could not be rendered");
        let before = place_of(self.agent, self.page);
        let (agent, page) = (self.agent.clone(), self.page.clone());
        let picture = on_main_async(Duration::from_secs(15), move |_, tx| {
            match live_page(&agent, &page) {
                // Another view took its place meanwhile: it crashed, or woke up.
                Ok(live) if crate::webview::stretched(live.0.webview()).is_none() => {
                    let _ = tx.send(Err(busy()));
                }
                Ok(live) => live.0.painted(max_width, move |picture| {
                    let _ = tx.send(picture.ok_or_else(failed));
                }),
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            }
        })?;
        let place = before.map(|at| {
            let still = place_of(self.agent, self.page).as_ref() == Some(&at);
            let mut viewport = self.viewport.unwrap_or(at.viewport);
            // As wide as the picture is: beside the bar.
            viewport[0] -= self.bar;
            (Place { viewport, ..at }, still)
        });
        let bytes = match jpeg {
            true => picture.jpeg(0.8),
            false => picture.png(),
        };
        let shot = crate::page::Shot {
            bytes: bytes.ok_or_else(failed)?,
            width: picture.width(),
            height: picture.height(),
            uniform: false,
        };
        Ok((shot, place))
    }
}

impl Drop for Tall<'_> {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        let page = self.page.clone();
        // The next call finds the page as it was; and the user sees it again once it is painted so.
        let _ = on_main_async(Duration::from_secs(3), move |_, tx| {
            let held = HELD.with(|h| h.borrow_mut().remove(&page));
            let live = || existing(&page).ok()?.page().ok()?;
            let Some(page) = held.as_ref().map(|h| h.page.clone()).or_else(live) else {
                let _ = tx.send(Ok(()));
                return;
            };
            crate::webview::unstretch(page.webview());
            let over = held.and_then(|h| h.over);
            page.call_isolated(BACK, move |_| {
                if let Some(over) = over {
                    over.removeFromSuperview();
                }
                let _ = tx.send(Ok(()));
            });
        });
    }
}
