//! What a step of an agent is called in the browser's own windows: a sentence ("Clicked “Add to Cart”"), a sign, why it
//! didn't work and what came of it. For the user only, in their language: nothing here goes to an agent.

use serde::Serialize;
use serde_json::Value;

use crate::control::look::Kind;

/// How a step went, or how far it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// It is under way.
    Going,
    /// The user is being asked.
    Waits,
    Done,
    Failed,
    /// The browser held it back: the agent has to say yes to it, or the user has.
    Held,
    /// The user said no, or didn't answer.
    Refused,
}

/// What a step aimed at.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Aim {
    pub node: Option<u32>,
    pub role: String,
    pub name: String,
    /// The part of a long name that it shows.
    pub shown: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sentence {
    /// `{name}` stands where the name goes, when there is one: it is drawn apart from the rest.
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What of the name stands on the page, for a line it is too long for.
    #[serde(skip)]
    pub shown: Option<String>,
    /// The name is a site's address: no quotes around it.
    #[serde(skip)]
    pub site: bool,
    /// Said without the agent's name before it: the user did it, or it is under way ("Now: …").
    #[serde(skip)]
    pub alone: bool,
}

/// A line under a step: what is worth knowing of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fact {
    pub sign: &'static str,
    pub text: String,
    pub how: How,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Plain,
    /// Something new on the page.
    New,
    /// Something in the way, or the user's to decide.
    Warn,
}

pub fn fact(sign: &'static str, how: How, text: impl Into<String>) -> Fact {
    let text = text.into();
    Fact { sign, text, how }
}

/// How much of an element's name a sentence has.
const NAME_IN_LINE: usize = 46;

type Words = fn() -> &'static str;

/// It is done, it couldn't be done, and what it is to do it.
struct Forms {
    done: Words,
    no: Words,
    to: Words,
}

macro_rules! forms {
    ($done:ident $no:ident $to:ident) => {
        Forms {
            done: pw_i18n::$done,
            no: pw_i18n::$no,
            to: pw_i18n::$to,
        }
    };
}

fn forms(method: &str, params: &Value, aimed: bool) -> Forms {
    let off = |key: &str| params.get(key) == Some(&Value::Bool(false));
    match method {
        "page.open" | "page.navigate" => forms!(STEP_OPEN STEP_OPEN_NO STEP_OPEN_TO),
        "page.back" => forms!(STEP_BACK STEP_BACK_NO STEP_BACK_TO),
        "page.forward" => forms!(STEP_FORWARD STEP_FORWARD_NO STEP_FORWARD_TO),
        "page.reload" => forms!(STEP_RELOAD STEP_RELOAD_NO STEP_RELOAD_TO),
        "page.dialog" if off("accept") => forms!(STEP_DIALOG_NO STEP_DIALOG_FAILED STEP_DIALOG_TO),
        "page.dialog" => forms!(STEP_DIALOG_YES STEP_DIALOG_FAILED STEP_DIALOG_TO),
        "page.close" => forms!(STEP_CLOSE STEP_CLOSE_NO STEP_CLOSE_TO),
        "page.screenshot" => forms!(STEP_PICTURE STEP_PICTURE_NO STEP_PICTURE_TO),
        "page.ask_help" => forms!(STEP_HELP STEP_HELP_NO STEP_HELP_TO),
        "page.fork_request" | "page.access_request" => {
            forms!(STEP_JOIN STEP_JOIN_NO STEP_JOIN_TO)
        }
        "act.click" => forms!(STEP_CLICK STEP_CLICK_NO STEP_CLICK_TO),
        "act.dblclick" => forms!(STEP_DBLCLICK STEP_DBLCLICK_NO STEP_DBLCLICK_TO),
        "act.type" | "act.fill" => forms!(STEP_TYPE STEP_TYPE_NO STEP_TYPE_TO),
        "act.fill_form" => forms!(STEP_FORM STEP_FORM_NO STEP_FORM_TO),
        "act.fill_secret" => forms!(STEP_SECRET STEP_SECRET_NO STEP_SECRET_TO),
        "act.fill_credential" => forms!(STEP_SIGN_IN STEP_SIGN_IN_NO STEP_SIGN_IN_TO),
        "act.select" => forms!(STEP_CHOOSE STEP_CHOOSE_NO STEP_CHOOSE_TO),
        "act.check" if off("checked") => forms!(STEP_UNCHECK STEP_UNCHECK_NO STEP_UNCHECK_TO),
        "act.check" => forms!(STEP_CHECK STEP_CHECK_NO STEP_CHECK_TO),
        "act.press" => forms!(STEP_PRESS STEP_PRESS_NO STEP_PRESS_TO),
        "act.hover" => forms!(STEP_HOVER STEP_HOVER_NO STEP_HOVER_TO),
        "act.focus" => forms!(STEP_FOCUS STEP_FOCUS_NO STEP_FOCUS_TO),
        "act.scroll" if aimed => forms!(STEP_SCROLL_AT STEP_SCROLL_AT_NO STEP_SCROLL_AT_TO),
        "act.scroll" => forms!(STEP_SCROLL STEP_SCROLL_NO STEP_SCROLL_TO),
        "act.drag" => forms!(STEP_DRAG STEP_DRAG_NO STEP_DRAG_TO),
        "act.upload" => forms!(STEP_UPLOAD STEP_UPLOAD_NO STEP_UPLOAD_TO),
        "act.paste" => forms!(STEP_PASTE STEP_PASTE_NO STEP_PASTE_TO),
        "act.copy_image" => forms!(STEP_COPY STEP_COPY_NO STEP_COPY_TO),
        "net.save" => forms!(STEP_SAVE STEP_SAVE_NO STEP_SAVE_TO),
        "net.fetch" | "net.send" | "net.replay" | "net.resolve" => {
            forms!(STEP_REQUEST STEP_REQUEST_NO STEP_REQUEST_TO)
        }
        "tree.view" | "tree.read" if words(params, "find").is_some() => {
            forms!(STEP_FIND STEP_FIND_NO STEP_FIND_TO)
        }
        "tree.view" | "tree.read" => forms!(STEP_READ STEP_READ_NO STEP_READ_TO),
        "tree.extract" => forms!(STEP_EXTRACT STEP_EXTRACT_NO STEP_EXTRACT_TO),
        "wait.text" | "wait.selector" => forms!(STEP_WAIT STEP_WAIT_NO STEP_WAIT_TO),
        "script.run" => forms!(STEP_SCRIPT STEP_SCRIPT_NO STEP_SCRIPT_TO),
        "workflow.run" => forms!(STEP_FLOW STEP_FLOW_NO STEP_FLOW_TO),
        _ => forms!(STEP_ACT STEP_ACT_NO STEP_ACT_TO),
    }
}

fn words<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    let said = params.get(key)?.as_str()?;
    (!said.is_empty()).then_some(said)
}

/// The site an address is on, as people say it.
pub fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    if !url.starts_with("http") {
        return url.to_string();
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// What a step did or was to do. `params` as the journal keeps them (`redact`), `url` where a navigation led.
pub fn sentence(
    method: &str,
    params: &Value,
    aim: Option<&Aim>,
    url: Option<&str>,
    state: State,
) -> Sentence {
    let plain = |words: Words| Sentence {
        text: words().to_string(),
        name: None,
        shown: None,
        site: false,
        alone: true,
    };
    match method {
        "tab.takeover" => return plain(pw_i18n::STEP_TOOK),
        "tab.return" => return plain(pw_i18n::STEP_GAVE),
        _ => {}
    }
    let name = match method {
        "page.open" | "page.navigate" => url.or_else(|| words(params, "url")).map(host),
        "net.fetch" | "net.send" | "net.replay" | "net.resolve" => words(params, "url").map(host),
        "act.press" => words(params, "key").map(str::to_string),
        "tree.view" | "tree.read" => words(params, "find").map(str::to_string),
        "wait.text" => words(params, "text").map(str::to_string),
        "wait.selector" => words(params, "selector").map(str::to_string),
        "workflow.run" => words(params, "name").map(str::to_string),
        "net.save" => words(params, "name")
            .or_else(|| words(params, "url"))
            .map(|n| n.rsplit('/').next().unwrap_or(n).to_string()),
        _ => aim.map(|a| a.name.trim().to_string()),
    }
    .filter(|n| !n.is_empty());
    let shown = aim.filter(|a| name.as_deref() == Some(a.name.trim()));
    let shown = shown.and_then(|a| a.shown.clone());
    let forms = forms(method, params, aim.is_some());
    let form = match state {
        State::Done => forms.done,
        State::Failed => forms.no,
        _ => forms.to,
    };
    let mut text = form().to_string();
    if method == "act.select" {
        let choice = words(params, "label").or_else(|| words(params, "value"));
        text = pw_i18n::fill(&text, &[("label", choice.unwrap_or("…"))]);
    }
    if name.is_none() {
        text = pw_i18n::fill(&text, &[("name", pw_i18n::STEP_SOMETHING())]);
    }
    let around = match state {
        State::Done | State::Failed => None,
        State::Going => Some(pw_i18n::STEP_NOW()),
        State::Waits => Some(pw_i18n::STEP_WANTS()),
        State::Held | State::Refused => Some(pw_i18n::STEP_WANTED()),
    };
    if let Some(around) = around {
        text = pw_i18n::fill(around, &[("do", &text)]);
    }
    // Words that begin with what is to be done begin a sentence now.
    let mut letters = text.chars();
    if let Some(first) = letters.next().filter(|c| c.is_lowercase()) {
        // (Turkish has two of them: a large `i` keeps its dot there.)
        let first: String = match first {
            'i' if pw_i18n::LANGUAGE_CODE() == "tr" => "İ".into(),
            c => c.to_uppercase().collect(),
        };
        text = format!("{first}{}", letters.as_str());
    }
    Sentence {
        text,
        name,
        shown,
        site: matches!(
            method,
            "page.open" | "page.navigate" | "net.fetch" | "net.send" | "net.replay" | "net.resolve"
        ),
        alone: state == State::Going,
    }
}

/// A sentence in one piece, beginning with who did it: "claude clicked “Add to Cart”". Of a name too long for a line stand
/// the words the element shows, if it has told of any, or else its beginning.
pub fn line(said: &Sentence, agent: Option<&str>) -> String {
    let long = |name: &str| name.chars().count() > NAME_IN_LINE;
    let short = said.shown.as_deref().filter(|shown| !long(shown));
    let short = short.filter(|_| said.name.as_deref().is_some_and(long));
    let name = said.name.as_deref().map(|name| match short {
        Some(shown) if name.starts_with(shown) => shown.to_string(),
        // (That something came before them may be what matters: "I accept … and wish to continue".)
        Some(shown) => format!("…{shown}"),
        None => cut(name, NAME_IN_LINE),
    });
    told(said, name, agent)
}

/// The same with the whole name.
pub fn whole(said: &Sentence, agent: Option<&str>) -> String {
    told(said, said.name.clone(), agent)
}

fn told(said: &Sentence, name: Option<String>, agent: Option<&str>) -> String {
    let name = name.map(|name| match said.site {
        true => name,
        false => format!("“{name}”"),
    });
    let whole = |text: &str| pw_i18n::fill(text, &[("name", name.as_deref().unwrap_or_default())]);
    let Some(agent) = agent.filter(|_| !said.alone) else {
        return whole(&said.text);
    };
    let mut letters = said.text.chars();
    let first: String = match letters.next() {
        Some('I') if pw_i18n::LANGUAGE_CODE() == "tr" => "ı".into(),
        Some('İ') => "i".into(),
        Some(c) => c.to_lowercase().collect(),
        None => String::new(),
    };
    // (Filled in last: the name may hold braces.)
    format!("{agent} {}", whole(&format!("{first}{}", letters.as_str())))
}

/// The colour a step wears: its element's, where it aimed at one. An element whose role doesn't say what it is for
/// (it wasn't found, or it is a plain box of the page's own) is what was done to it.
pub fn kind(method: &str, aim: Option<&Aim>) -> Kind {
    let Some(aim) = aim.filter(|_| method.starts_with("act.")) else {
        return Kind::Group;
    };
    match method {
        // (Several: its aim is the last of them.)
        "act.fill_form" => Some(Kind::Field),
        _ => Kind::named(&aim.role),
    }
    .unwrap_or(match method {
        "act.type" | "act.select" => Kind::Field,
        "act.check" => Kind::Choice,
        _ if method.starts_with("act.fill") => Kind::Field,
        _ => Kind::Button,
    })
}

/// The sign of a step, by its name in the panel's script.
pub fn sign(method: &str, params: &Value, aim: Option<&Aim>) -> &'static str {
    match method {
        "page.open" | "page.navigate" | "page.reload" | "page.dialog" | "page.screenshot" => {
            "frame"
        }
        "page.back" => "back",
        "page.forward" => "next",
        "page.close" => "close",
        "page.ask_help"
        | "page.fork_request"
        | "page.access_request"
        | "act.fill_secret"
        | "tab.takeover"
        | "tab.return" => "person",
        "act.press" => "key",
        "act.scroll" | "net.save" => "down",
        "net.fetch" | "net.send" | "net.replay" | "net.resolve" => "send",
        "tree.view" | "tree.read" if words(params, "find").is_some() => "more",
        "wait.text" | "wait.selector" => "more",
        "tree.view" | "tree.read" | "tree.extract" => "group",
        "script.run" => "code",
        "workflow.run" => "play",
        "act.fill_form" => "field",
        "act.select" => "menu",
        _ if aim.is_some_and(|aim| aim.role == "combobox") => "menu",
        _ if aim.is_none() => "button",
        _ => match kind(method, aim) {
            Kind::Link => "link",
            Kind::Button => "button",
            Kind::Field => "field",
            Kind::Choice => "choice",
            Kind::Group => "group",
        },
    }
}

/// Why a step didn't work, for somebody who watched it: `kind` and `reason` as the error says them, `over` what lay over
/// the element.
pub fn why(method: &str, kind: &str, reason: Option<&str>, over: Option<&str>) -> Fact {
    let warn = |sign, text: &str| fact(sign, How::Warn, text);
    match (kind, reason.unwrap_or_default()) {
        (_, "covered") => match over.and_then(called) {
            Some(over) => warn(
                "covered",
                &pw_i18n::fill(pw_i18n::STEP_WHY_COVERED_BY(), &[("over", over)]),
            ),
            None => warn("covered", pw_i18n::STEP_WHY_COVERED()),
        },
        (_, "moving" | "moved_at_press" | "frame_moved") => warn("no", pw_i18n::STEP_WHY_MOVED()),
        (_, "changed_at_press") => warn("no", pw_i18n::STEP_WHY_CHANGED()),
        (_, "invisible" | "cut_off" | "outside the viewport" | "outside the frame") => {
            warn("no", pw_i18n::STEP_WHY_INVISIBLE())
        }
        (_, "disabled" | "option disabled") => warn("no", pw_i18n::STEP_WHY_OFF()),
        (_, "dialog") => warn("frame", pw_i18n::STEP_WHY_DIALOG()),
        ("paused_by_user", _) => fact("person", How::Plain, pw_i18n::STEP_WHY_YOURS()),
        ("ref_stale" | "ref_not_found", _) => warn("no", pw_i18n::STEP_WHY_GONE()),
        ("timeout", _) if method.starts_with("wait.") => warn("no", pw_i18n::STEP_WHY_NOT_SEEN()),
        ("timeout", _) => warn("no", pw_i18n::STEP_WHY_LATE()),
        ("nav_failed", _) => warn("no", pw_i18n::STEP_WHY_NOT_LOADED()),
        ("forbidden", _) => warn("hand", pw_i18n::STEP_WHY_FORBIDDEN()),
        ("needs_confirmation", _) => warn("hand", pw_i18n::STEP_WHY_HELD()),
        ("challenge_pending", _) => warn("person", pw_i18n::STEP_WHY_CHECK()),
        ("unresponsive" | "engine_crashed", _) => warn("no", pw_i18n::STEP_WHY_NO_ANSWER()),
        ("script_failed", _) => warn("no", pw_i18n::STEP_WHY_SCRIPT()),
        _ => warn("no", pw_i18n::STEP_WHY_OTHER()),
    }
}

/// The name in what an error calls something of the page: `button “Accept all” in dialog “Cookies”`. Its other words are
/// for agents.
fn called(what: &str) -> Option<&str> {
    let from = what.find('“')? + '“'.len_utf8();
    let mut open = 1;
    let end = what[from..].char_indices().find(|(_, c)| {
        open += match c {
            '“' => 1,
            '”' => -1,
            _ => 0,
        };
        open == 0
    });
    // (A name that was cut may have lost one of its own.)
    let to = end.map(|(at, _)| at).or_else(|| what[from..].rfind('”'))?;
    Some(what[from..from + to].trim()).filter(|name| !name.is_empty())
}

/// What came of an action beside the page itself, from its result's `effects`.
pub fn came_of(effects: &Value) -> Vec<Fact> {
    let list = |key: &str| -> Vec<&str> {
        let all = effects.get(key).and_then(Value::as_array);
        all.map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    };
    let new = |sign, words: Words, key: &str, what: &str| {
        fact(sign, How::New, pw_i18n::fill(words(), &[(key, what)]))
    };
    let mut out = Vec::new();
    for text in list("dialogs") {
        out.push(new("frame", pw_i18n::STEP_CAME_DIALOG, "text", text));
    }
    match list("pages").len() {
        0 => {}
        1 => out.push(fact("frame", How::New, pw_i18n::STEP_CAME_TAB())),
        n => out.push(new("frame", pw_i18n::STEP_CAME_TABS, "n", &n.to_string())),
    }
    for file in list("downloads") {
        out.push(new("down", pw_i18n::STEP_CAME_FILE, "file", file));
    }
    if let Some(files) = Some(list("files").join(", ")).filter(|f| !f.is_empty()) {
        out.push(new("check", pw_i18n::STEP_CAME_HOLDS, "files", &files));
    }
    // `role “name”: words`: the words.
    if let Some(said) = list("said").first() {
        let words = said.split_once(": ").map_or(*said, |(_, words)| words);
        out.push(new("spark", pw_i18n::STEP_CAME_WORDS, "text", words));
    }
    out
}

/// The name an agent's tools have for a call.
fn tool(method: &str) -> &str {
    match method {
        "page.open" => "open_page",
        "page.close" => "close_page",
        "page.ask_help" => "ask_user_help",
        "act.dblclick" => "click",
        "act.fill_secret" => "ask_user_to_fill",
        "act.fill_credential" => "sign_in_field",
        "wait.text" | "wait.selector" => "wait_for",
        "net.save" => "save_file",
        "script.run" => "run_script",
        "workflow.run" => "run_workflow",
        _ => method.split_once('.').map_or(method, |(_, name)| name),
    }
}

/// A call as the agent made it, in short: `click {"ref": 60}`. Typed words are told by their length.
pub fn call(method: &str, params: &Value) -> String {
    // What is the same in every call, or says nothing.
    const LEFT_OUT: &[&str] = &[
        "page",
        "request_id",
        "confirm",
        "expect_state",
        "session",
        "now",
    ];
    let mut all: Vec<(&str, &Value)> = Vec::new();
    for (key, v) in params.as_object().into_iter().flatten() {
        match v {
            Value::Object(target) if key == "target" => {
                all.extend(target.iter().map(|(k, v)| (k.as_str(), v)));
            }
            Value::Null | Value::Bool(false) => {}
            _ if LEFT_OUT.contains(&key.as_str()) => {}
            _ => all.push((key, v)),
        }
    }
    if method == "act.dblclick" {
        all.push(("double", &Value::Bool(true)));
    }
    // What it is about first.
    all.sort_by_key(|(key, _)| !matches!(*key, "ref" | "selector" | "point" | "url"));
    let all: Vec<String> = all
        .into_iter()
        .map(|(key, v)| format!("\"{key}\": {}", said(v)))
        .collect();
    cut(&format!("{} {{{}}}", tool(method), all.join(", ")), 400)
}

/// At most `most` characters of it.
pub fn cut(s: &str, most: usize) -> String {
    match s.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", s[..at].trim_end()),
        None => s.to_string(),
    }
}

/// A value of a call: JSON, with typed words as `[10 characters]`.
fn said(v: &Value) -> String {
    match v {
        Value::String(s) => match s
            .strip_prefix("[redacted ")
            .and_then(|s| s.strip_suffix(" chars]"))
        {
            Some(n) => pw_i18n::fill(pw_i18n::STEP_CHARS(), &[("n", n)]),
            None => v.to_string(),
        },
        Value::Array(all) => {
            let all: Vec<String> = all.iter().map(said).collect();
            format!("[{}]", all.join(", "))
        }
        Value::Object(all) => {
            let all: Vec<String> = all
                .iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| format!("\"{k}\": {}", said(v)))
                .collect();
            format!("{{{}}}", all.join(", "))
        }
        _ => v.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn click(name: &str, state: State) -> Sentence {
        let aim = Aim {
            node: Some(60),
            role: "button".into(),
            name: name.into(),
            shown: None,
        };
        let params = json!({ "target": { "ref": 60 } });
        sentence("act.click", &params, Some(&aim), None, state)
    }

    #[test]
    fn a_step_is_a_sentence() {
        let said = |state| click("Add to Cart", state).text;
        assert_eq!(said(State::Done), "Clicked {name}");
        assert_eq!(said(State::Failed), "Couldn’t click {name}");
        assert_eq!(said(State::Waits), "Wants to click {name}");
        assert_eq!(said(State::Refused), "Wanted to click {name}");
        assert_eq!(said(State::Going), "Now: click {name}");
        // One without a name is still a sentence.
        let bare = click(" ", State::Done);
        assert_eq!(
            (bare.text.as_str(), bare.name),
            ("Clicked an element", None)
        );
        let open = sentence(
            "page.open",
            &json!({ "url": "burr grinder" }),
            None,
            Some("https://www.example.com/a?b"),
            State::Done,
        );
        assert_eq!(open.text, "Opened {name}");
        assert_eq!(open.name.as_deref(), Some("example.com"));
        let choose = sentence(
            "act.select",
            &json!({ "target": { "ref": 3 }, "label": "Large" }),
            Some(&Aim::default()),
            None,
            State::Done,
        );
        assert_eq!(choose.text, "Chose Large in an element");
    }

    #[test]
    fn a_step_wears_the_sign_of_its_element() {
        let of = |method, role: Option<&str>| {
            let aim = role.map(|role| Aim {
                role: role.into(),
                ..Aim::default()
            });
            let aim = aim.as_ref();
            (sign(method, &json!({}), aim), kind(method, aim))
        };
        assert_eq!(of("act.click", Some("link")), ("link", Kind::Link));
        assert_eq!(of("act.type", Some("searchbox")), ("field", Kind::Field));
        assert_eq!(of("act.fill", Some("combobox")), ("menu", Kind::Field));
        // Where the role doesn't say it, what was done to it does.
        assert_eq!(of("act.fill", Some("")), ("field", Kind::Field));
        assert_eq!(of("act.type", Some("generic")), ("field", Kind::Field));
        assert_eq!(of("act.select", Some("listbox")), ("menu", Kind::Field));
        assert_eq!(of("act.check", Some("")), ("choice", Kind::Choice));
        assert_eq!(of("act.fill_credential", Some("")), ("field", Kind::Field));
        // A form is no box to tick, whatever its last field was.
        assert_eq!(
            of("act.fill_form", Some("checkbox")),
            ("field", Kind::Field)
        );
        assert_eq!(of("act.click", Some("generic")), ("button", Kind::Button));
        // Keys that go to whatever has the keyboard, a page that opens.
        assert_eq!(of("act.press", None), ("key", Kind::Group));
        assert_eq!(of("page.open", None), ("frame", Kind::Group));
    }

    #[test]
    fn what_lay_over_an_element_is_called_by_its_name() {
        let over = |what| called(what);
        assert_eq!(over("“We count visits”"), Some("We count visits"));
        assert_eq!(
            over("button “Accept all” in dialog “Cookies”"),
            Some("Accept all")
        );
        assert_eq!(over("button in dialog “Cookies”"), Some("Cookies"));
        assert_eq!(over("link “Read “Tea” again”"), Some("Read “Tea” again"));
        // Cut in the middle of a name in it.
        assert_eq!(over("“Read “Tea”"), Some("Read “Tea"));
        assert_eq!(over("something else"), None);
        assert_eq!(over("button “ ”"), None);
    }

    #[test]
    fn a_step_is_told_in_one_line() {
        let said = |state| line(&click("Add to Cart", state), Some("claude"));
        assert_eq!(said(State::Done), "claude clicked “Add to Cart”");
        assert_eq!(said(State::Failed), "claude couldn’t click “Add to Cart”");
        assert_eq!(said(State::Waits), "claude wants to click “Add to Cart”");
        // Under way, and the user's own: nobody's name before it.
        assert_eq!(said(State::Going), "Now: click “Add to Cart”");
        let took = sentence("tab.takeover", &Value::Null, None, None, State::Done);
        assert_eq!(line(&took, Some("claude")), "You took the tab over");
        let url = Some("https://www.example.com/a?b");
        let open = sentence("page.navigate", &Value::Null, None, url, State::Done);
        assert_eq!(line(&open, Some("claude")), "claude opened example.com");
        // A name is told as it is, and a long one in part.
        let odd = line(&click("{name} of {n}", State::Done), Some("claude"));
        assert_eq!(odd, "claude clicked “{name} of {n}”");
        let long = line(&click(&"x".repeat(400), State::Done), Some("claude"));
        assert!(long.ends_with("x…”") && long.chars().count() < 70, "{long}");
        // One that says more than the element shows: what it shows. It is never a line's when the name fits.
        let shows = |name: &str| {
            let mut said = click(name, State::Done);
            said.shown = Some("Release history".into());
            (line(&said, None), whole(&said, Some("claude")))
        };
        let name = "Release history. Focus will be moved to the history panel.";
        assert_eq!(
            shows(name),
            (
                "Clicked “Release history”".into(),
                format!("claude clicked “{name}”")
            )
        );
        let name = "Focus will be moved to the panel with the Release history";
        assert_eq!(shows(name).0, "Clicked “…Release history”");
        let name = "Release history, all of it";
        assert_eq!(shows(name).0, format!("Clicked “{name}”"));
    }

    #[test]
    fn a_call_is_told_in_short() {
        let typed = json!({ "page": "p1.2", "text": "[redacted 10 chars]", "clear": false, "target": { "ref": 69 },
            "request_id": "x", "expect_state": null });
        assert_eq!(
            call("act.type", &typed),
            "type {\"ref\": 69, \"text\": [10 characters]}"
        );
        assert_eq!(call("tree.read", &json!({ "page": "p1.2" })), "read {}");
        assert_eq!(
            call("act.dblclick", &json!({ "target": { "selector": "#a" } })),
            "click {\"selector\": \"#a\", \"double\": true}"
        );
        let form = json!({ "fields": [{ "target": { "ref": 4 }, "text": "[redacted 3 chars]", "label": null }] });
        assert_eq!(
            call("act.fill_form", &form),
            "fill_form {\"fields\": [{\"target\": {\"ref\": 4}, \"text\": [3 characters]}]}"
        );
        assert!(call("tree.view", &json!({ "find": "x".repeat(2000) })).len() < 500);
    }

    #[test]
    fn what_was_in_the_way_is_said() {
        let covered = why(
            "act.click",
            "not_actionable",
            Some("covered"),
            Some("dialog “Cookies”"),
        );
        assert_eq!(covered.sign, "covered");
        assert_eq!(
            covered.text,
            "Something lay over it: “Cookies”. The press never reached the page."
        );
        let cut = why("act.click", "not_actionable", Some("cut_off"), None);
        assert_eq!(cut.text, "It didn’t show on the page.");
        let came = came_of(&json!({
            "said": ["status “Cart”: 1 item in your cart"], "pages": ["p1.2", "p1.3"], "downloads": ["a.pdf"]
        }));
        let text: Vec<&str> = came.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(
            text,
            [
                "It opened 2 new tabs",
                "Saved a.pdf",
                "New words on the page: “1 item in your cart”"
            ]
        );
    }
}
