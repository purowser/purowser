"""Builds the documentation site: `cargo xtask docs` (which keeps the tools it needs under target/docs).

The hand-written pages are in pages/. Three more are made from what the code says of itself: the protocol, the MCP tools
and the platforms. Zensical turns the Markdown into pages with theme/main.html; the rest here is done to the finished
pages, so that they read whole without a script: parameters as lists, type names that say what they are, pictures cut
to the part the text is about, icons, the contents, the search's words, and a copy of every page as Markdown.
"""
import functools
import hashlib
import html
import json
import os
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

from bs4 import BeautifulSoup

import samples

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
WORK = ROOT / "target/docs"
SRC, SITE = WORK / "src", WORK / "public/docs"
SOURCE = "https://github.com/purowser/purowser/edit/main/docs/site/pages/"
CONFIG = tomllib.loads((HERE / "zensical.toml").read_text())
ADDRESS = CONFIG["project"]["site_url"]
ICONS = json.loads((HERE / "icons.json").read_text())
PROTOCOL = json.loads((ROOT / "schema/protocol.json").read_text())
OFTEN = ["agents/quick-start", "agents/connect", "agents/approvals", "agents/scripts", "reference/protocol", "reference/mcp-tools", "browser/shortcuts"]


def pages_in_order():
    return [p for area in CONFIG["project"]["nav"] for groups in area.values() for g in groups for ps in g.values() for p in ps]


def flat(text):
    return re.sub(r"\s+", " ", text or "").strip()


# ---- The pages made from the code ----


def front(title, description, icon, body):
    return f"---\ntitle: {title}\ndescription: {json.dumps(description, ensure_ascii=False)}\nicon: {icon}\n---\n{body.strip()}\n"


def ts(x):
    """A type of the schema, said the way TypeScript would."""
    if isinstance(x, bool) or not x:
        return "any"
    if "$ref" in x:
        return x["$ref"].split("/")[-1]
    if "const" in x:
        return json.dumps(x["const"])
    if "enum" in x:
        each = [json.dumps(e) for e in x["enum"]]
        return (" |\n" if sum(map(len, each)) > 62 else " | ").join(each)
    for k in ("oneOf", "anyOf"):
        if k in x:
            each = list(dict.fromkeys(ts(o) for o in x[k]))
            return (" |\n" if sum(map(len, each)) > 62 else " | ").join(each)
    if "allOf" in x:
        return " & ".join(ts(o) for o in x["allOf"])
    t = x.get("type")
    if isinstance(t, list):
        return " | ".join("null" if a == "null" else ts({**x, "type": a}) for a in t)
    if t == "object" or "properties" in x:
        props, must = x.get("properties", {}), x.get("required", [])
        if not props:
            more = x.get("additionalProperties")
            return "{ [name]: %s }" % ts(more) if isinstance(more, dict) else "object"
        each = [f"{k}{'' if k in must else '?'}: {ts(v)}" for k, v in sorted(props.items(), key=lambda kv: kv[0] not in must)]
        one = "{ " + ", ".join(each) + " }"
        return one if len(one) < 62 else "{\n" + ",\n".join("  " + e.replace("\n", "\n  ") for e in each) + "\n}"
    if t == "array":
        n = x.get("minItems")
        return "[" + ", ".join(["number"] * n) + "]" if n in (2, 4) else ts(x.get("items", True)) + "[]"
    return {"integer": "number", None: "any"}.get(t, t)


def named_types(text):
    """The types a text names, and the ones those are made of."""
    defs, found, todo = PROTOCOL["$defs"], [], re.findall(r"`([A-Z]\w+)`", text)
    while todo:
        n = todo.pop(0)
        if n in defs and n not in found:
            found.append(n)
            todo += re.findall(r"\b[A-Z]\w+\b", re.sub(r'"[^"]*"', "", ts(defs[n])))
    return sorted(found)


def protocol():
    text = (ROOT / "docs/reference/protocol.md").read_text()
    text = text[text.index("## Methods") :]

    def with_sample(m):
        ask, answer, bad = samples.both(m[1])
        assert not bad, (m[1], bad)
        return (
            m[0].rstrip()
            + f'\n\n```json title="Request"\n{samples.request(ask)}\n```\n\n```json title="Result"\n{samples.pretty(answer["result"], 0, 56)}\n```\n\n'
        )

    text = re.sub(r"#### `([\w.]+)`\n(?:(?!####|### |## ).*\n)+", with_sample, text)
    text = text.replace("Parameters:\n\n", "")
    text = re.sub(r"^Result: ", "Answers with ", text, flags=re.M)
    text += "\n## Types\n\nWhat the parameters and answers above are made of. A `?` marks a field that may be left out.\n"
    for n in named_types(text):
        t = PROTOCOL["$defs"][n]
        about = flat(t.get("description"))
        text += f"\n#### `{n}` {{ #type-{n} }}\n\n" + (about + "\n\n" if about else "") + f"```ts\n{ts(t)}\n```\n"
    first = (
        "JSON-RPC 2.0, one message per line. A program connects to the browser's control socket, or to a session of `purowserd`.\n\n"
        f"This page is protocol {PROTOCOL['protocol']}. You rarely need to write it by hand: the [SDKs](../sdks/python.md) and the "
        "[command line](../sdks/cli.md) wrap it, and `call` in each of them reaches any method here.\n\n"
        "A call that fails answers an error with its `kind`: [Errors](errors.md) lists them, with what to do about each.\n\n"
    )
    return front("Protocol", "Every method, with its parameters, an example and what it answers.", "lines", first + text)


def mcp_tools():
    said = json.loads((ROOT / "schema/mcp-tools.json").read_text())
    cell = lambda t: flat(t).replace("|", "\\|")

    def kind(p):
        if "enum" in p:
            return " or ".join(f"`{e}`" for e in p["enum"])
        t = p.get("type")
        t = [x for x in t if x != "null"][0] if isinstance(t, list) else t
        if t == "array":
            return "list of " + {"string": "strings", "integer": "integers", "object": "objects"}.get(p.get("items", {}).get("type"), "values")
        return t or "any"

    out = (
        "The descriptions here are the ones the model reads.\n\n"
        "The server's `--tools` option says which groups the model is given from the start: "
        "[Connect an agent](../agents/connect.md#what-the-model-starts-with). It turns the others on with `more_tools`.\n\n"
        "| Group | What it is for |\n|---|---|\n"
    )
    out += "".join(f"| [`{g['name']}`](#{g['name']}) | {cell(g['about'])} |\n" for g in said["groups"])
    for g in said["groups"]:
        out += f"\n## {g['name']} {{ #{g['name']} }}\n\n{g['about'][0].upper() + g['about'][1:]}.\n"
        for t in g["tools"]:
            props, must = t["inputSchema"].get("properties", {}), t["inputSchema"].get("required", [])
            out += f"\n#### `{t['name']}`\n\n{cell(t['description'])}\n"
            if props:
                out += "\n| Name | Type | Required | Description |\n|---|---|---|---|\n"
                out += "".join(f"| `{k}` | {kind(p)} | {'yes' if k in must else ''} | {cell(p.get('description'))} |\n" for k, p in props.items())
    return front("MCP tools", "Every tool of the MCP server, by group, with its parameters.", "grid", out)


def platforms():
    text = (ROOT / "docs/reference/capabilities.md").read_text()
    text = text[text.index("\n| |") + 1 :].replace("| macos |", "| macOS |")
    first = (
        "One client after another runs every method against the real browser, and this table is what came out.\n\n"
        "- **yes**: the platform has it.\n- **daemon**: `purowserd` answers it, not the browser itself. See [Sessions](../agents/sessions.md).\n"
        "- A method that a platform doesn't have answers `unsupported`.\n\n"
    )
    return front("Platforms", "Which methods each platform has.", "chip", first + text)


GENERATED = {"reference/protocol.md": protocol, "reference/mcp-tools.md": mcp_tools, "reference/platforms.md": platforms}


def parts(text):
    m = re.match(r"---\ntitle: (.*)\ndescription: (.*)\nicon: (.*)\n---\n", text)
    assert m, text[:200]
    return m[1], json.loads(m[2]), m[3], text[m.end() :]


def assemble():
    shutil.rmtree(SRC, ignore_errors=True)
    shutil.copytree(HERE / "pages", SRC)
    for path, make in GENERATED.items():
        (SRC / path).write_text(make())
    about = {}
    for f in sorted(SRC.rglob("*.md")):
        path = f.relative_to(SRC).as_posix()
        text = f.read_text()
        title, description, icon, body = parts(text)
        about[path] = {"title": title, "description": description, "icon": icon, "body": body}
        f.write_text(text[: len(text) - len(body)] + f"# {title}\n\n{description}\n{{ .lead }}\n\n{body}")
    return about


# ---- The finished pages ----


def icon(name, cls=""):
    if name in ICONS["shape"]:
        return re.sub(r'class="\w+"', f'class="{("b " + cls).strip()}"', ICONS["shape"][name], count=1)
    if re.match(r"[A-Z]", name):
        return f'<span class="i abbr" aria-hidden="true">{name}</span>'
    if name == "sun":
        return '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="6.5"/><path d="M10 3.500a6.500 6.500 0 0 1 0 13z" fill="currentColor" stroke="none"/></svg>'
    return f'<svg class="{("i " + cls).strip()}" viewBox="0 0 20 20" aria-hidden="true"><path d="{ICONS["line"][name]}"/></svg>'


def bits(markup):
    return list(BeautifulSoup(markup, "html.parser").contents)


# How big a window each picture shows, and the colour that marks a part of it.
SIZE = {
    "agent-watched": (900, 640), "agent-taken-over": (900, 640), "paw-chart": (900, 700), "paw-cards": (900, 790),
    "paw-diagram": (900, 700),
}
RING = {
    "agent-watched": "var(--agent)", "order-3-question": "var(--needs)", "workflows": "var(--agent)",
    "inspector-list": "var(--agent)", "inspector-rest": "var(--agent)", "inspector-text": "var(--agent)",
    "inspector-step": "var(--agent)", "journal": "var(--agent)", "journal-step": "var(--needs)",
}


def frame(size, look, room, shape, whole=False):
    """Where the picture lies in its frame, in percent of the frame, when the part `look` is what matters."""
    (w, h), W = size, room
    H = W / shape
    x, y, rw, rh = (v / 100 * (h if i % 2 else w) for i, v in enumerate(look))
    if whole:
        s = min(W / w, H / h)
        left, top = (W - w * s) / 2, (H - h * s) / 2
    else:
        pad, full = 26, max(W / w, H / h)
        s = full if W / w >= 0.5 else min(1.05, max(full, min(W / (rw + pad * 2), H / (rh + pad * 2))))
        left, top = min(0, max(W - w * s, W / 2 - (x + rw / 2) * s)), min(0, max(H - h * s, H / 2 - (y + rh / 2) * s))
    return f"{w * s / W * 100:.2f}%", f"{left / W * 100:.2f}%", f"{top / H * 100:.2f}%"


def picture(img):
    name = re.search(r"([\w-]+)-light\.webp$", img["src"])[1]
    w, h = SIZE.get(name, (1280, 790))
    look = [float(v) for v in img.get("data-look", "0 0 100 100").split()]
    style = {"own": f"{w}/{h}", "who": RING.get(name, "var(--ink)"), "lx": f"{12 / w * 100:.2f}%", "ly": f"{13 / h * 100:.2f}%", "lw": f"{52 / w * 100:.2f}%"}
    for keys, room, shape, whole in (("w x y", 720, 1.78, False), ("zw zx zy", 720, 1.78, True), ("mw mx my", 354, 1.45, False), ("nw nx ny", 354, 1.45, True)):
        style.update(zip(keys.split(), frame((w, h), look, room, shape, whole)))
    alt = html.escape(img["alt"], quote=True)
    both = "".join(f'<img class="{l}" src="{img["src"].replace("-light.", f"-{l}.")}" alt="" width="{w}" height="{h}" loading="lazy">' for l in ("light", "dark"))
    return bits(
        f'<button class="shot" type="button" aria-label="{alt} Press to see the whole window." style="{"".join(f"--{k}:{v};" for k, v in style.items())}">'
        f'<span class="in">{both}<span class="lights"><i></i><i></i><i></i></span><span class="ring"></span></span></button>'
    )


def held():
    def step(start, end, text, colour=""):
        back = " back" if end < start else ""
        return f'<p class="step{back}" style="--l:{min(start, end)}{";--c:" + colour if colour else ""}">{text}</p>'

    agent, needs = "var(--agent)", "var(--needs)"
    return (
        f'<div class="lanes"><div class="who"><span style="--line:{agent}">Agent</span><span>{icon("paw")}Purowser</span><span>You</span></div>'
        + step(0, 1, "presses <b>Place order</b>", agent)
        + step(1, 0, "held: what would go out, and a key", needs)
        + step(0, 1, "presses it again, with the key", agent)
        + step(1, 2, "the agent, the site, the form, field by field", needs)
        + step(2, 1, "<b>Send</b>")
        + step(1, 0, "done")
        + "</div><figcaption>With <b>Deny</b>, nothing is sent and the agent is told so.</figcaption>"
    )


def stack():
    box = lambda cls, title, words: f'<div{f""" class="{cls}" """.rstrip() if cls else ""}><b>{title}</b><small>{words}</small></div>'
    return (
        '<div class="stack">'
        + box("you", "You", "the window")
        + box("", "Paw", "the panel in the window")
        + box("", "Claude Code, Codex", "through the MCP server")
        + box("", "Your program", "Python, TypeScript, Rust")
        + box("", "A shell", "pw")
        + box("most gate", "Every call is checked", "whose tab it is, the site’s rule, your approvals, and whether it sends something")
        + box("", "Your tabs", "yours alone")
        + box("most theirs", "Agents’ tabs", "in the background, each agent’s its own")
        + box("all", "One web session", "a site sees the same signed-in account in an agent’s tab as in yours")
        + "</div>"
    )


DRAWN = {"hold": held, "parts": stack}


def dress(soup, art, path, about):
    """What the Markdown can't say of a page's parts."""
    new = lambda name, **attrs: soup.new_tag(name, attrs={k.rstrip("_"): v for k, v in attrs.items()})
    for a in art.select("a.headerlink"):
        a.decompose()
    for h in art.select("h2,h3,h4"):
        h["data-t"] = flat(h.get_text())
        link = new("a", class_="link", href="#" + h["id"], **{"aria-label": "Link to this part"})
        link.string = "#"
        h.append(link)
    for i in art.select("img[src$='-light.webp']"):
        out = i.parent if i.parent.name == "p" and len([c for c in i.parent.contents if str(c).strip()]) == 1 else i
        shot = picture(i)
        out.replace_with(*shot)
    for c in art.select("[data-chart]"):
        c.clear()
        c.extend(bits(DRAWN[c["data-chart"]]()))
        del c["data-chart"]
    for w in art.select("strong[data-at]"):
        w["class"] = "at-word"
    for t in art.select("table"):
        rows = t.select("tr")
        names = [flat(c.get_text()) for c in rows[0].find_all(["th", "td"])]
        cells = [r.find_all("td") for r in rows[1:]]
        if names == ["Name", "Type", "Required", "Description"]:
            # A call's parameters read as a list: the name, what it is, and under them what it does.
            dl = new("dl", class_="params")
            for name, kind, must, words in sorted(cells, key=lambda c: not c[2].get_text(strip=True)):
                dt, k, dd = new("dt"), new("span", class_="kind"), new("dd")
                k.extend(list(kind.contents))
                dt.extend([*list(name.contents), k])
                if must.get_text(strip=True):
                    must = new("span", class_="must")
                    must.string = "required"
                    dt.append(must)
                dd.extend(list(words.contents))
                dl.extend([dt, dd])
            t.replace_with(dl)
            continue
        for row in cells:
            for name, cell in zip(names, row):
                cell["data-h"] = name
        firsts = [[c for c in row[0].contents if str(c).strip()] for row in cells]
        if all(f and getattr(f[0], "name", None) == "code" for f in firsts):
            t["class"] = "keyed"
        t.wrap(new("div", class_="scroll"))
    for c in art.select("code"):
        if c.find_parent(["pre", "h2", "h3", "h4"]):
            continue
        text = c.get_text()
        if path == "reference/protocol.md" and text in PROTOCOL["$defs"] and not c.find_parent("a"):
            a = new("a", class_="type", href=f"#type-{text}")
            a.string = text
            c.replace_with(a)
            continue
        cell = c.find_parent("td")
        if cell and not cell.find_previous_sibling("td"):
            if len(text) <= 28:
                continue
            c["class"] = "long"
        # A long name breaks where a person would break it.
        if len(text) > 16 and all(isinstance(x, str) for x in c.contents):
            pieces = re.split(r"(?<=[._/,(=&])(?=[\w<&{\[])", text)
            c.clear()
            for n, piece in enumerate(pieces):
                if n:
                    c.append(new("wbr"))
                c.append(piece)
    for h in art.select(".highlight"):
        code = h.select_one("code")
        if not h.select_one(".filename") and not [s for s in code.select("span") if s.get("class") and set(s["class"]) - {"w", "p", "n", "o"}] and len(code.get_text()) > 90:
            h["class"] = [*h["class"], "plain"]
        h.extend(bits(f'<button class="copy" type="button" aria-label="Copy">{icon("copy", "ask")}{icon("tick", "done")}</button>'))
    here = os.path.dirname("/" + ("index" if path == "index.md" else path[:-3]) + "/")
    for a in art.select("a[href]"):
        to, _, _ = a["href"].partition("#")
        if not to or ":" in to:
            continue
        there = os.path.normpath(os.path.join(here if path != "index.md" else "/", to)).strip("/.")
        target = about.get((there or "index") + ".md")
        if target:
            a["data-peek"] = f"{target['title']}\n{target['description']}"


def contents(art):
    heads = art.select("h2,h3,h4")
    if not heads:
        return ""
    rows = "".join(f'<a class="l{h.name[1]}" href="#{h["id"]}">{html.escape(h["data-t"])}</a>' for h in heads)
    return f'<h2>On this page</h2><div class="list"><span class="at"></span>{rows}</div>'


def words(art, path, about):
    """What the search looks through: each part of a page, by its heading."""
    address = "" if path == "index.md" else path[:-3] + "/"
    out = [{"p": address, "h": "", "t": about[path]["title"], "x": "", "l": 1}]
    art = BeautifulSoup(str(art), "html.parser")
    for x in art.select("h1,.copy,.link,.lights"):
        x.decompose()
    # A method is found by what it does; its sample call would only repeat its name.
    if path == "reference/protocol.md":
        for x in art.select(".highlight"):
            x.decompose()
    for e in art.find("article").contents:
        name = getattr(e, "name", None)
        if name in ("h2", "h3", "h4"):
            out.append({"p": address, "h": e["id"], "t": e["data-t"], "x": "", "l": int(name[1])})
        elif name:
            # Code as it is written: its colours are spans, not words.
            for c in e.select("code,.type"):
                c.string = c.get_text()
            out[-1]["x"] = flat(out[-1]["x"] + " " + e.get_text(" "))[:1400]
    for i in out:
        i["x"] = re.sub(r"\s+([.,:;)])", r"\1", i["x"])
    return out


def as_markdown(path, a):
    """A page as plain Markdown, for a reader that is a program."""
    text = a["body"]
    text = re.sub(r"^<figure[^>]*data-chart[^>]*>.*?</figure>\n*", "", text, flags=re.M | re.S)
    text = re.sub(r"^!\[([^\]]*)\]\([^)]*\)(?:\{[^}]*\})?\n*", r"*Picture: \1*\n\n", text, flags=re.M)
    text = re.sub(r"(?<=[*`\w])[ ]?\{ (?:data-at|#|\.)[^}]*\}", "", text)
    out, tab = [], False
    for line in text.split("\n"):
        # A way of saying it under its own name; the words of a note as a quotation.
        m = re.match(r'(===|!!!) (?:\w+ )?"([^"]+)"$', line)
        if m:
            tab = m[1]
            out += [f"**{m[2]}**" if tab == "===" else f"> **{m[2]}**"]
            continue
        if tab and line and not line.startswith("    "):
            tab = False
        out.append((line[4:] if tab == "===" else ("> " + line[4:]).rstrip()) if tab and line else (">" if tab == "!!!" and False else line))
    text = "\n".join(out)
    here = os.path.dirname("/" + path)

    def link(m):
        to, _, at = m[2].partition("#")
        page = os.path.normpath(os.path.join(here, to)).strip("/")
        return f"[{m[1]}]({ADDRESS}{'' if page == 'index.md' else page[:-3] + '/'}index.md{'#' + at if at else ''})"

    text = re.sub(r"\[([^\]]+)\]\(((?!https?:|#)[^)]+\.md(?:#[\w-]+)?)\)", link, text)
    return f"# {a['title']}\n\n> {a['description']}\n\n{text.strip()}\n"


def finish(about):
    search, every = [], pages_in_order()
    # The style and the script carry a mark of what is in them: after a change no one is served the old ones.
    marks = {n: hashlib.sha256((SITE / "assets" / n).read_bytes()).hexdigest()[:8] for n in ("docs.css", "docs.js")}
    for f in sorted(SITE.rglob("*.html")):
        where = f.relative_to(SITE).as_posix()
        path = "index.md" if where == "index.html" else where.removesuffix("/index.html") + ".md"
        soup = BeautifulSoup(f.read_text(), "html.parser")
        art = soup.find("article")
        if path in about:
            dress(soup, art, path, about)
            soup.select_one(".toc").extend(bits(contents(art)))
            search += words(art, path, about)
            edit = soup.select_one("[data-edit]")
            if path in GENERATED:
                edit.decompose()
            else:
                edit["href"] = SOURCE + path
                del edit["data-edit"]
        else:
            # Shown for a wrong address at any depth, so everything it names is named from the top.
            top = re.sub(r"^https?://[^/]+", "", ADDRESS)
            for e in soup.select(".foot,[data-copy]"):
                e.decompose()
            for e in soup.select("[href],[src]"):
                k = "href" if e.has_attr("href") else "src"
                if not re.match(r"https?:|#|/", e[k]):
                    e[k] = top + os.path.normpath(e[k]).lstrip("./") + ("/" if e[k].endswith("/") and os.path.normpath(e[k]) != "." else "")
            soup.html["data-base"] = top
        for e in soup.select("link[rel=stylesheet],script[src]"):
            k = "src" if e.has_attr("src") else "href"
            e[k] += f"?v={marks[e[k].rsplit('/', 1)[-1]]}"
        for i in soup.select("i[data-i]"):
            i.replace_with(*bits(icon(i["data-i"], " ".join(i.get("class", [])))))
        f.write_text(str(soup))
    order = {("" if p == "index.md" else p[:-3] + "/"): n for n, p in enumerate(every)}
    search.sort(key=lambda i: order[i["p"]])
    found = {"items": search, "pages": {("" if p == "index.md" else p[:-3] + "/"): a["title"] for p, a in about.items()}, "often": [p + "/" for p in OFTEN]}
    (SITE / "search.json").write_text(json.dumps(found, ensure_ascii=False, separators=(",", ":")))
    # For programs that read: every page as Markdown, the list of them, and all of them in one file.
    listed = f"# Purowser\n\n> {CONFIG['project']['site_description']}\n\nEvery page is Markdown at the address given here. All of them in one file: {ADDRESS}llms-full.txt\n"
    whole = []
    for area in CONFIG["project"]["nav"]:
        for name, groups in area.items():
            listed += f"\n## {name}\n\n"
            for p in [p for g in groups for ps in g.values() for p in ps]:
                a, text = about[p], as_markdown(p, about[p])
                (SITE / ("" if p == "index.md" else p[:-3]) / "index.md").write_text(text)
                listed += f"- [{a['title']}]({ADDRESS}{'' if p == 'index.md' else p[:-3] + '/'}index.md): {a['description']}\n"
                whole.append(text)
    (SITE / "llms.txt").write_text(listed)
    (SITE / "llms-full.txt").write_text("\n---\n\n".join(whole))


def build():
    WORK.mkdir(parents=True, exist_ok=True)
    about = assemble()
    missing, extra = set(pages_in_order()) - set(about), set(about) - set(pages_in_order())
    if missing or extra:
        sys.exit(f"docs: in the menu without a page: {sorted(missing)}; a page not in the menu: {sorted(extra)}")
    shutil.rmtree(SITE.parent, ignore_errors=True)
    shutil.rmtree(WORK / "theme", ignore_errors=True)
    shutil.copytree(HERE / "theme", WORK / "theme", ignore=shutil.ignore_patterns("assets"))
    text = (HERE / "zensical.toml").read_text().replace("[project]\n", '[project]\ndocs_dir = "src"\nsite_dir = "public/docs"\n', 1)
    (WORK / "zensical.toml").write_text(text)
    tool = Path(sys.executable).with_name("zensical")
    done = subprocess.run([tool, "build", "--clean", "--strict"], cwd=WORK, env={**os.environ, "NO_COLOR": "1"}, capture_output=True, text=True)
    said = (done.stdout + done.stderr).strip()
    if done.returncode or re.search(r"warning|error", said, re.I):
        sys.exit(f"docs: zensical\n{said}")
    # Its own look isn't used; ours goes in its place.
    shutil.rmtree(SITE / "assets", ignore_errors=True)
    shutil.copytree(HERE / "theme/assets", SITE / "assets")
    finish(about)
    return about


if __name__ == "__main__":
    made = build()
    size = sum(f.stat().st_size for f in SITE.rglob("*") if f.is_file())
    print(f"{len(made)} pages, {size / 1e6:.1f} MB: {SITE}")
