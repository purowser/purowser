//! The build folder's upkeep: what earlier builds left in `target/` and no configuration uses any more goes, on its
//! own, after the xtask commands that build.
//!
//! Each configuration xtask builds (clippy with and without test hooks, the workspace's tests, the bundles, the
//! integration tests, the stress runner, xtask itself) is built with cargo's JSON messages, and the units it used (the
//! hashes in the file names cargo reports, fresh units included) are recorded in its profile folder (`.xtask-used`),
//! in place of that configuration's earlier set. A unit goes when no set recorded in the last 30 days has it and it
//! was last compiled more than 7 days ago (so a build made outside xtask keeps its units for a week). A folder's units
//! are swept on their own only once its sets have been kept for 7 days (every configuration had a week to be recorded).
//! An incremental cache goes when nothing was compiled into it for 6 hours: a program's is half a gigabyte, a changed
//! dependency or feature starts another beside it, and all one saves is the next compile's time.
//!
//! Most of what piles up is under units still in use: every compile of an incremental program links its object files
//! into `deps` again under new names, and the old names, and the objects recompiled since, stay. The ones the
//! program's debug map no longer names go after every command (they are never read again). File access times can't tell what is used: the Mac's disk
//! moves one only on the first read after a write.
//!
//! Nothing else is touched: only entries named the way cargo names them, in `.fingerprint`, `deps`, `build`,
//! `examples` and `incremental` of a profile folder in `<repo>/target` (cargo's: `CACHEDIR.TAG`); never a link, the
//! profile folder's own files (app bundles, disk images) or other folders. Nothing goes while another build of this
//! repository or a test run is alive, after a build whose units couldn't be read, or from a folder with no recorded
//! set. More than half of a folder's units don't go on their own: that waits for `cargo xtask sweep --delete`, after
//! `cargo xtask sweep` has shown what it would remove.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A unit no recorded set has goes once it was last compiled this long ago.
const UNUSED: Duration = Duration::from_secs(7 * 86_400);
/// An incremental cache goes once nothing was compiled into it for this long.
const CACHE_IDLE: Duration = Duration::from_secs(6 * 3600);
/// A configuration's recorded set counts for this long after the configuration last ran.
const SET_KEPT: Duration = Duration::from_secs(30 * 86_400);
/// The file in a profile folder with its configurations' recorded sets.
const LEDGER: &str = ".xtask-used";
/// The folders of a profile folder whose entries belong to one unit each, named with its hash.
const UNIT_FOLDERS: [&str; 4] = [".fingerprint", "deps", "build", "examples"];

/// Set when a build's units couldn't be read (or looked misread): nothing is removed after this command.
static UNSURE: AtomicBool = AtomicBool::new(false);

/// The units each configuration used, by profile folder.
type Used = BTreeMap<PathBuf, BTreeSet<String>>;
/// A profile folder's recorded sets: by configuration, when it last ran (seconds since 1970) and its units.
type Sets = BTreeMap<String, (u64, BTreeSet<String>)>;

/// A profile folder's ledger: since when its sets are kept, and the sets.
#[derive(Default)]
struct Ledger {
    since: u64,
    sets: Sets,
}

/// The 16 hex digits cargo puts after a unit's name in what it builds (`libfoo-<hash>.rlib`, `foo-<hash>`,
/// `foo-<hash>.d`, `foo-<hash>.<part>.rcgu.o`, `foo-<hash>/`): a `-`, exactly 16 lowercase hex digits, then the end
/// or a `.`. The last such run counts.
fn unit_hash(name: &str) -> Option<&str> {
    let bytes = name.as_bytes();
    let mut found = None;
    for (i, b) in bytes.iter().enumerate() {
        let end = i + 17;
        if *b != b'-' || end > bytes.len() {
            continue;
        }
        let digits = &bytes[i + 1..end];
        if digits
            .iter()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
            && (end == bytes.len() || bytes[end] == b'.')
        {
            found = Some(&name[i + 1..end]);
        }
    }
    found
}

fn is_hash(s: &str) -> bool {
    s.len() == 16
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// Runs `cargo <args>` for the configuration `name` with cargo's JSON messages on its output, and records the units it
/// used. What cargo prints for people (progress, warnings, errors) is unchanged: it goes to stderr.
pub fn cargo_recorded(name: &str, args: &[&str]) -> Result<(), String> {
    let split = args.iter().position(|a| *a == "--").unwrap_or(args.len());
    let mut full: Vec<&str> = args[..split].to_vec();
    full.push("--message-format=json-render-diagnostics");
    full.extend_from_slice(&args[split..]);
    let mut command = crate::cargo_command();
    command.args(&full).stdout(Stdio::piped());
    let failed = || format!("cargo {} failed", args.join(" "));
    let mut child = command.spawn().map_err(|_| failed())?;
    let mut messages = Vec::new();
    if let Some(out) = child.stdout.take() {
        // Read to the end whatever comes, so cargo never waits on a full pipe.
        let mut out = BufReader::new(out);
        let mut line = Vec::new();
        while out.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&line).trim_end().to_string();
            if text.starts_with('{') {
                messages.push(text);
            } else {
                println!("{text}");
            }
            line.clear();
        }
    }
    if !child.wait().is_ok_and(|s| s.success()) {
        return Err(failed());
    }
    let target = crate::root().join("target");
    match units_used(&messages, &target).and_then(|used| record(name, &used, SystemTime::now())) {
        Ok(()) => {}
        Err(why) => unsure(&why),
    }
    Ok(())
}

fn unsure(why: &str) {
    eprintln!("xtask sweep: {why}; nothing is removed after this command");
    UNSURE.store(true, Ordering::Relaxed);
}

/// The units of each profile folder that cargo's JSON messages name: the files of every unit a build used, fresh ones
/// included, and each build script's output folder. An error unless the build said it finished and named units.
fn units_used(messages: &[String], target: &Path) -> Result<Used, String> {
    let mut used = Used::new();
    let mut finished = false;
    for message in messages {
        let paths = if message.contains("\"reason\":\"compiler-artifact\"") {
            let mut paths =
                json_strings(message, "filenames").ok_or("a build message without its files")?;
            paths.extend(json_strings(message, "executable").unwrap_or_default());
            paths
        } else if message.contains("\"reason\":\"build-script-executed\"") {
            json_strings(message, "out_dir").ok_or("a build script message without its folder")?
        } else {
            if message.contains("\"reason\":\"build-finished\"") {
                finished = message.contains("\"success\":true");
            }
            continue;
        };
        for path in paths {
            if let Some((profile, units)) = units_of(Path::new(&path), target)? {
                used.entry(profile).or_default().extend(units);
            }
        }
    }
    if !finished {
        return Err("cargo didn't say its build finished".into());
    }
    if used.is_empty() || used.values().any(BTreeSet::is_empty) {
        return Err("cargo named no units".into());
    }
    Ok(used)
}

/// The value of `key` in one of cargo's JSON messages, when it is a string or an array of strings.
fn json_strings(message: &str, key: &str) -> Option<Vec<String>> {
    let pattern = format!("\"{key}\":");
    let rest = message[message.find(&pattern)? + pattern.len()..].trim_start();
    if let Some(rest) = rest.strip_prefix('"') {
        return json_string(rest).map(|(s, _)| vec![s]);
    }
    let mut rest = rest.strip_prefix('[')?.trim_start();
    let mut values = Vec::new();
    while !rest.starts_with(']') {
        let (value, after) = json_string(rest.strip_prefix('"')?)?;
        values.push(value);
        rest = after.trim_start();
        rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
    }
    Some(values)
}

/// A JSON string's text (`s` starts just after its opening quote), and what follows its closing quote.
fn json_string(s: &str) -> Option<(String, &str)> {
    let mut text = String::new();
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((text, &s[i + 1..])),
            '\\' => text.push(match chars.next()?.1 {
                '"' => '"',
                '\\' => '\\',
                '/' => '/',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'u' => {
                    let mut code = 0;
                    for _ in 0..4 {
                        code = code * 16 + chars.next()?.1.to_digit(16)?;
                    }
                    // Not in cargo's paths here; a pair of halves is left unread (the build's units then aren't
                    // trusted).
                    char::from_u32(code)?
                }
                _ => return None,
            }),
            c => text.push(c),
        }
    }
    None
}

/// A file cargo built: its profile folder and the units it belongs to. By its hash for `<profile>/deps/<file>`,
/// `<profile>/build/<unit>/…` and `<profile>/examples/<file>`; for a root artifact copied up to `<profile>/<file>`,
/// the unit of the copy in `deps` it was made from. Nothing for a file outside `target`; an error for a copied-up
/// artifact with no copy in `deps` (what it was made from can't be told).
fn units_of(path: &Path, target: &Path) -> Result<Option<(PathBuf, Vec<String>)>, String> {
    let Some(parts) = path.strip_prefix(target).ok().and_then(|inside| {
        inside
            .components()
            .map(|c| c.as_os_str().to_str())
            .collect::<Option<Vec<&str>>>()
    }) else {
        return Ok(None);
    };
    if let Some(at) = parts
        .iter()
        .position(|p| UNIT_FOLDERS[1..].contains(p))
        .filter(|at| *at > 0)
    {
        let profile: PathBuf = parts[..at].iter().collect();
        let units = parts.get(at + 1).and_then(|name| unit_hash(name));
        return Ok(Some((
            target.join(profile),
            units.map(str::to_string).into_iter().collect(),
        )));
    }
    let (Some(profile), Some(name)) = (path.parent(), path.file_name().and_then(OsStr::to_str))
    else {
        return Ok(None);
    };
    if parts.len() < 2 {
        return Ok(None);
    }
    // A link cargo made up (a debug-info bundle): the unit it points to.
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        let units = fs::read_link(path).ok().and_then(|to| {
            to.file_name()?
                .to_str()
                .and_then(unit_hash)
                .map(str::to_string)
        });
        return Ok(Some((profile.to_path_buf(), units.into_iter().collect())));
    }
    match copied_from(profile, name) {
        Some(units) => Ok(Some((profile.to_path_buf(), units))),
        None => Err(format!("no build in deps matches {}", path.display())),
    }
}

/// The units whose copy in `<profile>/deps` the root artifact `<profile>/<name>` was copied up from (named after the
/// crate there: a binary's `-` becomes `_`): the one of the same size (of the same contents, when several are); every
/// one of that name when none is (they all stay). `None` when `deps` has no copy of that name.
fn copied_from(profile: &Path, name: &str) -> Option<Vec<String>> {
    let (stem, ext) = name.split_at(name.find('.').unwrap_or(name.len()));
    let crate_stem = stem.replace('-', "_");
    let copy = profile.join(name);
    let size = fs::metadata(&copy).ok()?.len();
    let mut all = Vec::new();
    let mut same_size = Vec::new();
    for entry in fs::read_dir(profile.join("deps"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let file = entry.file_name();
        let Some(file) = file.to_str() else { continue };
        let Some(hash) = unit_hash(file) else {
            continue;
        };
        if file != format!("{crate_stem}-{hash}{ext}") && file != format!("{stem}-{hash}{ext}") {
            continue;
        }
        all.push(hash.to_string());
        if entry
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() == size)
        {
            same_size.push((hash.to_string(), entry.path()));
        }
    }
    if all.is_empty() {
        return None;
    }
    let found: Vec<String> = match same_size.len() {
        0 => Vec::new(),
        1 => vec![same_size.remove(0).0],
        _ => same_size
            .into_iter()
            .filter(|(_, path)| same_contents(path, &copy))
            .map(|(hash, _)| hash)
            .collect(),
    };
    Some(if found.is_empty() { all } else { found })
}

fn same_contents(a: &Path, b: &Path) -> bool {
    let (Ok(a), Ok(b)) = (File::open(a), File::open(b)) else {
        return false;
    };
    let (mut a, mut b) = (BufReader::new(a), BufReader::new(b));
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let (Ok(n), Ok(m)) = (a.read(&mut x), b.read(&mut y)) else {
            return false;
        };
        if n != m || x[..n] != y[..m] {
            return false;
        }
        if n == 0 {
            return true;
        }
    }
}

/// Records `used` as the configuration `name`'s units in each profile folder, in place of its earlier set, and drops
/// sets of configurations that haven't run for 30 days. A set less than half the size of the one it replaces is
/// recorded, but nothing is removed after this command (a misread looks like that).
fn record(name: &str, used: &Used, now: SystemTime) -> Result<(), String> {
    for (profile, units) in used {
        let _lock = ledger_lock(profile)?;
        let path = profile.join(LEDGER);
        let mut ledger = read_ledger(&path);
        if ledger.since == 0 {
            ledger.since = secs(now);
        }
        let sets = &mut ledger.sets;
        if let Some((_, before)) = sets.get(name)
            && units.len() * 2 < before.len()
        {
            unsure(&format!(
                "{name} used {} units in {}, {} the time before",
                units.len(),
                shown(profile),
                before.len()
            ));
        }
        sets.insert(name.to_string(), (secs(now), units.clone()));
        sets.retain(|_, (at, _)| secs(now).saturating_sub(*at) < SET_KEPT.as_secs());
        write_ledger(&path, &ledger)?;
    }
    Ok(())
}

/// Two commands record one at a time.
fn ledger_lock(profile: &Path) -> Result<File, String> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(profile.join(".xtask-used.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    Ok(lock)
}

fn read_ledger(path: &Path) -> Ledger {
    let mut ledger = Ledger::default();
    let sets = &mut ledger.sets;
    let mut current = None;
    for line in fs::read_to_string(path).unwrap_or_default().lines() {
        if let Some(since) = line.strip_prefix("since ") {
            ledger.since = since.parse().unwrap_or(0);
        } else if let Some(header) = line.strip_prefix("config ") {
            current = None;
            if let Some((name, at)) = header.split_once(' ')
                && let Ok(at) = at.parse()
            {
                sets.insert(name.to_string(), (at, BTreeSet::new()));
                current = Some(name.to_string());
            }
        } else if let Some(name) = &current
            && is_hash(line)
            && let Some((_, units)) = sets.get_mut(name)
        {
            units.insert(line.to_string());
        }
    }
    ledger
}

fn write_ledger(path: &Path, ledger: &Ledger) -> Result<(), String> {
    let mut text = format!(
        "# The units each `cargo xtask` configuration used here, and when it last ran: a unit no configuration has\n\
         # recorded for 30 days and not compiled for 7 goes (`cargo xtask sweep`).\n\
         since {}\n",
        ledger.since
    );
    for (name, (at, units)) in &ledger.sets {
        text.push_str(&format!("config {name} {at}\n"));
        for unit in units {
            text.push_str(unit);
            text.push('\n');
        }
    }
    let new = path.with_extension("new");
    fs::write(&new, text)
        .and_then(|()| fs::rename(&new, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// `target/debug` rather than the whole path.
fn shown(profile: &Path) -> String {
    let target = crate::root();
    profile
        .strip_prefix(&target)
        .unwrap_or(profile)
        .display()
        .to_string()
}

/// What would go from one profile folder.
#[derive(Debug, Default)]
struct Plan {
    /// The folder's sets have been kept for less than the age limit: it isn't swept on its own yet.
    new: bool,
    /// Its units (fingerprint folders).
    units: usize,
    /// The units no recorded set has, last compiled more than the age limit ago.
    gone: BTreeSet<String>,
    /// The size of the units that would go.
    bytes: u64,
    /// Its incremental caches, the ones nothing was compiled into for `CACHE_IDLE`, and the size of those.
    caches: usize,
    idle_caches: Vec<PathBuf>,
    cache_bytes: u64,
    /// Object files programs no longer use (`leftover_objects`), and the bytes their removal frees.
    objects: Vec<PathBuf>,
    object_bytes: u64,
}

impl Plan {
    /// More than half of the folder's units (a misread set would look like that): only an explicit
    /// `cargo xtask sweep --delete` removes that much. Caches go by time alone, whatever was recorded.
    fn too_much(&self) -> bool {
        self.gone.len() * 2 > self.units
    }
}

/// What would go from `profile`: `None` without a set recorded in the last 30 days (the folder is left alone).
fn plan(profile: &Path, now: SystemTime, unused: Duration) -> Option<Plan> {
    let ledger = read_ledger(&profile.join(LEDGER));
    let live: BTreeSet<&str> = ledger
        .sets
        .values()
        .filter(|(at, _)| secs(now).saturating_sub(*at) < SET_KEPT.as_secs())
        .flat_map(|(_, units)| units.iter().map(String::as_str))
        .collect();
    if live.is_empty() {
        return None;
    }
    let idle = |path: &Path, limit: Duration| {
        newest(path).is_some_and(|t| now.duration_since(t).is_ok_and(|age| age > limit))
    };
    let mut plan = Plan {
        new: secs(now).saturating_sub(ledger.since) < unused.as_secs(),
        ..Plan::default()
    };
    for (path, name) in entries(&profile.join(".fingerprint")) {
        let Some(hash) = unit_hash(&name).filter(|h| name.ends_with(h)) else {
            continue;
        };
        plan.units += 1;
        if !live.contains(hash) && idle(&path, unused) {
            plan.gone.insert(hash.to_string());
        }
    }
    for folder in UNIT_FOLDERS {
        for (path, name) in entries(&profile.join(folder)) {
            if unit_hash(&name).is_some_and(|h| plan.gone.contains(h)) {
                plan.bytes += size(&path);
            }
        }
    }
    for (path, _) in entries(&profile.join("incremental")) {
        if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        plan.caches += 1;
        if idle(&path, CACHE_IDLE) {
            plan.cache_bytes += size(&path);
            plan.idle_caches.push(path);
        }
    }
    (plan.objects, plan.object_bytes) = leftover_objects(&profile.join("deps"), &plan.gone);
    Some(plan)
}

/// The object files in `deps` of programs (units not in `gone`) that the program's debug map no longer names: every
/// compile of an incremental unit links its objects into `deps` again under new names
/// (`<unit>.<part>.<compile>.rcgu.o`), and the old names, and the objects recompiled since, stay. Only for units with
/// objects of more than one compile whose program (`deps/<unit>`) reads as a Mach-O file naming some of them; anything
/// else is left as it is. With the bytes their removal frees (objects no other name keeps).
fn leftover_objects(deps: &Path, gone: &BTreeSet<String>) -> (Vec<PathBuf>, u64) {
    // By unit: its objects' names, by compile.
    let mut units: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for (_, name) in entries(deps) {
        let parts: Vec<&str> = name.split('.').collect();
        let [unit, _, compile, "rcgu", "o"] = parts[..] else {
            continue;
        };
        if unit_hash(unit).is_none_or(|h| !unit.ends_with(h) || gone.contains(h)) {
            continue;
        }
        units
            .entry(unit.to_string())
            .or_default()
            .entry(compile.to_string())
            .or_default()
            .push(name.clone());
    }
    let mut leftovers = Vec::new();
    for (unit, compiles) in units {
        if compiles.len() < 2 {
            continue;
        }
        let Some(named) = debug_map(&deps.join(&unit), deps) else {
            continue;
        };
        let objects: Vec<&String> = compiles.values().flatten().collect();
        if !objects.iter().any(|o| named.contains(*o)) {
            continue;
        }
        leftovers.extend(
            objects
                .into_iter()
                .filter(|o| !named.contains(*o))
                .map(|o| deps.join(o)),
        );
    }
    // An object is freed when every one of its names goes.
    let mut links: BTreeMap<(u64, u64), (u64, u64, u64)> = BTreeMap::new();
    for path in &leftovers {
        if let Ok(meta) = fs::symlink_metadata(path) {
            links
                .entry((meta.dev(), meta.ino()))
                .or_insert((0, meta.nlink(), meta.len()))
                .0 += 1;
        }
    }
    let bytes = links
        .values()
        .filter(|(names, links, _)| names == links)
        .map(|(_, _, size)| size)
        .sum();
    (leftovers, bytes)
}

/// The names, in the folder `dir`, of the object files the debug map of the 64-bit Mach-O program `exe` names (its
/// `N_OSO` symbols: where its debug information is read from). `None` when it isn't such a file.
fn debug_map(exe: &Path, dir: &Path) -> Option<BTreeSet<String>> {
    let word = |bytes: &[u8], at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let mut file = File::open(exe).ok()?;
    let mut header = [0; 32];
    file.read_exact(&mut header).ok()?;
    if word(&header, 0)? != 0xfeed_facf {
        return None;
    }
    let (count, size) = (word(&header, 16)?, word(&header, 20)? as usize);
    let mut commands = vec![0; size.min(1 << 24)];
    file.read_exact(&mut commands).ok()?;
    let mut at = 0;
    let mut symtab = None;
    for _ in 0..count {
        let (command, length) = (word(&commands, at)?, word(&commands, at + 4)? as usize);
        // LC_SYMTAB: where the symbols and their names are.
        if command == 0x2 {
            symtab = Some((
                word(&commands, at + 8)?,
                word(&commands, at + 12)?,
                word(&commands, at + 16)?,
                word(&commands, at + 20)?,
            ));
            break;
        }
        if length == 0 {
            return None;
        }
        at += length;
    }
    let (offset, symbols, names_at, names_size) = symtab?;
    file.seek(SeekFrom::Start(offset.into())).ok()?;
    let mut table = vec![0; (symbols as usize).checked_mul(16)?];
    file.read_exact(&mut table).ok()?;
    let mut named = BTreeSet::new();
    let mut text = vec![0; 4096];
    for symbol in table.chunks_exact(16) {
        // N_OSO: an object file of the debug map.
        let name = word(symbol, 0)?;
        if symbol[4] != 0x66 || name >= names_size {
            continue;
        }
        file.seek(SeekFrom::Start(u64::from(names_at) + u64::from(name)))
            .ok()?;
        let read = file.read(&mut text).ok()?;
        let end = text[..read].iter().position(|b| *b == 0)?;
        let path = Path::new(std::str::from_utf8(&text[..end]).ok()?);
        if path.parent() == Some(dir)
            && let Some(file_name) = path.file_name().and_then(OsStr::to_str)
        {
            named.insert(file_name.to_string());
        }
    }
    Some(named)
}

/// The entries of `folder` (path and name), when it is a folder and not a link to one; links among them are left out.
fn entries(folder: &Path) -> Vec<(PathBuf, String)> {
    if !fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir()) {
        return Vec::new();
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let (Ok(kind), Some(name)) = (
            entry.file_type(),
            entry.file_name().to_str().map(str::to_string),
        ) else {
            continue;
        };
        if !kind.is_symlink() {
            found.push((entry.path(), name));
        }
    }
    found
}

/// When something was last written in the folder `path`: the newest of its entries (a fingerprint folder's files, an
/// incremental cache's sessions), or the folder itself when it is empty.
fn newest(path: &Path) -> Option<SystemTime> {
    let times: Vec<SystemTime> = fs::read_dir(path)
        .ok()?
        .flatten()
        .filter_map(|e| {
            fs::symlink_metadata(e.path())
                .and_then(|m| m.modified())
                .ok()
        })
        .collect();
    match times.into_iter().max() {
        Some(t) => Some(t),
        None => fs::symlink_metadata(path).and_then(|m| m.modified()).ok(),
    }
}

/// The bytes under `path`, links not followed.
fn size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| size(&e.path()))
        .sum()
}

/// Removes a file or a folder with everything in it; a link is left as it is (never followed).
fn remove(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    let _ = if meta.file_type().is_symlink() {
        Ok(())
    } else if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
}

/// Removes the units `plan` found: a unit's fingerprint first (cargo then builds it again whatever is left of it).
fn remove_units(profile: &Path, plan: &Plan) {
    for folder in UNIT_FOLDERS {
        for (path, name) in entries(&profile.join(folder)) {
            if unit_hash(&name).is_some_and(|h| plan.gone.contains(h)) {
                remove(&path);
            }
        }
    }
}

/// The profile folders in `target`: real folders (not links) with cargo's `.fingerprint` folder and `.cargo-lock`
/// file, at its top or in a target triple's folder.
fn profiles(target: &Path) -> Vec<PathBuf> {
    let is_profile = |p: &Path| {
        fs::symlink_metadata(p.join(".fingerprint")).is_ok_and(|m| m.is_dir())
            && fs::symlink_metadata(p.join(".cargo-lock")).is_ok_and(|m| m.is_file())
    };
    let mut found = Vec::new();
    for (path, _) in entries(target) {
        if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        if is_profile(&path) {
            found.push(path);
        } else {
            for (inner, _) in entries(&path) {
                if fs::symlink_metadata(&inner).is_ok_and(|m| m.is_dir()) && is_profile(&inner) {
                    found.push(inner);
                }
            }
        }
    }
    found.sort();
    found
}

/// Sweeps each profile folder of `target`: shows what would go (`dry`), or removes it, unless it is more than half of
/// the folder and not `all`. Each folder is held with cargo's own lock meanwhile (one a build holds is left alone).
/// Says one line per folder with something to say (`quiet`: nothing for folders with nothing to remove).
fn sweep(
    target: &Path,
    now: SystemTime,
    unused: Duration,
    dry: bool,
    all: bool,
    quiet: bool,
) -> Result<(), String> {
    if !fs::symlink_metadata(target).is_ok_and(|m| m.is_dir())
        || !target.join("CACHEDIR.TAG").is_file()
    {
        return Err(format!("{} isn't cargo's target folder", target.display()));
    }
    let days = unused.as_secs() / 86_400;
    for profile in profiles(target) {
        let name = shown(&profile);
        let Ok(lock) = OpenOptions::new()
            .read(true)
            .write(true)
            .open(profile.join(".cargo-lock"))
        else {
            continue;
        };
        if lock.try_lock().is_err() {
            eprintln!("xtask sweep: {name}: a build is using it, left alone");
            continue;
        }
        let Some(plan) = plan(&profile, now, unused) else {
            if !quiet {
                eprintln!("xtask sweep: {name}: no configuration recorded yet, left alone");
            }
            continue;
        };
        let has_units = !plan.gone.is_empty();
        // Units go on their own only after a week of recording, and never more than half of them at once; idle caches
        // and leftover objects always.
        let units_now = has_units && (dry || all || !(plan.new || plan.too_much()));
        if !units_now && plan.idle_caches.is_empty() && plan.objects.is_empty() {
            if !quiet {
                eprintln!("xtask sweep: {name}: nothing unused for {days} days");
            }
        } else {
            let what = describe(&plan, days, units_now);
            if dry {
                eprintln!("xtask sweep: {name}: would remove {what}");
            } else {
                eprintln!("xtask sweep: {name}: removing {what}");
                if units_now {
                    remove_units(&profile, &plan);
                }
                for left in plan.idle_caches.iter().chain(&plan.objects) {
                    remove(left);
                }
            }
        }
        if has_units && plan.new && !all && !quiet {
            eprintln!(
                "xtask sweep: {name}: recorded for less than {days} days: its builds go on their own \
                 after that (`--delete` removes them now)"
            );
        } else if has_units && !plan.new && plan.too_much() && !all && !dry {
            eprintln!(
                "xtask sweep: {name}: {} of {} builds unused for {days} days: more than half of it, so they stay; \
                 `cargo xtask sweep` shows them, `cargo xtask sweep --delete` removes them",
                plan.gone.len(),
                plan.units
            );
        }
        drop(lock);
    }
    Ok(())
}

/// "37 of 812 builds unused for 7 days, 2 of 14 incremental caches unused for 6 hours, 1,034 object files programs no
/// longer use (3.1 GB)": the units only `with_units`.
fn describe(plan: &Plan, days: u64, with_units: bool) -> String {
    let mut parts = Vec::new();
    let mut bytes = plan.object_bytes + plan.cache_bytes;
    if with_units && !plan.gone.is_empty() {
        bytes += plan.bytes;
        parts.push(format!(
            "{} of {} builds unused for {days} days",
            plan.gone.len(),
            plan.units
        ));
    }
    if !plan.idle_caches.is_empty() {
        parts.push(format!(
            "{} of {} incremental caches unused for {} hours",
            plan.idle_caches.len(),
            plan.caches,
            CACHE_IDLE.as_secs() / 3600
        ));
    }
    if !plan.objects.is_empty() {
        parts.push(format!(
            "{} object files programs no longer use",
            plan.objects.len()
        ));
    }
    format!("{} ({})", parts.join(", "), gb(bytes))
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// The working folder `lsof -Fn` tells of.
fn folder_told(lsof: &str) -> Option<&Path> {
    lsof.lines()
        .find_map(|l| l.strip_prefix('n'))
        .map(Path::new)
}

/// Whether a cargo is at work in this repository: another project's builds don't hold this one's folder. One whose
/// working folder can't be read counts.
fn cargo_here() -> bool {
    let Ok(found) = Command::new("pgrep").args(["-x", "cargo"]).output() else {
        return true;
    };
    let root = crate::root();
    let root = root.canonicalize().unwrap_or(root);
    String::from_utf8_lossy(&found.stdout)
        .split_whitespace()
        .any(|pid| {
            Command::new("lsof")
                .args(["-a", "-p", pid, "-d", "cwd", "-Fn"])
                .output()
                .ok()
                .and_then(|o| {
                    folder_told(&String::from_utf8_lossy(&o.stdout)).map(|f| f.starts_with(&root))
                })
                .unwrap_or(true)
        })
}

/// Whether the target folder is somewhere else (`CARGO_TARGET_DIR`), or another build of this repository or a test run
/// is alive (a cargo, a stress runner, an app started from `target/`): then nothing is swept. The reason, when so.
fn not_now() -> Option<&'static str> {
    if std::env::var_os("CARGO_TARGET_DIR").is_some()
        || std::env::var_os("CARGO_BUILD_TARGET_DIR").is_some()
    {
        return Some("the target folder is set elsewhere");
    }
    let running = |args: &[&str]| {
        Command::new("pgrep")
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if cargo_here()
        || running(&["-x", "pw-stress"])
        || running(&["-f", "/target/[^/]+/Purowser\\.app/Contents/MacOS/"])
    {
        return Some("another build or test run is going");
    }
    None
}

/// Records the running xtask's own unit (built by `cargo xtask` before it runs).
fn record_xtask(now: SystemTime) {
    let target = crate::root().join("target");
    let Some((profile, units)) = std::env::current_exe()
        .ok()
        .and_then(|exe| units_of(&exe, &target).ok().flatten())
    else {
        return;
    };
    if units.is_empty() {
        return;
    }
    let used = Used::from([(profile, units.into_iter().collect())]);
    if let Err(why) = record("xtask", &used, now) {
        eprintln!("xtask sweep: {why}");
    }
}

/// After a command that built: removes idle incremental caches, and what no configuration used for 7 days unless that
/// is more than half of a folder. Never fails the command.
pub fn after_command() {
    if UNSURE.load(Ordering::Relaxed) {
        return;
    }
    if let Some(why) = not_now() {
        eprintln!("xtask sweep: skipped, {why}");
        return;
    }
    let now = SystemTime::now();
    record_xtask(now);
    if let Err(why) = sweep(
        &crate::root().join("target"),
        now,
        UNUSED,
        false,
        false,
        true,
    ) {
        eprintln!("xtask sweep: {why}");
    }
}

/// `cargo xtask sweep [--delete] [--days N]`: says what no configuration used for 7 (N) days in each profile folder;
/// `--delete` removes it, however much of the folder it is.
pub fn command(args: &[String]) -> Result<(), String> {
    let delete = args.iter().any(|a| a == "--delete");
    let days = match args.iter().position(|a| a == "--days") {
        Some(i) => args
            .get(i + 1)
            .and_then(|d| d.parse::<u64>().ok())
            .filter(|d| *d >= 1)
            .ok_or("--days takes a whole number of days, at least 1")?,
        None => UNUSED.as_secs() / 86_400,
    };
    if let Some(why) = not_now() {
        return Err(format!("sweep: not now, {why}"));
    }
    let now = SystemTime::now();
    record_xtask(now);
    sweep(
        &crate::root().join("target"),
        now,
        Duration::from_secs(days * 86_400),
        !delete,
        delete,
        false,
    )?;
    if !delete {
        eprintln!(
            "xtask sweep: nothing removed; `cargo xtask sweep --delete` removes what is listed"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIVE: &str = "1111111111111111";
    const OLD: &str = "2222222222222222";
    const NEW: &str = "3333333333333333";
    const DAY: u64 = 86_400;

    #[test]
    fn a_cargo_of_another_project_is_told_by_its_folder() {
        assert_eq!(
            folder_told("p812\nfcwd\nn/tmp/other project\n"),
            Some(Path::new("/tmp/other project"))
        );
        assert_eq!(folder_told(""), None);
    }

    /// A made-up target folder in a temporary folder (never the real one).
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Tree {
            let dir =
                std::env::temp_dir().join(format!("xtask-sweep-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("target")).unwrap();
            fs::write(
                dir.join("target/CACHEDIR.TAG"),
                "Signature: 8a477f597d28d172789f06886806bc55",
            )
            .unwrap();
            Tree(dir)
        }

        fn target(&self) -> PathBuf {
            self.0.join("target")
        }

        /// A file `days` old under the target folder.
        fn file(&self, rel: &str, days: u64) -> PathBuf {
            let path = self.target().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, rel).unwrap();
            age(&path, days);
            path
        }

        /// A profile folder `debug` with units `LIVE` (recorded), `OLD` and `NEW` (neither), their files 10 days old
        /// but `NEW`'s, written today; its sets kept for 8 days.
        fn profile(&self) -> PathBuf {
            for (hash, days) in [(LIVE, 10), (OLD, 10), (NEW, 0)] {
                self.file(&format!("debug/.fingerprint/dep-{hash}/lib-dep"), days);
                self.file(&format!("debug/.fingerprint/dep-{hash}/lib-dep.json"), days);
                self.file(&format!("debug/deps/libdep-{hash}.rlib"), days);
                self.file(&format!("debug/deps/libdep-{hash}.rmeta"), days);
                self.file(&format!("debug/deps/dep-{hash}.d"), days);
                self.file(&format!("debug/deps/dep-{hash}.abc123.rcgu.o"), days);
                self.file(&format!("debug/build/dep-{hash}/out/generated.rs"), days);
            }
            self.file("debug/.cargo-lock", 10);
            let profile = self.target().join("debug");
            let used = Used::from([(profile.clone(), BTreeSet::from([LIVE.to_string()]))]);
            record(
                "check",
                &used,
                SystemTime::now() - Duration::from_secs(8 * DAY),
            )
            .unwrap();
            record("it", &used, SystemTime::now()).unwrap();
            profile
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn age(path: &Path, days: u64) {
        let t = SystemTime::now() - Duration::from_secs(days * DAY);
        let times = fs::FileTimes::new().set_modified(t).set_accessed(t);
        File::open(path).unwrap().set_times(times).unwrap();
    }

    fn sweep_now(tree: &Tree, dry: bool, all: bool) -> Result<(), String> {
        sweep(&tree.target(), SystemTime::now(), UNUSED, dry, all, true)
    }

    fn unit_files(profile: &Path, hash: &str) -> Vec<bool> {
        [
            format!(".fingerprint/dep-{hash}"),
            format!("deps/libdep-{hash}.rlib"),
            format!("deps/libdep-{hash}.rmeta"),
            format!("deps/dep-{hash}.d"),
            format!("deps/dep-{hash}.abc123.rcgu.o"),
            format!("build/dep-{hash}"),
        ]
        .iter()
        .map(|rel| profile.join(rel).exists())
        .collect()
    }

    #[test]
    fn unit_hash_reads_cargos_names() {
        assert_eq!(
            unit_hash("libpw_core-d60433452fa442e9.rlib"),
            Some("d60433452fa442e9")
        );
        assert_eq!(
            unit_hash("purowser-90ef634cb5832d69"),
            Some("90ef634cb5832d69")
        );
        assert_eq!(
            unit_hash("pw-macos-4dd058e8b70222f5"),
            Some("4dd058e8b70222f5")
        );
        assert_eq!(
            unit_hash("xtask-e36b9bfdfd386679.00l7wic0upivmfhn362v8p3sq.0kspqe4.rcgu.o"),
            Some("e36b9bfdfd386679")
        );
        for name in [
            "purowser",
            "libfoo-0123.rlib",
            "foo-0123456789ABCDEF",
            "foo-0123456789abcdef0",
            "foo-0123456789abcdef-x",
            "",
        ] {
            assert_eq!(unit_hash(name), None, "{name}");
        }
    }

    #[test]
    fn json_strings_read_cargos_messages() {
        let line = r#"{"reason":"compiler-artifact","target":{"src_path":"/a/\"filenames\":[x]"},"filenames":["/t/a\"b","/t/c\\dA"],"executable":null,"fresh":true}"#;
        assert_eq!(
            json_strings(line, "filenames"),
            Some(vec!["/t/a\"b".to_string(), "/t/c\\dA".to_string()])
        );
        assert_eq!(json_strings(line, "executable"), None);
        assert_eq!(
            json_strings(r#"{"out_dir":"/t/x"}"#, "out_dir"),
            Some(vec!["/t/x".to_string()])
        );
        assert_eq!(json_strings(r#"{"filenames":["/t/a"#, "filenames"), None);
    }

    #[test]
    fn cargo_messages_name_the_units_used_and_a_copied_up_binary_its_own() {
        let tree = Tree::new("messages");
        let target = tree.target();
        let t = target.display();
        // Two builds of the binary; the one copied up is the bigger one. Its name has a `-`, its copies' a `_`.
        fs::create_dir_all(target.join("debug/deps")).unwrap();
        fs::write(target.join(format!("debug/deps/my_app-{OLD}")), "old").unwrap();
        fs::write(target.join(format!("debug/deps/my_app-{NEW}")), "newer").unwrap();
        fs::write(target.join("debug/my-app"), "newer").unwrap();
        let messages: Vec<String> = [
            format!(
                r#"{{"reason":"compiler-artifact","filenames":["{t}/debug/deps/libdep-{LIVE}.rlib","{t}/debug/deps/libdep-{LIVE}.rmeta"],"executable":null,"fresh":true}}"#
            ),
            format!(
                r#"{{"reason":"compiler-artifact","filenames":["{t}/debug/my-app"],"executable":"{t}/debug/my-app","fresh":false}}"#
            ),
            format!(
                r#"{{"reason":"build-script-executed","package_id":"x","out_dir":"{t}/debug/build/dep-{OLD}/out"}}"#
            ),
            r#"{"reason":"build-finished","success":true}"#.to_string(),
        ]
        .into();
        let used = units_used(&messages, &target).unwrap();
        assert_eq!(
            used,
            Used::from([(
                target.join("debug"),
                BTreeSet::from([LIVE.to_string(), NEW.to_string(), OLD.to_string()])
            )])
        );
        // The copy no longer matches either: both stay.
        fs::write(target.join("debug/my-app"), "something else").unwrap();
        let mut both = copied_from(&target.join("debug"), "my-app").unwrap();
        both.sort();
        assert_eq!(both, [OLD, NEW]);
        // A build that didn't finish, or named nothing, is not trusted; nor one with a copied-up file that matches
        // nothing in deps.
        assert!(units_used(&messages[..3], &target).is_err());
        assert!(units_used(&messages[3..], &target).is_err());
        fs::write(target.join("debug/other"), "x").unwrap();
        let mut unmatched = messages.clone();
        unmatched.insert(
            0,
            format!(r#"{{"reason":"compiler-artifact","filenames":["{t}/debug/other"],"executable":null}}"#),
        );
        assert!(units_used(&unmatched, &target).is_err());
    }

    #[test]
    fn a_sweep_removes_only_units_no_configuration_used_and_old() {
        let tree = Tree::new("sweep");
        let profile = tree.profile();
        // Things that are never a sweep's: the profile folder's own files, folders that aren't profiles, names
        // without a hash, an old incremental cache next to one compiled into today.
        let own = [
            tree.file("debug/Purowser.app/Contents/MacOS/purowser", 10),
            tree.file("debug/purowser", 10),
            tree.file("debug/deps/weird", 10),
            tree.file("sparkle-2.11.0/Sparkle.framework/Sparkle", 10),
            tree.file("tmp/scratch", 10),
        ];
        tree.file("debug/incremental/old_crate-1abc/s-old/dep-graph.bin", 10);
        age(&profile.join("incremental/old_crate-1abc/s-old"), 10);
        tree.file("debug/incremental/new_crate-2def/s-new/dep-graph.bin", 0);

        sweep_now(&tree, true, false).unwrap();
        assert!(
            unit_files(&profile, OLD).iter().all(|e| *e),
            "a dry run removes nothing"
        );

        // An incremental cache goes by hours, not days: this one was last compiled into yesterday.
        tree.file("debug/incremental/idle_crate-3ghi/s-idle/dep-graph.bin", 1);
        age(&profile.join("incremental/idle_crate-3ghi/s-idle"), 1);
        sweep_now(&tree, false, false).unwrap();
        assert!(!profile.join("incremental/idle_crate-3ghi").exists());
        assert!(
            unit_files(&profile, LIVE).iter().all(|e| *e),
            "recorded: stays"
        );
        assert!(
            unit_files(&profile, NEW).iter().all(|e| *e),
            "compiled today: stays"
        );
        assert!(
            unit_files(&profile, OLD).iter().all(|e| !*e),
            "neither: goes, every part"
        );
        assert!(!profile.join("incremental/old_crate-1abc").exists());
        assert!(profile.join("incremental/new_crate-2def").exists());
        assert!(own.iter().all(|p| p.exists()));
        assert!(profile.join(".cargo-lock").exists() && profile.join(LEDGER).exists());
    }

    #[test]
    fn a_folder_is_swept_on_its_own_only_after_a_week_of_recording() {
        let tree = Tree::new("week");
        let profile = tree.profile();
        let used = Used::from([(profile.clone(), BTreeSet::from([LIVE.to_string()]))]);
        fs::remove_file(profile.join(LEDGER)).unwrap();
        record(
            "it",
            &used,
            SystemTime::now() - Duration::from_secs(6 * DAY),
        )
        .unwrap();
        tree.file("debug/incremental/idle_crate-3ghi/s-idle/dep-graph.bin", 1);
        age(&profile.join("incremental/idle_crate-3ghi/s-idle"), 1);
        sweep_now(&tree, false, false).unwrap();
        assert!(
            unit_files(&profile, OLD).iter().all(|e| *e),
            "recorded for 6 days: not yet"
        );
        assert!(
            !profile.join("incremental/idle_crate-3ghi").exists(),
            "an idle cache doesn't wait for the week"
        );
        sweep_now(&tree, false, true).unwrap();
        assert!(
            unit_files(&profile, OLD).iter().all(|e| !*e),
            "asked for: now"
        );
        assert!(unit_files(&profile, LIVE).iter().all(|e| *e));
    }

    #[test]
    fn nothing_goes_from_a_folder_without_a_recorded_set() {
        let tree = Tree::new("unrecorded");
        let profile = tree.profile();
        fs::remove_file(profile.join(LEDGER)).unwrap();
        sweep_now(&tree, false, true).unwrap();
        assert!(unit_files(&profile, OLD).iter().all(|e| *e));
        // A set older than 30 days counts as none.
        let used = Used::from([(profile.clone(), BTreeSet::from([LIVE.to_string()]))]);
        record(
            "it",
            &used,
            SystemTime::now() - Duration::from_secs(31 * DAY),
        )
        .unwrap();
        sweep_now(&tree, false, true).unwrap();
        assert!(unit_files(&profile, OLD).iter().all(|e| *e));
    }

    #[test]
    fn more_than_half_of_a_folder_waits_for_an_explicit_delete() {
        let tree = Tree::new("half");
        let profile = tree.profile();
        // Today's unit was compiled 10 days ago too: two of three would go.
        for rel in [
            format!(".fingerprint/dep-{NEW}/lib-dep"),
            format!(".fingerprint/dep-{NEW}/lib-dep.json"),
        ] {
            age(&profile.join(rel), 10);
        }
        sweep_now(&tree, false, false).unwrap();
        assert!(unit_files(&profile, OLD).iter().all(|e| *e));
        assert!(unit_files(&profile, NEW).iter().all(|e| *e));
        sweep_now(&tree, false, true).unwrap();
        assert!(unit_files(&profile, OLD).iter().all(|e| !*e));
        assert!(unit_files(&profile, NEW).iter().all(|e| !*e));
        assert!(unit_files(&profile, LIVE).iter().all(|e| *e));
    }

    #[test]
    fn links_are_never_followed_or_removed() {
        let tree = Tree::new("links");
        let profile = tree.profile();
        let outside = tree.0.join("outside");
        fs::create_dir_all(outside.join(".fingerprint")).unwrap();
        fs::write(outside.join("keep"), "x").unwrap();
        fs::write(outside.join(".cargo-lock"), "").unwrap();
        // A link named like an unused unit, and a linked "profile folder".
        std::os::unix::fs::symlink(&outside, profile.join(format!("deps/libdep-{OLD}.dylib")))
            .unwrap();
        std::os::unix::fs::symlink(&outside, tree.target().join("linked")).unwrap();
        sweep_now(&tree, false, true).unwrap();
        assert!(outside.join("keep").exists());
        assert!(fs::symlink_metadata(profile.join(format!("deps/libdep-{OLD}.dylib"))).is_ok());
        assert!(unit_files(&profile, OLD).iter().all(|e| !*e));
    }

    #[test]
    fn a_folder_that_is_not_cargos_or_is_in_use_is_left_alone() {
        let tree = Tree::new("refused");
        let profile = tree.profile();
        let held = File::options()
            .read(true)
            .write(true)
            .open(profile.join(".cargo-lock"))
            .unwrap();
        held.lock().unwrap();
        sweep_now(&tree, false, true).unwrap();
        assert!(
            unit_files(&profile, OLD).iter().all(|e| *e),
            "a build holds it"
        );
        drop(held);
        fs::remove_file(tree.target().join("CACHEDIR.TAG")).unwrap();
        assert!(sweep_now(&tree, false, true).is_err());
        assert!(unit_files(&profile, OLD).iter().all(|e| *e));
    }

    #[test]
    fn each_configuration_keeps_its_latest_set_for_30_days() {
        let tree = Tree::new("ledger");
        let profile = tree.target().join("debug");
        fs::create_dir_all(&profile).unwrap();
        let set = |hash: &str| Used::from([(profile.clone(), BTreeSet::from([hash.to_string()]))]);
        let now = SystemTime::now();
        record("old", &set(OLD), now - Duration::from_secs(31 * DAY)).unwrap();
        record("check", &set(OLD), now).unwrap();
        record("it", &set(LIVE), now).unwrap();
        record("check", &set(NEW), now).unwrap();
        let ledger = read_ledger(&profile.join(LEDGER));
        assert_eq!(ledger.since, secs(now - Duration::from_secs(31 * DAY)));
        let sets = ledger.sets;
        assert_eq!(sets.keys().collect::<Vec<_>>(), ["check", "it"]);
        assert_eq!(sets["check"].1, BTreeSet::from([NEW.to_string()]));
        assert_eq!(sets["it"], (secs(now), BTreeSet::from([LIVE.to_string()])));
    }

    /// A 64-bit Mach-O program whose debug map names `objects` (and one other symbol).
    fn program(objects: &[PathBuf]) -> Vec<u8> {
        let mut names = vec![0u8];
        let mut symbols: Vec<u8> = Vec::new();
        for (kind, name) in objects
            .iter()
            .map(|o| (0x66u8, o.to_str().unwrap()))
            .chain([(0x0f, "_main")])
        {
            symbols.extend((names.len() as u32).to_le_bytes());
            symbols.extend([kind, 1, 0, 0]);
            symbols.extend(0u64.to_le_bytes());
            names.extend(name.as_bytes());
            names.push(0);
        }
        let symbols_at = 32 + 24;
        let names_at = symbols_at + symbols.len();
        let mut file = Vec::new();
        // The header (magic, arm64, executable, one load command of 24 bytes), then LC_SYMTAB.
        for word in [
            0xfeed_facf,
            0x0100_000c,
            0,
            2,
            1,
            24,
            0,
            0,
            2,
            24,
            symbols_at as u32,
            (symbols.len() / 16) as u32,
            names_at as u32,
            names.len() as u32,
        ] {
            file.extend(u32::to_le_bytes(word));
        }
        file.extend(symbols);
        file.extend(names);
        file
    }

    #[test]
    fn object_files_a_program_no_longer_names_go_and_nothing_else() {
        let tree = Tree::new("objects");
        let deps = tree.target().join("debug/deps");
        fs::create_dir_all(&deps).unwrap();
        let o = |name: &str| deps.join(name);
        // The program, compiled twice: part c1 reused (one object, two names), part c2 compiled again.
        fs::write(o(&format!("app-{LIVE}.c1.aaaaaaa.rcgu.o")), "c1").unwrap();
        fs::hard_link(
            o(&format!("app-{LIVE}.c1.aaaaaaa.rcgu.o")),
            o(&format!("app-{LIVE}.c1.bbbbbbb.rcgu.o")),
        )
        .unwrap();
        fs::write(o(&format!("app-{LIVE}.c2.aaaaaaa.rcgu.o")), "c2 before").unwrap();
        fs::write(o(&format!("app-{LIVE}.c2.bbbbbbb.rcgu.o")), "c2").unwrap();
        let named = [
            o(&format!("app-{LIVE}.c1.bbbbbbb.rcgu.o")),
            o(&format!("app-{LIVE}.c2.bbbbbbb.rcgu.o")),
        ];
        fs::write(o(&format!("app-{LIVE}")), program(&named)).unwrap();
        // Left as they are: the objects of one compile; of a program that isn't Mach-O; of one naming none of them.
        fs::write(o(&format!("one-{OLD}.c1.aaaaaaa.rcgu.o")), "x").unwrap();
        fs::write(o(&format!("one-{OLD}")), program(&[])).unwrap();
        for unit in ["junk", "none"] {
            fs::write(o(&format!("{unit}-{NEW}.c1.aaaaaaa.rcgu.o")), "x").unwrap();
            fs::write(o(&format!("{unit}-{NEW}.c1.bbbbbbb.rcgu.o")), "y").unwrap();
        }
        fs::write(o(&format!("junk-{NEW}")), "not a program").unwrap();
        fs::write(
            o(&format!("none-{NEW}")),
            program(&[o("elsewhere-0000000000000000.c1.bbbbbbb.rcgu.o")]),
        )
        .unwrap();

        let (mut leftovers, bytes) = leftover_objects(&deps, &BTreeSet::new());
        leftovers.sort();
        assert_eq!(
            leftovers,
            [
                o(&format!("app-{LIVE}.c1.aaaaaaa.rcgu.o")),
                o(&format!("app-{LIVE}.c2.aaaaaaa.rcgu.o"))
            ]
        );
        assert_eq!(
            bytes,
            "c2 before".len() as u64,
            "the old name of c1 frees nothing: its object is still named"
        );
        // A unit that goes whole is not counted twice.
        assert!(
            leftover_objects(&deps, &BTreeSet::from([LIVE.to_string()]))
                .0
                .is_empty()
        );
    }

    #[test]
    fn leftover_objects_go_even_in_a_folders_first_week() {
        let tree = Tree::new("objects-week");
        let profile = tree.profile();
        fs::remove_file(profile.join(LEDGER)).unwrap();
        let used = Used::from([(profile.clone(), BTreeSet::from([LIVE.to_string()]))]);
        record(
            "it",
            &used,
            SystemTime::now() - Duration::from_secs(6 * DAY),
        )
        .unwrap();
        let deps = profile.join("deps");
        let old = deps.join(format!("app-{LIVE}.c1.aaaaaaa.rcgu.o"));
        let new = deps.join(format!("app-{LIVE}.c1.bbbbbbb.rcgu.o"));
        fs::write(&old, "old").unwrap();
        fs::write(&new, "new").unwrap();
        fs::write(
            deps.join(format!("app-{LIVE}")),
            program(std::slice::from_ref(&new)),
        )
        .unwrap();
        sweep_now(&tree, false, false).unwrap();
        assert!(!old.exists() && new.exists());
        assert!(
            unit_files(&profile, OLD).iter().all(|e| *e),
            "an unused build waits for the week"
        );
    }
}
