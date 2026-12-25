//! What was done on a page (`crate::control::draft`), as code that does it again: a pytest test or a program with the
//! Python SDK, a program with the TypeScript SDK, or a script for `script.run`.
//!
//! The code looks for each element anew, by its role and name, as `find` in workflow_runner.js does, and waits for it.
//! Names, addresses and headings are the page's words: they go into it as literals (`lit`) or as one line of a comment
//! (`comment`), so that no page can write a line of it.

use std::collections::{BTreeMap, HashMap};

use pw_protocol::methods::ExportFormat;
use pw_protocol::workflow::{ActKind, Step};

/// One line of what was done.
pub enum Line {
    Step(Step),
    /// A secret goes into the element `target` (a variable of a `find`), called `into` on the page.
    Secret {
        target: String,
        into: String,
        /// The parameter for it where nobody is there to fill it in.
        param: String,
        /// One of the sign-ins the browser keeps (none: the user typed it).
        saved: Option<Saved>,
    },
    /// Something no step does, in words.
    Left(String),
}

pub struct Saved {
    pub field: String,
    pub site: Option<String>,
    pub username: Option<String>,
}

pub struct Program<'a> {
    pub name: &'a str,
    /// Who did what where, for the first line.
    pub source: &'a str,
    pub lines: &'a [Line],
    /// Parameter → its value (none: not kept, whoever runs it gives it).
    pub params: &'a BTreeMap<String, Option<String>>,
    /// Words the page showed at the end.
    pub expect: Option<&'a str>,
}

/// The parameters a secret comes as in `format`: the others leave it to the browser.
pub fn secret_params(lines: &[Line], format: ExportFormat) -> Vec<String> {
    let given = matches!(format, ExportFormat::Js | ExportFormat::Pytest);
    lines
        .iter()
        .filter_map(|l| match l {
            Line::Secret { param, .. } if given => Some(param.clone()),
            _ => None,
        })
        .collect()
}

/// `s` as a string literal, in JavaScript as in Python (JSON's escapes are both's). What isn't seen or turns the
/// direction of writing around is escaped: it reads as what it is.
fn lit(s: &str) -> String {
    let mut out = String::new();
    for c in serde_json::to_string(s).unwrap_or_default().chars() {
        match c {
            '\u{7f}'..='\u{9f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

/// `s` as a part of one comment line.
fn comment(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

/// An identifier made of `s`.
fn ident(s: &str) -> String {
    let id: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if id.is_empty() || id.starts_with(|c: char| c.is_ascii_digit()) {
        format!("v_{id}")
    } else {
        id
    }
}

/// What an element is called in the code: a name none of the code's own words has (they are all one word).
fn variable(into: &str) -> String {
    let id = ident(into);
    if id.contains('_') { id } else { id + "_1" }
}

/// Lines that start with `<option>|` are there only when a `find` has that option, those with `!<option>|` only when
/// none has. What stands between `‹` and `›` is TypeScript's.
const FIND_JS: &str = r#"// An element by its role and its name, or a part of it. Waits up to 10 seconds for it.
async function find(page‹: Page›, role‹: string›, name = ""OPTIONS) {
  for (const until = Date.now() + 10000; ; await sleep(250)) {
    const { nodesHEADINGS } = await LOOK;
    let found = nodes.filter((node) => node.role === role);
within|    if (within) found = found.filter((node) => node.within === within);
url|    if (url) found = found.filter((node) => (node.url ?? "").includes(url));
    found = having(name, found, (node) => node.name);
under|    found = having(under, found, (node) => headings[node.heading ?? -1]);
nth|    const node = found[nth - 1];
!nth|    const node = found[0];
    if (node) return node.ref;
    if (Date.now() > until) throw new Error(`no ${role} "${name}" on the page`);
scroll|    if (scroll-- > 0) await SCROLL;
  }
}

// The nodes whose text is these words, else those that have them in it.
function having‹<T>›(words‹: string›, nodes‹: T[]›, text‹: (node: T) => string | null | undefined›) {
  const low = (node‹: T›) => (text(node) ?? "").toLowerCase();
  const same = nodes.filter((node) => !words || low(node) === words.toLowerCase());
  return same.length ? same : nodes.filter((node) => low(node).includes(words.toLowerCase()));
}
"#;

const FIND_PY: &str = r#"def find(page, role, name=""OPTIONS):
    """An element by its role and its name, or a part of it. Waits up to 10 seconds for it."""
    until = time.monotonic() + 10
    while True:
        seen = page.view(budget_bytes=0LOOK)
        found = [node for node in seen if node.role == role]
within|        if within:
within|            found = [node for node in found if node.within == within.ref]
url|        if url:
url|            found = [node for node in found if url in (node.url or "")]
        found = having(name, found, lambda node: node.name)
under|        over = {n["ref"]: seen.answer["headings"][n["heading"]] for n in seen.answer["nodes"] if "heading" in n}
under|        found = having(under, found, lambda node: over.get(node.ref, ""))
nth|        if len(found) >= nth:
nth|            return found[nth - 1]
!nth|        if found:
!nth|            return found[0]
        if time.monotonic() > until:
            raise LookupError(f'no {role} "{name}" on the page')
scroll|        if scroll > 0:
scroll|            page.scroll(dy=600)
scroll|            scroll -= 1
        time.sleep(0.25)


def having(words, nodes, text):
    """The nodes whose text is these words, else those that have them in it."""
    same = [node for node in nodes if not words or text(node).lower() == words.lower()]
    return same or [node for node in nodes if words.lower() in text(node).lower()]
"#;

/// Does what the browser holds as sending something.
const SEND_JS: &str = r#"
// Does what sends, buys or deletes something. The browser holds it first and says what would go out.
async function send(act) {
  try {
    await act();
  } catch (error) {
    if (error.kind !== "needs_confirmation") throw error;
    if (!args || !args.confirm_sends) throw new Error(`run it with "confirm_sends": true in args to do this: ${error.data.preview}`);
    await act(error.data.confirm);
  }
}
"#;

const SEND_TS: &str = r#"
// Does what sends, buys or deletes something. The browser holds it first and says what would go out.
async function send(act: (confirm?: string) => Promise<unknown>) {
  try {
    await act();
  } catch (error) {
    if (!(error instanceof PurowserError) || error.kind !== "needs_confirmation") throw error;
    console.log(error.data.preview);
    const terminal = createInterface({ input: process.stdin, output: process.stdout });
    const answer = await terminal.question("Go on? [y/N] ");
    terminal.close();
    if (answer.trim().toLowerCase() !== "y") throw new Error("not done");
    await act(String(error.data.confirm));
  }
}
"#;

const SEND_PY: &str = r#"

def send(act, target):
    """Does what sends, buys or deletes something. The browser holds it first and says what would go out."""
    try:
        act(target)
    except PurowserError as held:
        if held.kind != "needs_confirmation":
            raise
ASK        act(target, confirm=held.data["confirm"])
"#;

const ASK_PY: &str = r#"        print(held.data["preview"])
        if input("Go on? [y/N] ").strip().lower() != "y":
            raise SystemExit("not done") from None
"#;

/// The options of a `find`, in the order the code has them.
const OPTIONS: [&str; 5] = ["within", "under", "nth", "url", "scroll"];

/// The code being written.
struct Code<'a> {
    format: ExportFormat,
    /// Parameter → what it is called in the code.
    params: BTreeMap<&'a str, String>,
    /// A `find`'s variable → what stands for it.
    found: HashMap<&'a str, String>,
    /// Options some `find` has; `text`: one looks for text that is no control.
    options: Vec<&'static str>,
    /// What the browser held as sending something.
    sends: Vec<String>,
    body: Vec<String>,
}

impl<'a> Code<'a> {
    fn python(&self) -> bool {
        matches!(self.format, ExportFormat::Python | ExportFormat::Pytest)
    }

    fn uses(&mut self, option: &'static str) {
        if !self.options.contains(&option) {
            self.options.push(option);
        }
    }

    /// A step's text, `{name}` in it a parameter, as an expression.
    fn text(&self, s: &str) -> String {
        // The literal parts (without their quotes), and the parameters between them.
        let mut parts: Vec<(String, Option<&str>)> = vec![];
        let mut plain = String::new();
        let mut rest = s;
        while let Some(open) = rest.find('{') {
            let name = rest[open + 1..].split_once('}').map(|(name, _)| name);
            let Some(param) = name.and_then(|n| self.params.get(n)) else {
                plain.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
                continue;
            };
            plain.push_str(&rest[..open]);
            parts.push((std::mem::take(&mut plain), Some(param)));
            rest = &rest[open + 2 + name.unwrap_or_default().len()..];
        }
        plain.push_str(rest);
        match parts.as_slice() {
            [] => return lit(&plain),
            [(before, Some(param))] if before.is_empty() && plain.is_empty() => {
                return param.to_string();
            }
            _ => parts.push((plain, None)),
        }
        let python = self.python();
        let mut out = String::new();
        for (plain, param) in parts {
            let quoted = lit(&plain);
            let inner = &quoted[1..quoted.len() - 1];
            if python {
                out.push_str(&inner.replace('{', "{{").replace('}', "}}"));
                out.extend(param.map(|p| format!("{{{p}}}")));
            } else {
                out.push_str(&inner.replace('`', "\\`").replace("${", "\\${"));
                out.extend(param.map(|p| format!("${{{p}}}")));
            }
        }
        if python {
            format!("f\"{out}\"")
        } else {
            format!("`{out}`")
        }
    }

    /// `find(…)` as an expression.
    fn find(&mut self, step: &'a Step) -> String {
        let Step::Find {
            role,
            name,
            url_contains,
            within,
            under,
            nth,
            scroll,
            ..
        } = step
        else {
            return String::new();
        };
        let mut options: Vec<(&'static str, String)> = vec![];
        if let Some(w) = within {
            let item = self.found.get(w.as_str()).cloned();
            let item = item.unwrap_or(variable(w));
            options.push(("within", item));
        }
        if let Some(u) = under {
            options.push(("under", self.text(u)));
        }
        if let Some(n) = nth {
            options.push(("nth", n.to_string()));
        }
        if let Some(u) = url_contains {
            options.push(("url", self.text(u)));
        }
        if *scroll > 0 {
            options.push(("scroll", scroll.to_string()));
        }
        if role == "text" {
            self.uses("text");
        }
        for (option, _) in &options {
            self.uses(option);
        }
        let mut args = vec!["page".to_string(), lit(role)];
        let name = name.as_deref().map(|n| self.text(n));
        if self.python() {
            args.extend(name);
            args.extend(options.iter().map(|(k, v)| format!("{k}={v}")));
            return format!("find({})", args.join(", "));
        }
        if name.is_some() || !options.is_empty() {
            args.push(name.unwrap_or("\"\"".into()));
        }
        if !options.is_empty() {
            let options: Vec<String> = options
                .iter()
                .map(|(k, v)| {
                    if k == v {
                        v.clone()
                    } else {
                        format!("{k}: {v}")
                    }
                })
                .collect();
            args.push(format!("{{ {} }}", options.join(", ")));
        }
        format!("await find({})", args.join(", "))
    }

    fn line(&mut self, line: String) {
        self.body.push(line);
    }

    /// `page.<method>(<args>)`.
    fn call(&mut self, method: &str, args: &[String]) {
        let args = args.join(", ");
        self.line(if self.python() {
            format!("page.{method}({args})")
        } else {
            format!("await page.{method}({args});")
        });
    }

    /// A press the browser holds until it is asked for again (`send`). `named`: what it is on the page.
    fn send(&mut self, method: &str, target: String, named: &str) {
        self.sends.push(named.to_string());
        self.line(if self.python() {
            format!("send(page.{method}, {target})")
        } else {
            format!("await send((confirm) => page.{method}({target}, {{ confirm }}));")
        });
    }

    fn steps(&mut self, lines: &'a [Line]) {
        let mut names: HashMap<&str, &str> = HashMap::new();
        for (i, line) in lines.iter().enumerate() {
            match line {
                Line::Left(what) => {
                    let mark = if self.python() { "#" } else { "//" };
                    self.line(format!("{mark} Left out: {}", comment(what)));
                }
                Line::Secret {
                    target,
                    param,
                    saved,
                    ..
                } => {
                    let el = self.found.get(target.as_str()).cloned();
                    let el = el.unwrap_or(variable(target));
                    self.secret(el, param, saved.as_ref());
                }
                Line::Step(Step::Open { url }) => {
                    let url = self.text(url);
                    self.line(match self.format {
                        ExportFormat::Python => format!("page = browser.open({url})"),
                        ExportFormat::Pytest => format!("page = purowser_session.open({url})"),
                        _ => format!("const page = await browser.open({url});"),
                    });
                }
                Line::Step(Step::Navigate { url }) => {
                    let url = self.text(url);
                    self.call("navigate", &[url]);
                }
                Line::Step(step @ Step::Find { into, name, .. }) => {
                    names.insert(into, name.as_deref().unwrap_or_default());
                    let find = self.find(step);
                    // It stands where it is used, unless that is more than one place or reads badly there.
                    let named = lines[i + 1..].iter().any(|l| match l {
                        Line::Step(Step::Find { within, .. }) => within.as_ref() == Some(into),
                        Line::Step(Step::Act {
                            action,
                            target,
                            side_effect: true,
                            ..
                        }) => target == into && *action != ActKind::Press && !self.python(),
                        _ => false,
                    });
                    if named {
                        let var = variable(into);
                        self.line(if self.python() {
                            format!("{var} = {find}")
                        } else {
                            format!("const {var} = {find};")
                        });
                        self.found.insert(into, var);
                    } else {
                        self.found.insert(into, find);
                    }
                }
                Line::Step(Step::Act {
                    action,
                    target,
                    text,
                    key,
                    clear,
                    side_effect,
                }) => {
                    let named = names.get(target.as_str()).copied().unwrap_or_default();
                    let el = self.found.get(target.as_str()).cloned();
                    let el = el.unwrap_or(variable(target));
                    let text = self.text(text.as_deref().unwrap_or_default());
                    let no = if self.python() { "False" } else { "false" };
                    let key = key.as_deref().unwrap_or_default();
                    match action {
                        ActKind::Click if *side_effect => self.send("click", el, named),
                        ActKind::Dblclick if *side_effect => self.send("dblclick", el, named),
                        ActKind::Press if *side_effect => self.send("press", lit(key), key),
                        ActKind::Click => self.call("click", &[el]),
                        ActKind::Dblclick => self.call("dblclick", &[el]),
                        ActKind::Hover => self.call("hover", &[el]),
                        ActKind::Focus => self.call("focus", &[el]),
                        ActKind::Check => self.call("check", &[el]),
                        ActKind::Uncheck => self.call("check", &[el, no.into()]),
                        ActKind::Select => self.call("select", &[el, text]),
                        ActKind::Press => self.call("press", &[lit(key)]),
                        ActKind::Type if *clear => self.replace(el, text),
                        ActKind::Type => self.call("type", &[el, text]),
                    }
                }
                // Only a workflow has the other steps.
                Line::Step(_) => {}
            }
        }
    }

    /// Types `text` in place of what the field holds.
    fn replace(&mut self, el: String, text: String) {
        let clear = if self.python() {
            "clear=True"
        } else {
            "{ clear: true }"
        };
        self.call("type", &[el, text, clear.into()]);
    }

    fn secret(&mut self, el: String, param: &str, saved: Option<&Saved>) {
        let python = self.python();
        if matches!(self.format, ExportFormat::Js | ExportFormat::Pytest) {
            let text = self.text(&format!("{{{param}}}"));
            return self.replace(el, text);
        }
        let Some(saved) = saved else {
            return self.call(if python { "fill_secret" } else { "fillSecret" }, &[el]);
        };
        let mut args = vec![el, lit(&saved.field)];
        let options: Vec<(&str, &String)> = [("site", &saved.site), ("username", &saved.username)]
            .into_iter()
            .filter_map(|(k, v)| v.as_ref().map(|v| (k, v)))
            .collect();
        if python {
            args.extend(options.iter().map(|(k, v)| format!("{k}={}", lit(v))));
            return self.call("fill_credential", &args);
        }
        if !options.is_empty() {
            let options: Vec<String> = options
                .iter()
                .map(|(k, v)| format!("{k}: {}", lit(v)))
                .collect();
            args.push(format!("{{ {} }}", options.join(", ")));
        }
        self.call("fillCredential", &args);
    }

    /// `find` and `having` with the options the steps use.
    fn finder(&self) -> String {
        let (template, typed) = match self.format {
            ExportFormat::Python | ExportFormat::Pytest => (FIND_PY, false),
            ExportFormat::Typescript => (FIND_JS, true),
            ExportFormat::Js => (FIND_JS, false),
        };
        let mut out = String::new();
        for line in template.split_inclusive('\n') {
            let tagged = line.split_once('|').and_then(|(tag, rest)| {
                let option = tag.strip_prefix('!').unwrap_or(tag);
                OPTIONS
                    .contains(&option)
                    .then(|| (self.options.contains(&option) != tag.starts_with('!'), rest))
            });
            match tagged {
                Some((true, rest)) => out.push_str(rest),
                Some((false, _)) => {}
                None => out.push_str(line),
            }
        }
        let used: Vec<&str> = OPTIONS
            .into_iter()
            .filter(|o| self.options.contains(o))
            .collect();
        let text = self.options.contains(&"text");
        let (options, look) = if self.python() {
            let of = |o: &str| match o {
                "within" => "within=None",
                "under" => "under=\"\"",
                "nth" => "nth=1",
                "url" => "url=\"\"",
                _ => "scroll=0",
            };
            let options: Vec<&str> = used.iter().map(|o| of(o)).collect();
            let look = if text {
                ", find=name if role == \"text\" else None"
            } else {
                ""
            };
            (options.join(", "), look.to_string())
        } else {
            let of = |o: &str| match o {
                "within" => "within = 0",
                "under" => "under = \"\"",
                "nth" => "nth = 1",
                "url" => "url = \"\"",
                _ => "scroll = 0",
            };
            let options: Vec<&str> = used.iter().map(|o| of(o)).collect();
            let find = if text {
                ", find: role === \"text\" ? name : undefined"
            } else {
                ""
            };
            let look = if typed {
                format!(
                    "page.browser.call(\"tree.view\", {{ page: page.id, budget_bytes: 0{find} }})"
                )
            } else {
                format!("page.view({{ budget_bytes: 0{find} }})")
            };
            (format!("{{ {} }} = {{}}", options.join(", ")), look)
        };
        let options = match used.is_empty() {
            true => String::new(),
            false if self.python() => format!(", *, {options}"),
            false => format!(", {options}"),
        };
        let headings = if used.contains(&"under") {
            ", headings = []"
        } else {
            ""
        };
        let scroll = if typed {
            "page.scroll(undefined, { dy: 600 })"
        } else {
            "page.scroll()"
        };
        let out = out
            .replacen("OPTIONS", &options, 1)
            .replacen("HEADINGS", headings, 1)
            .replacen("LOOK", &look, 1)
            .replacen("SCROLL", scroll, 1);
        if typed {
            return out.replace(['‹', '›'], "");
        }
        let mut plain = String::new();
        let mut rest = out.as_str();
        while let Some((before, after)) = rest.split_once('‹') {
            plain.push_str(before);
            rest = after.split_once('›').map_or("", |(_, r)| r);
        }
        plain + rest
    }
}

/// The code that does `p` again.
pub fn program(p: &Program, format: ExportFormat) -> String {
    let python = matches!(format, ExportFormat::Python | ExportFormat::Pytest);
    // Each parameter by a name of its own.
    let mut taken: Vec<String> = vec![];
    let secrets = secret_params(p.lines, format);
    let given: Vec<(&str, Option<&str>)> = p
        .params
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_deref()))
        .chain(secrets.iter().map(|k| (k.as_str(), None)))
        .collect();
    let names: Vec<String> = given
        .iter()
        .map(|(k, _)| {
            let base = if python {
                ident(k).to_ascii_uppercase()
            } else {
                ident(k)
            };
            let mut name = base.clone();
            let mut n = 2;
            while taken.contains(&name) {
                name = format!("{base}_{n}");
                n += 1;
            }
            taken.push(name.clone());
            name
        })
        .collect();
    let mut code = Code {
        format,
        params: given
            .iter()
            .zip(&names)
            .map(|((k, _), name)| {
                let stands = if python {
                    name.clone()
                } else {
                    format!("params.{name}")
                };
                (*k, stands)
            })
            .collect(),
        found: HashMap::new(),
        options: vec![],
        sends: vec![],
        body: vec![],
    };
    code.steps(p.lines);
    if let Some(e) = p.expect {
        let words = code.text(e);
        let wait = match format {
            ExportFormat::Typescript => "waitForText",
            ExportFormat::Js => "waitFor",
            _ => "wait_for_text",
        };
        code.call(wait, &[words]);
    }
    let blank: Vec<&String> = given
        .iter()
        .zip(&names)
        .filter(|((_, v), _)| v.is_none())
        .map(|(_, name)| name)
        .collect();
    let finds = !code.found.is_empty();
    let sends = !code.sends.is_empty();
    let first = format!("{}: {}", comment(p.name), comment(p.source));
    let mut out = String::new();
    match format {
        ExportFormat::Js => {
            out += &format!(
                "// {first}, as a script for `script.run` (`pw script`). `args` sets the parameters.\n"
            );
            let mut fields: Vec<String> = given
                .iter()
                .zip(&names)
                .map(|((_, v), name)| format!("{name}: {}", lit(v.unwrap_or_default())))
                .collect();
            fields.push("...args".into());
            if !given.is_empty() {
                out += &format!("const params = {{ {} }};\n", fields.join(", "));
            }
            if !blank.is_empty() {
                let empty: Vec<String> = blank.iter().map(|n| format!("!params.{n}")).collect();
                let all: Vec<&str> = blank.iter().map(|n| n.as_str()).collect();
                out += &format!(
                    "if ({}) throw new Error({});\n",
                    empty.join(" || "),
                    lit(&format!("give in args: {}", all.join(", ")))
                );
            }
            if finds {
                out += &format!("\n{}", code.finder());
            }
            if sends {
                out += SEND_JS;
            }
            out += &format!("\n{}\nresult(\"passed\");\n", code.body.join("\n"));
        }
        ExportFormat::Typescript => {
            out += &format!(
                "// {first}, as a program.\n// Purowser has to be open, with Purowser → Allow Agent Control on. First: npm install \
                 purowser\n// Then: node {}.mts\n",
                ident(p.name)
            );
            if sends {
                out += "import { createInterface } from \"node:readline/promises\";\n";
            }
            if finds {
                out += "import { setTimeout as sleep } from \"node:timers/promises\";\n";
            }
            let mut imports = vec!["Browser"];
            if finds {
                imports.push("type Page");
            }
            if sends {
                imports.push("PurowserError");
            }
            out += &format!("import {{ {} }} from \"purowser\";\n", imports.join(", "));
            if !given.is_empty() {
                out += "\n";
                if !blank.is_empty() {
                    out += "// Fill in what is empty: what was typed isn't kept.\n";
                }
                out += "const params = {\n";
                for ((_, v), name) in given.iter().zip(&names) {
                    out += &format!("  {name}: {},\n", lit(v.unwrap_or_default()));
                }
                out += "};\n";
                if !blank.is_empty() {
                    let empty: Vec<String> = blank.iter().map(|n| format!("!params.{n}")).collect();
                    out += &format!(
                        "if ({}) throw new Error(\"fill in what to type, at the top\");\n",
                        empty.join(" || ")
                    );
                }
            }
            if finds {
                out += &format!("\n{}", code.finder());
            }
            if sends {
                out += SEND_TS;
            }
            out += &format!(
                "\nconst browser = await Browser.connect();\n{}\nawait page.close();\nbrowser.close();\n",
                code.body.join("\n")
            );
        }
        ExportFormat::Python | ExportFormat::Pytest => {
            let test = format == ExportFormat::Pytest;
            out += &if test {
                format!(
                    "# {first}, as a test. It runs in a browser of its own, without windows.\n# First: pip install purowser \
                     pytest. Then: pytest test_{}.py\n",
                    ident(p.name)
                )
            } else {
                format!(
                    "# {first}, as a program.\n# Purowser has to be open, with Purowser → Allow Agent Control on. First: pip \
                     install purowser\n"
                )
            };
            if test && (sends || !given.is_empty()) {
                out += "import os\n";
            }
            if finds {
                out += "import time\n";
            }
            let mut imports = vec![];
            if !test {
                imports.push("Browser");
            }
            if sends {
                imports.push("PurowserError");
            }
            if !imports.is_empty() {
                out += &format!("\nfrom purowser import {}\n", imports.join(", "));
            }
            if !given.is_empty() {
                out += if test {
                    "\n# Set in the environment: what was typed isn't kept.\n"
                } else if blank.is_empty() {
                    "\n"
                } else {
                    "\n# Fill in what is empty: what was typed isn't kept.\n"
                };
                for ((_, v), name) in given.iter().zip(&names) {
                    let value = lit(v.unwrap_or_default());
                    out += &if test {
                        format!("{name} = os.environ.get(\"PW_PARAM_{name}\", {value})\n")
                    } else {
                        format!("{name} = {value}\n")
                    };
                }
                if !test && !blank.is_empty() {
                    let all: Vec<&str> = blank.iter().map(|n| n.as_str()).collect();
                    out += &format!(
                        "assert {}, \"fill in what to type, at the top\"\n",
                        all.join(" and ")
                    );
                }
            }
            if finds {
                out += &format!("\n\n{}", code.finder());
            }
            if sends {
                out += &SEND_PY.replacen("ASK", if test { "" } else { ASK_PY }, 1);
            }
            out += "\n\n";
            let mut body = vec![];
            if test {
                out += &format!("def test_{}(purowser_session):\n", ident(p.name));
                for name in &blank {
                    body.push(format!("assert {name}, \"set PW_PARAM_{name}\""));
                }
                // Without windows nobody can be asked, so the browser refuses what sends something unless told to.
                if let Some(first) = code.sends.first() {
                    let said = format!(
                        "this test presses “{first}”, which sends, buys or deletes something: run it with \
                         PUROWSER_APPROVAL=sends=allow if it may"
                    );
                    body.push(format!(
                        "assert \"sends=allow\" in os.environ.get(\"PUROWSER_APPROVAL\", \"\"), {}",
                        lit(&said)
                    ));
                }
                body.append(&mut code.body);
            } else {
                out += "with Browser() as browser:\n";
                body.append(&mut code.body);
                body.push("page.close()".into());
            }
            for line in body {
                out += &format!("    {line}\n");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A shop: a product from a list, an address, an order.
    fn order() -> Vec<Line> {
        let step = |v| Line::Step(serde_json::from_value(v).unwrap());
        vec![
            step(json!({"kind": "open", "url": "https://shop.test/search?q={what}"})),
            step(
                json!({"kind": "find", "into": "article_item", "role": "article", "name": "Blue mug", "scroll": 5}),
            ),
            step(
                json!({"kind": "find", "into": "add", "role": "button", "name": "Add to cart", "within": "article_item"}),
            ),
            step(json!({"kind": "act", "action": "click", "target": "add"})),
            step(
                json!({"kind": "find", "into": "name", "role": "textbox", "name": "Name", "under": "Shipping", "nth": 2}),
            ),
            step(
                json!({"kind": "act", "action": "type", "target": "name", "text": "{name_text}", "clear": true}),
            ),
            Line::Left("drag “Card 1”".into()),
            step(
                json!({"kind": "find", "into": "order", "role": "button", "name": "Place \"order\""}),
            ),
            step(json!({"kind": "act", "action": "click", "target": "order", "side_effect": true})),
            step(json!({"kind": "act", "action": "press", "key": "Escape"})),
        ]
    }

    fn code(lines: &[Line], params: &[(&str, Option<&str>)], format: ExportFormat) -> String {
        let params = params
            .iter()
            .map(|(k, v)| (k.to_string(), v.map(str::to_string)))
            .collect();
        program(
            &Program {
                name: "order a mug",
                source: "what claude did on shop.test",
                lines,
                params: &params,
                expect: Some("Thank you"),
            },
            format,
        )
    }

    /// The lines from the first one that has `from` on.
    fn after<'a>(code: &'a str, from: &str) -> Vec<&'a str> {
        code.lines().skip_while(|l| !l.contains(from)).collect()
    }

    #[test]
    fn each_language() {
        let lines = order();
        let params = [("what", Some("mug")), ("name_text", None)];
        let python = code(&lines, &params, ExportFormat::Python);
        assert_eq!(
            after(&python, "with Browser"),
            [
                "with Browser() as browser:",
                r#"    page = browser.open(f"https://shop.test/search?q={WHAT}")"#,
                r#"    article_item = find(page, "article", "Blue mug", scroll=5)"#,
                r#"    page.click(find(page, "button", "Add to cart", within=article_item))"#,
                r#"    page.type(find(page, "textbox", "Name", under="Shipping", nth=2), NAME_TEXT, clear=True)"#,
                "    # Left out: drag “Card 1”",
                r#"    send(page.click, find(page, "button", "Place \"order\""))"#,
                r#"    page.press("Escape")"#,
                r#"    page.wait_for_text("Thank you")"#,
                "    page.close()",
            ]
        );
        assert!(python.contains("NAME_TEXT = \"\"\nWHAT = \"mug\"\nassert NAME_TEXT, "));
        let typescript = code(&lines, &params, ExportFormat::Typescript);
        assert_eq!(
            after(&typescript, "const browser"),
            [
                "const browser = await Browser.connect();",
                "const page = await browser.open(`https://shop.test/search?q=${params.what}`);",
                r#"const article_item = await find(page, "article", "Blue mug", { scroll: 5 });"#,
                r#"await page.click(await find(page, "button", "Add to cart", { within: article_item }));"#,
                r#"await page.type(await find(page, "textbox", "Name", { under: "Shipping", nth: 2 }), params.name_text, { clear: true });"#,
                "// Left out: drag “Card 1”",
                r#"const order_1 = await find(page, "button", "Place \"order\"");"#,
                "await send((confirm) => page.click(order_1, { confirm }));",
                r#"await page.press("Escape");"#,
                r#"await page.waitForText("Thank you");"#,
                "await page.close();",
                "browser.close();",
            ]
        );
        let script = code(&lines, &params, ExportFormat::Js);
        let steps = after(&script, "const page");
        assert_eq!(steps[..8], after(&typescript, "const page")[..8]);
        assert_eq!(
            steps[8..],
            [
                r#"await page.waitFor("Thank you");"#,
                r#"result("passed");"#
            ]
        );
        assert!(script.contains("const params = { name_text: \"\", what: \"mug\", ...args };"));
        let test = code(&lines, &params, ExportFormat::Pytest);
        let steps = after(&test, "def test_order_a_mug(purowser_session):");
        assert_eq!(
            steps[1],
            r#"    assert NAME_TEXT, "set PW_PARAM_NAME_TEXT""#
        );
        // Without windows nobody is asked: the test says what it needs before it does anything.
        assert!(
            steps[2].contains("PUROWSER_APPROVAL") && steps[2].contains("Place"),
            "{}",
            steps[2]
        );
        assert_eq!(steps[4..], after(&python, "article_item = find(page")[..7]);
        assert!(!test.contains("input("), "a test asks nobody");
        assert!(python.contains("if input(\"Go on? [y/N] \")"), "{python}");
        assert!(
            typescript.contains("terminal.question(\"Go on? [y/N] \")"),
            "{typescript}"
        );
    }

    #[test]
    fn only_what_is_used() {
        let step = |v| Line::Step(serde_json::from_value(v).unwrap());
        let lines = [
            step(json!({"kind": "open", "url": "https://shop.test/"})),
            step(json!({"kind": "find", "into": "link", "role": "link", "name": "Mugs"})),
            step(json!({"kind": "act", "action": "click", "target": "link"})),
        ];
        for format in [
            ExportFormat::Python,
            ExportFormat::Typescript,
            ExportFormat::Js,
            ExportFormat::Pytest,
        ] {
            let code = code(&lines, &[], format);
            for unused in [
                "nth",
                "within",
                "under",
                "scroll",
                "url",
                "PurowserError",
                "params",
                "import os",
                "tree.view\", { find",
                "|",
                "‹",
            ] {
                // `||` and `string | null` are the code's.
                let code = code
                    .replace("||", "")
                    .replace("string | null | undefined", "");
                assert!(!code.contains(unused), "{format:?} has {unused}:\n{code}");
            }
        }
        // A secret's field alone is looked for too.
        let secret = Line::Secret {
            target: "code".into(),
            into: "Code".into(),
            param: "code_secret".into(),
            saved: None,
        };
        let find = json!({"kind": "find", "into": "code", "role": "textbox", "name": "Code"});
        let signs_in = code(&[step(find), secret], &[], ExportFormat::Python);
        assert!(signs_in.contains("def find("), "{signs_in}");
        // Nothing to find: no helper either.
        let code = code(&lines[..1], &[], ExportFormat::Python);
        assert!(
            !code.contains("def ") && !code.contains("import time"),
            "{code}"
        );
    }

    #[test]
    fn each_parameter_has_its_own_name() {
        let step = |v| Line::Step(serde_json::from_value(v).unwrap());
        let typed = |text: &str| {
            step(json!({"kind": "act", "action": "type", "target": "box", "text": text}))
        };
        let find = json!({"kind": "find", "into": "box", "role": "textbox", "name": "City"});
        let lines = [step(find), typed("{city name}"), typed("{city-name}")];
        let params = [("city name", Some("Oslo")), ("city-name", Some("Rome"))];
        let python = code(&lines, &params, ExportFormat::Python);
        for line in [
            "CITY_NAME = \"Oslo\"",
            "CITY_NAME_2 = \"Rome\"",
            "CITY_NAME)",
            "CITY_NAME_2)",
        ] {
            assert!(python.contains(line), "{line}\n{python}");
        }
        let script = code(&lines, &params, ExportFormat::Js);
        assert!(
            script.contains("{ city_name: \"Oslo\", city_name_2: \"Rome\", ...args }"),
            "{script}"
        );
    }

    #[test]
    fn a_pages_words_stay_words() {
        let name = "Pay\"); evil(`${x}`) {y} \\\u{2028}\u{202e}\n end";
        let step = |v| Line::Step(serde_json::from_value(v).unwrap());
        let lines = [
            step(json!({"kind": "open", "url": "https://shop.test/{what}"})),
            step(
                json!({"kind": "find", "into": "pay", "role": "button", "name": format!("{name}{{what}}")}),
            ),
            step(json!({"kind": "act", "action": "click", "target": "pay"})),
            Line::Left(format!("drag “{name}”")),
        ];
        let params = [("what", Some("a\"b"))];
        let python = code(&lines, &params, ExportFormat::Python);
        let literal = r#"Pay\"); evil(`${{x}}`) {{y}} \\\u2028\u202e\n end"#;
        assert!(
            python.contains(&format!(r#""button", f"{literal}{{WHAT}}""#)),
            "{python}"
        );
        assert!(python.contains(r#"WHAT = "a\"b""#), "{python}");
        let script = code(&lines, &params, ExportFormat::Js);
        let literal = r#"Pay\"); evil(\`\${x}\`) {y} \\\u2028\u202e\n end"#;
        assert!(
            script.contains(&format!(r#""button", `{literal}${{params.what}}`"#)),
            "{script}"
        );
        for (code, mark) in [(&python, "    # "), (&script, "// ")] {
            let left: Vec<&str> = code.lines().filter(|l| l.contains("Left out")).collect();
            assert_eq!(
                left,
                [format!(
                    r#"{mark}Left out: drag “Pay"); evil(`${{x}}`) {{y}} \    end”"#
                )]
            );
        }
        // The name of the test and where it was done are words too.
        let program = program(
            &Program {
                name: "a\nimport os",
                source: "b\u{2029}evil()",
                lines: &[],
                params: &BTreeMap::new(),
                expect: None,
            },
            ExportFormat::Python,
        );
        assert!(
            program.starts_with("# a import os: b evil(), as a program.\n# "),
            "{program}"
        );
    }

    #[test]
    fn secrets_and_other_steps() {
        let step = |v| Line::Step(serde_json::from_value(v).unwrap());
        let find = |into: &str| {
            step(json!({"kind": "find", "into": into, "role": "textbox", "name": into}))
        };
        let secret = |into: &str, saved| Line::Secret {
            target: into.into(),
            into: into.into(),
            param: format!("{into}_secret"),
            saved,
        };
        let lines = [
            step(json!({"kind": "open", "url": "https://shop.test/"})),
            find("user_box"),
            secret(
                "user_box",
                Some(Saved {
                    field: "username".into(),
                    site: Some("https://shop.test".into()),
                    username: None,
                }),
            ),
            find("code_box"),
            secret("code_box", None),
            find("news_box"),
            step(json!({"kind": "act", "action": "uncheck", "target": "news_box"})),
            find("size_box"),
            step(json!({"kind": "act", "action": "select", "target": "size_box", "text": "Large"})),
            find("name_box"),
            step(json!({"kind": "act", "action": "type", "target": "name_box", "text": "on"})),
            step(
                json!({"kind": "act", "action": "press", "target": "name_box", "key": "Enter", "side_effect": true}),
            ),
            step(json!({"kind": "navigate", "url": "https://shop.test/b"})),
        ];
        let body = |format, from: &str| -> Vec<String> {
            after(&code(&lines, &[], format), from)
                .iter()
                .map(|l| l.trim().to_string())
                .collect()
        };
        assert_eq!(
            body(ExportFormat::Python, "page.fill_credential")[..7],
            [
                r#"page.fill_credential(find(page, "textbox", "user_box"), "username", site="https://shop.test")"#,
                r#"page.fill_secret(find(page, "textbox", "code_box"))"#,
                r#"page.check(find(page, "textbox", "news_box"), False)"#,
                r#"page.select(find(page, "textbox", "size_box"), "Large")"#,
                r#"page.type(find(page, "textbox", "name_box"), "on")"#,
                r#"send(page.press, "Enter")"#,
                r#"page.navigate("https://shop.test/b")"#,
            ]
        );
        assert_eq!(
            body(ExportFormat::Typescript, "page.fillCredential")[..7],
            [
                r#"await page.fillCredential(await find(page, "textbox", "user_box"), "username", { site: "https://shop.test" });"#,
                r#"await page.fillSecret(await find(page, "textbox", "code_box"));"#,
                r#"await page.check(await find(page, "textbox", "news_box"), false);"#,
                r#"await page.select(await find(page, "textbox", "size_box"), "Large");"#,
                r#"await page.type(await find(page, "textbox", "name_box"), "on");"#,
                r#"await send((confirm) => page.press("Enter", { confirm }));"#,
                r#"await page.navigate("https://shop.test/b");"#,
            ]
        );
        // Nobody is there to fill them in: they are given.
        let test = code(&lines, &[], ExportFormat::Pytest);
        assert!(
            test.contains(
                r#"page.type(find(page, "textbox", "code_box"), CODE_BOX_SECRET, clear=True)"#
            ),
            "{test}"
        );
        assert!(
            test.contains(r#"assert CODE_BOX_SECRET, "set PW_PARAM_CODE_BOX_SECRET""#),
            "{test}"
        );
        assert_eq!(
            secret_params(&lines, ExportFormat::Pytest),
            ["user_box_secret", "code_box_secret"]
        );
        assert!(secret_params(&lines, ExportFormat::Python).is_empty());
    }
}
