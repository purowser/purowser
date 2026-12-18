//! Favicons: fetched off the main thread with NSURLSession, decoded on main, cached per host in memory, and
//! saved in the profile (`favicons/<host>`) so the bookmarks bar, the new tab page and restored tabs have them at
//! once on the next launch. A saved icon is read on a background thread the first time a host's icon is asked for.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::NSImage;
use objc2_foundation::{NSData, NSError, NSString, NSURL, NSURLResponse, NSURLSession};

/// An icon larger than this is ignored (it would be decoded and kept whole).
const LIMIT: usize = 1 << 20;

thread_local! {
    static CACHE: RefCell<HashMap<String, Retained<NSImage>>> = RefCell::new(HashMap::new());
    /// Hosts whose icon was fetched this run.
    static REQUESTED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// Hosts whose page was asked for its icon link and hasn't answered yet.
    static ASKED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// Hosts whose page chose its icon (`fetch_page_icon` with a site), this run or, by the mark beside the saved
    /// icon, an earlier one: the icon its link first names isn't fetched in its place.
    static PAGE_CHOSE: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// Hosts whose saved icon was looked for this run.
    static LOOKED_UP: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// Counts icons added to the cache: views that show icons rebuild when it moves.
    static GENERATION: Cell<u64> = const { Cell::new(0) };
    /// A window refresh is already on its way for the icons that just arrived.
    static REFRESH_QUEUED: Cell<bool> = const { Cell::new(false) };
}

/// The profile's `favicons` folder.
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn open(profile: &Path) {
    *DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(profile.join("favicons"));
}

/// Where a host's icon is saved.
fn file(host: &str) -> Option<PathBuf> {
    let dir = DIR.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    let name: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    Some(dir.join(name))
}

/// Cache key for a page URL: its host (`None` for non-web URLs).
pub fn key(page_url: &str) -> Option<String> {
    let rest = page_url
        .strip_prefix("https://")
        .or_else(|| page_url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The host's icon if it is in memory. If it isn't, its saved copy is read in the background (once), and windows
/// refresh when it arrives.
pub fn get(key: &str) -> Option<Retained<NSImage>> {
    if let Some(image) = CACHE.with(|c| c.borrow().get(key).cloned()) {
        return Some(image);
    }
    load_saved(key);
    None
}

/// The host's icon as a `data:` PNG address, if it is in memory (else its saved copy is read in the background, as
/// `get` does): for the browser's own pages, which load nothing from the network. None for one too big to inline.
pub fn png_data_url(key: &str) -> Option<String> {
    use base64::Engine as _;
    let image = get(key)?;
    let png = image
        .TIFFRepresentation()
        .and_then(|tiff| objc2_app_kit::NSBitmapImageRep::imageRepWithData(&tiff))
        .and_then(|rep| unsafe {
            rep.representationUsingType_properties(
                objc2_app_kit::NSBitmapImageFileType::PNG,
                &objc2_foundation::NSDictionary::new(),
            )
        })?;
    let bytes = png.to_vec();
    (bytes.len() <= 96 * 1024).then(|| {
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        )
    })
}

/// Moves each time an icon arrives.
pub fn generation() -> u64 {
    GENERATION.with(|g| g.get())
}

/// Marks the page's host as asked for (true when it wasn't): the fetch follows with `request`, or `release` frees it.
pub fn begin(page_url: &str) -> bool {
    key(page_url).is_some_and(|host| {
        !REQUESTED.with(|r| r.borrow().contains(&host))
            && !PAGE_CHOSE.with(|p| p.borrow().contains(&host))
            && ASKED.with(|a| a.borrow_mut().insert(host))
    })
}

/// Frees a host `begin` marked, when no fetch followed.
pub fn release(page_url: &str) {
    if let Some(host) = key(page_url) {
        ASKED.with(|a| a.borrow_mut().remove(&host));
    }
}

/// Whether the page's icon is still to be fetched this run: once per host, a saved one or not (a saved icon was
/// never fetched again, so a site's new icon, or a wrong one saved once, stayed for good). Not for a host whose page
/// chose its icon.
pub fn wanted(page_url: &str) -> bool {
    key(page_url).is_some_and(|host| {
        !PAGE_CHOSE.with(|p| p.borrow().contains(&host))
            && !REQUESTED.with(|r| r.borrow().contains(&host))
            && !ASKED.with(|a| a.borrow().contains(&host))
    })
}

/// Beside a saved icon: an empty file that says the page chose it (its dark-mode icon).
fn chosen_mark(icon: &Path) -> PathBuf {
    let mut name = icon.file_name().unwrap_or_default().to_os_string();
    name.push(".chosen");
    icon.with_file_name(name)
}

fn load_saved(host: &str) {
    if !LOOKED_UP.with(|l| l.borrow_mut().insert(host.to_owned())) {
        return;
    }
    let Some(path) = file(host) else { return };
    let host = host.to_owned();
    std::thread::spawn(move || {
        // io-ok: a background thread
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        let chosen = chosen_mark(&path).exists();
        if !bytes.is_empty() {
            dispatch2::DispatchQueue::main().exec_async(move || {
                if chosen {
                    PAGE_CHOSE.with(|p| p.borrow_mut().insert(host.clone()));
                }
                decode(host, bytes, None)
            });
        }
    });
}

/// On main: the icon into the cache (a fetched one replaces a saved one), then a refresh. Bytes that make an image
/// are saved to `save` on a background thread.
fn decode(host: String, bytes: Vec<u8>, save: Option<PathBuf>) {
    let data = NSData::with_bytes(&bytes);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };
    CACHE.with(|c| c.borrow_mut().insert(host, image));
    GENERATION.with(|g| g.set(g.get() + 1));
    // Icons that arrive together (saved ones at launch) share one refresh.
    if !REFRESH_QUEUED.with(|q| q.replace(true)) {
        crate::window::defer(|| {
            REFRESH_QUEUED.with(|q| q.set(false));
            crate::app::refresh_windows_later();
        });
    }
    if let Some(path) = save {
        std::thread::spawn(move || {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir); // io-ok: a background thread
            }
            let _ = std::fs::write(&path, &bytes); // io-ok: a background thread
        });
    }
}

/// The icon a page set for itself after it loaded, for its tab: kept in memory under `key`. With `site` (a host),
/// it is that site's icon too, saved for the next launch: the icon a site swaps in as it starts (a dark one in dark
/// mode). A `data:` address is read at once; an http(s) one is fetched off the main thread. Larger than 1 MB: ignored.
pub fn fetch_page_icon(key: String, icon_url: &str, site: Option<String>) {
    let Some(url) = NSURL::URLWithString(&NSString::from_str(icon_url)) else {
        return;
    };
    if let Some(host) = &site {
        PAGE_CHOSE.with(|p| p.borrow_mut().insert(host.clone()));
    }
    let both = move |key: String, bytes: Vec<u8>| {
        if let Some(host) = site.clone() {
            let path = file(&host);
            if let Some(mark) = path.as_deref().map(chosen_mark) {
                std::thread::spawn(move || {
                    if let Some(dir) = mark.parent() {
                        let _ = std::fs::create_dir_all(dir); // io-ok: a background thread
                    }
                    let _ = std::fs::write(&mark, b""); // io-ok: a background thread
                });
            }
            decode(host, bytes.clone(), path);
        }
        decode(key, bytes, None);
    };
    if icon_url.starts_with("data:") {
        if icon_url.len() <= LIMIT * 2
            && let Some(data) = NSData::dataWithContentsOfURL(&url)
            && data.len() <= LIMIT
        {
            both(key, data.to_vec());
        }
        return;
    }
    if !icon_url.starts_with("http") {
        return;
    }
    let block = RcBlock::new(
        move |data: *mut NSData, _resp: *mut NSURLResponse, _err: *mut NSError| {
            let Some(bytes) = (unsafe { data.as_ref() })
                .map(|d| d.to_vec())
                .filter(|b| !b.is_empty() && b.len() <= LIMIT)
            else {
                return;
            };
            let (key, both) = (key.clone(), both.clone());
            dispatch2::DispatchQueue::main().exec_async(move || both(key, bytes));
        },
    );
    let task =
        unsafe { NSURLSession::sharedSession().dataTaskWithURL_completionHandler(&url, &block) };
    task.resume();
}

/// Forgets a tab's own icon (its page went elsewhere, or the tab closed).
pub fn forget(key: &str) {
    CACHE.with(|c| c.borrow_mut().remove(key));
}

/// Starts fetching the icon for `page_url` once per host per run. `icon_url` is the page's `<link rel=icon>` if
/// any, otherwise `/favicon.ico` on the same origin. The bytes are saved for the next launch; windows refresh when
/// the icon arrives. Larger than 1 MB: ignored.
pub fn request(page_url: &str, icon_url: Option<&str>) {
    let Some(host) = key(page_url) else { return };
    if !REQUESTED.with(|r| r.borrow_mut().insert(host.clone())) {
        return;
    }
    let scheme = if page_url.starts_with("https://") {
        "https"
    } else {
        "http"
    };
    let fallback = format!("{scheme}://{host}/favicon.ico");
    let url = icon_url
        .filter(|u| u.starts_with("http"))
        .unwrap_or(&fallback);
    let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return;
    };
    let path = file(&host);
    let block = RcBlock::new(
        move |data: *mut NSData, _resp: *mut NSURLResponse, _err: *mut NSError| {
            // Called on a URLSession queue: copy the bytes and decode on the main thread.
            let Some(bytes) = (unsafe { data.as_ref() })
                .filter(|d| d.len() <= LIMIT)
                .map(|d| d.to_vec())
                .filter(|b| !b.is_empty())
            else {
                return;
            };
            let (host, path) = (host.clone(), path.clone());
            dispatch2::DispatchQueue::main().exec_async(move || {
                if !PAGE_CHOSE.with(|p| p.borrow().contains(&host)) {
                    decode(host, bytes, path);
                }
            });
        },
    );
    let task =
        unsafe { NSURLSession::sharedSession().dataTaskWithURL_completionHandler(&url, &block) };
    task.resume();
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys() {
        assert_eq!(
            super::key("https://Example.com/a?b"),
            Some("example.com".into())
        );
        assert_eq!(
            super::key("http://127.0.0.1:8080/x"),
            Some("127.0.0.1:8080".into())
        );
        assert_eq!(super::key("about:blank"), None);
    }
}
