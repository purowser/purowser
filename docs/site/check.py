"""Checks the documentation, after build.py: `cargo xtask docs`.

The words against the code (menus, keys, settings, commands, options, methods, errors), so that a page can't go on
describing what has changed; the built pages (links, leftovers of the Markdown); and that the texts stay readable:
no long paragraphs, and nothing that only means something inside the project.
"""
import json
import os
import re
import sys
from html.parser import HTMLParser

from build import ADDRESS, GENERATED, HERE, ROOT, SITE, SRC, flat, pages_in_order, parts

WORDS = 60  # in a paragraph, a list entry or a table's cell
wrong = []


def say(where, what):
    wrong.append(f"{where}: {what}")


def code(path):
    return (ROOT / path).read_text()


pages = {p: parts((HERE / "pages" / p).read_text())[3] for p in pages_in_order() if p not in GENERATED}
every = "\n".join(pages.values())
prose = {p: re.sub(r"^( *)```.*?^\1```", "", t, flags=re.M | re.S) for p, t in pages.items()}
labels = dict(re.findall(r"^([\w.]+) = (.*)$", code("locales/en.lang"), re.M))
schema = json.loads(code("schema/protocol.json"))
tools = [t["name"] for g in json.loads(code("schema/mcp-tools.json"))["groups"] for t in g["tools"]]

# ---- What the code has, a page has ----

for name in sorted(set(re.findall(r'^        "([a-z-]+)"(?: if o\.speculative)? => (?:call|\{)', code("crates/pw-cli/src/main.rs"), re.M))):
    if name != "events" and not re.search(rf"\bpw (?:--[\w-]+ )?{name}\b|`{name}`", pages["sdks/cli.md"] + pages["agents/background-runs.md"]):
        say("sdks/cli.md", f"no word of `pw {name}`")
for name in re.findall(r'Approval::\w+ => "([a-z-]+)"', code("crates/pw-core/src/approvals.rs")):
    if not re.search(rf"^\| `{name}` \| [^|]+ \| (?:ask|allow|refuse) \|$", pages["agents/approvals.md"], re.M):
        say("agents/approvals.md", f"no row for {name}")
for kind, number in re.findall(r"^\| `(\w+)` \| (-\d+) \|$", code("docs/reference/protocol.md"), re.M):
    if f"| `{kind}` | {number} |" not in pages["reference/errors.md"]:
        say("reference/errors.md", f"no row for {kind} {number}")
for program, source, home in (
    ("pw", "crates/pw-cli/src/main.rs", "sdks/cli.md"),
    ("purowser-mcp", "crates/pw-mcp/src/main.rs", "agents/connect.md"),
    ("purowserd", "crates/pw-daemon/src/main.rs", "agents/sessions.md"),
    ("purowser", "crates/pw-macos/src/app.rs", "reference/options.md"),
):
    text = code(source)
    text = text[: text.find("#[cfg(test)]")] if "#[cfg(test)]" in text else text
    for option in sorted(set(re.findall(r'^\s*\(?"(--[a-z-]+)"(?:, Some\(v\)\))? =>', text, re.M))):
        if not re.search(rf"{option}(?![\w-])", pages[home]) and option not in ("--help", "--remove-data"):
            say(home, f"no word of `{program} {option}`")
for name in re.findall(r'^        name: "(\w+)"', code("crates/pw-macos/src/internal_pages.rs"), re.M):
    if f"`purowser://{name}`" not in pages["browser/address.md"]:
        say("browser/address.md", f"no word of the browser's own page {name}")
for name in set(re.findall(r'"(PUROWSER_(?:CONTROL|PACE|JOURNAL_SYNC|SESSIONS|APP|UI_LANG))"', "".join(p.read_text() for p in ROOT.glob("crates/*/src/*.rs")))):
    if name not in pages["reference/options.md"]:
        say("reference/options.md", f"no word of {name}")

# ---- What a page names, the code has ----

GLYPH = {"[": "[", "\\u{8}": "⌫", "\\t": "⇥", "{": "[", "}": "]"}
menu = code("crates/pw-macos/src/menu.rs")
constant = {k.upper().replace(".", "_"): v for k, v in labels.items()}
keys = pages["browser/shortcuts.md"]
for const, key, mods in re.findall(r'l::(\w+)\(\),\s*sel!\([\w:]+\),\s*"([^"]+)",\s*([\w| :]+?)\)\)', menu):
    shift = "Shift" in mods or (key.isalpha() and key.isupper()) or key in "{}"
    held = ("⌃ " if "ctrl" in mods else "") + ("⌥ " if "opt" in mods else "") + ("⇧ " if shift else "") + ("⌘ " if mods != "ctrl" else "")
    want = held + GLYPH.get(key, key.upper())
    if const in ("MENU_APP_HIDE", "MENU_APP_HIDE_OTHERS", "MENU_APP_QUIT"):
        continue
    row = [r for r in keys.split("\n") if f"<kbd>{want}</kbd>" in r]
    if not any(constant[const].strip("…") in r for r in row):
        say("browser/shortcuts.md", f"{constant[const]} is {want} in the menu")

# Methods, and the events the code names.
said = set(schema["methods"]) | {n for f in ROOT.glob("crates/*/src/**/*.rs") for n in re.findall(r'"([a-z]+\.[a-z_]+)"', f.read_text())}
areas = {m.split(".")[0] for m in schema["methods"]}
# With the names macOS gives the places a page sends the reader to.
known = {v.strip("…. ") for v in labels.values()} | {"System Settings", "Privacy & Security", "Full Disk Access"}
for page, text in prose.items():
    for path in re.findall(r"\*\*([^*\n]*→[^*\n]*)\*\*", text):
        for step in path.split("→"):
            if step.strip(" ….") not in known and step.strip() not in known:
                say(page, f"no such label: {step.strip()!r} in {path!r}")
    for name in set(re.findall(r"`([a-z]+\.[a-z_]+)`", text)):
        # A script's `page` has methods of its own.
        if name.split(".")[0] in areas and name not in said and page != "agents/scripts.md":
            say(page, f"no such method or event: {name}")
    for name in set(re.findall(r"MCP `(\w+)`", text)):
        if name not in tools:
            say(page, f"no such MCP tool: {name}")

for key, value in labels.items():
    if re.fullmatch(r"settings\.(accent|tint|translucent|appearance|tabs|tabs\.\w+|language|typing|passwords)", key) and value not in pages["browser/settings.md"]:
        say("browser/settings.md", f"no word of {value!r} ({key})")

# ---- The texts themselves ----

# Every step of a workflow, with every field it takes.
steps = pages["agents/workflow-steps.md"]
for step in json.loads(code("schema/protocol.json"))["$defs"]["Step"]["oneOf"]:
    kind = step["properties"]["kind"]["const"]
    told = re.search(rf"^(?:### )?`{kind}`\n(.*?)(?=^(?:#+ |`\w+`\n))", steps, re.M | re.S)
    if not told:
        say("agents/workflow-steps.md", f"no word of the step `{kind}`")
        continue
    for field in set(step["properties"]) - {"kind"}:
        if not re.search(rf"`{field}\b", told[1]):
            say("agents/workflow-steps.md", f"`{kind}` without its field `{field}`")

INSIDE = re.compile(
    r"\b(?:D-\d+|IT-\d+|S\d-\d+|ST-\d+)\b|/Users/(?!you\b)\w+|(?<![&\w])#\d{2,}\b"
    # Folders of this repository a page may name, and the only repository: any other is not for readers.
    r"|(?<![\w/])docs/(?!decisions\b|site\b)[a-z]+|\bpurowser/purowser-\w+|github\.com/purowser/(?!purowser(?![\w-]))"
    r"|(?<![\w-])purowser-(?!mcp\b|work\b)[a-z]+"
)
for page, text in pages.items():
    for n, line in enumerate(text.split("\n"), 1):
        if INSIDE.search(line):
            say(page, f"an inside name: {INSIDE.search(line)[0]} ({line.strip()[:60]})")
    for pad, block in re.findall(r"^( *)```\w+[^\n]*\n(.*?)^ *```", text, re.M | re.S):
        out = [line for line in block.split("\n") if line.strip() and not line.startswith(pad)]
        if out:
            say(page, f"a line of code that falls out of its place: {out[0].strip()[:50]}")
    for lang, block in re.findall(r"^ *```(\w+)[^\n]*\n(.*?)^ *```", text, re.M | re.S):
        deep = min((len(l) - len(l.lstrip()) for l in block.split("\n") if l.strip()), default=0)
        block = "\n".join(l[deep:] for l in block.split("\n"))
        try:
            if lang == "json":
                json.loads(block)
            if lang in ("python", "py"):
                compile(block, page, "exec", flags=0x2000)  # `await` at the top is fine in a sample
        except (ValueError, SyntaxError) as e:
            say(page, f"a sample that isn't {lang}: {e}")
        for line in block.split("\n"):
            if len(line) > 80:
                say(page, f"a line of code that needs a sideways scroll ({len(line)}): {line.strip()[:50]}")
    piece = re.sub(r"^( *)```.*?^\1```", "\n", text, flags=re.M | re.S)
    for block in re.split(r"\n\s*\n|\n(?=\s*(?:[-*]|\d+\.) )|\n(?=\|)|\|", piece):
        block = re.sub(r"\]\([^)]*\)|\{[^}]*\}|<[^>]+>|^!?\[", " ", flat(block))
        n = len(re.findall(r"\w[\w'’.-]*", block))
        if n > WORDS:
            say(page, f"{n} words in one go: {block[:70]}…")

# ---- The built pages ----


class Reader(HTMLParser):
    VOID = {"img", "br", "hr", "input", "wbr", "meta", "link"}

    def __init__(self):
        super().__init__()
        self.ids, self.links, self.stray, self.stack = set(), [], [], []

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if a.get("id"):
            self.ids.add(a["id"])
        for k in ("href", "src"):
            if a.get(k):
                self.links.append(a[k])
        if tag not in self.VOID:
            self.stack.append(tag)

    def handle_endtag(self, tag):
        if tag in self.stack:
            while self.stack.pop() != tag:
                pass

    def handle_data(self, data):
        if data.strip() and self.stack[-1:] == ["article"]:
            self.stray.append(flat(data)[:60])


built = {}
for f in SITE.rglob("*.html"):
    built[f] = Reader()
    built[f].feed(f.read_text())
site = re.sub(r"^https?://[^/]+", "", ADDRESS)
for f, page in built.items():
    where = f.relative_to(SITE).as_posix()
    for s in page.stray:
        say(where, f"words outside a paragraph: {s}")
    text = f.read_text()
    for left in re.findall(r"data-i=|data-chart=|\{:? ?[.#:][\w-]+|\{ ?data-|!!! |=== \"|\]\([^)]{1,80}\)", re.sub(r"<pre.*?</pre>|<code.*?</code>", "", text, flags=re.S)):
        say(where, f"left over from the Markdown: {left}")
    for link in page.links:
        if re.match(r"https?:|mailto:", link):
            if not link.startswith(ADDRESS):
                continue
            link = link.replace(ADDRESS, site, 1)
        to, _, part = link.partition("#")
        to = to.partition("?")[0]
        target = f if not to else (SITE / to.removeprefix(site) if to.startswith(site) else f.parent / to)
        target = target.resolve()
        if target.is_dir():
            target /= "index.html"
        if not target.exists():
            say(where, f"a link to nothing: {link}")
        elif part and target in built and part not in built[target].ids:
            say(where, f"a link to a part that isn't there: {link}")
for f in [*SITE.rglob("index.md"), SITE / "llms.txt", SITE / "llms-full.txt"]:
    for link in re.findall(rf"\]\({re.escape(ADDRESS)}([^)#]*)", f.read_text()):
        if not (SITE / link).exists():
            say(f.relative_to(SITE).as_posix(), f"a link to nothing: {link}")

# What the rest of the repository says about this site.
for f in [ROOT / "README.md", *ROOT.glob("sdk/*/README.md"), *ROOT.glob("docs/*/*.md"), ROOT / "docs/design.md"]:
    for link, part in re.findall(rf"{re.escape(ADDRESS)}([^)#>\s]*)(?:#([\w-]+))?", f.read_text()):
        target = SITE / link / "index.html" if not link or link.endswith("/") else SITE / link
        if not target.exists() or (part and part not in built[target].ids):
            say(f.relative_to(ROOT).as_posix(), f"a link to nothing in the documentation: {link}#{part}")

for line in wrong:
    print("docs:", line, file=sys.stderr)
print(f"{len(built)} pages checked, {len(wrong)} things wrong")
sys.exit(1 if wrong else 0)
