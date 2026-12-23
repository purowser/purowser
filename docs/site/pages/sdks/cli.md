---
title: Command line
description: "pw drives Purowser from a terminal or a shell script, as an agent like any other."
icon: term
---
`pw` is inside the app. Give it a short name:

```sh
alias pw=/Applications/Purowser.app/Contents/MacOS/pw
```

```sh
pw open https://example.com      # opens a background tab, and says its page id
pw view <page>                   # the elements to act on, each with a ref
pw type <page> <ref> "text" --enter
pw read <page>                   # the page as Markdown
```

## Options

`--agent <name>`
:   Whose tabs these are. `pw` unless you say.

`--profile <dir>` or `--socket <path>`
:   Another browser than the one of your own profile.

`--session <id>`
:   A [headless session](../agents/sessions.md).

`--json`
:   Answers as JSON, for a script to read.

`--pace instant | quick | person`
:   How long typing and clicking take.

`--speculative-workflows`
:   Turns on the commands for [background runs](../agents/background-runs.md).

## Pages

| Command | What it does |
|---|---|
| `pw pages` | the agent's tabs |
| `pw open <url>` | opens a background tab |
| `pw view <page> [--all] [--peek]` | the elements to act on. `--peek` is for a program that shows the page: the agent’s own next look still tells it every change |
| `pw read <page> [--text]` | the main content as Markdown, with formulas as TeX. `--text`: all text |
| `pw shot <page> <file>` | a picture of the page. With `--json`, also the state and the viewport it shows |
| `pw wait <page> <text>` | waits until the text is there |
| `pw extract <page> [kinds]` | its data as JSON: `tables`, `lists`, `forms`, `jsonld`, `meta`, `images`, with commas between them |
| `pw images <page>` | the pictures it shows |
| `pw close <page>` | closes the tab |

## Actions

A step that sends is shown first. It then goes with `--confirm` and the key shown: `click`, `press`, `type --enter`, `net-replay`.

| Command | What it does |
|---|---|
| `pw click <page> <ref or css>` | clicks |
| `pw type <page> <ref or css> <text> [--clear] [--enter]` | types with real keys |
| `pw press <page> <key>` | presses a key |
| `pw fill-form <page> <field> <text> …` | a whole form in one call, in the order you give. A field is a ref or a CSS selector. For a list, write `--select <field> <option>`, and for a box `--check <field>` or `--uncheck <field>` |
| `pw script <file.js or -> [--args JSON] [--timeout S]` | runs a [script](../agents/scripts.md) |

## Files and pictures

| Command | What it does |
|---|---|
| `pw save <page> <url> [name]` | downloads a file as the page would, also one behind a sign-in, into the agent's own folder |
| `pw upload <page> <ref or css> <file> …` | gives files to a file field |
| `pw copy-image <page> <ref, css or url>` | copies a picture to the agent's own clipboard |
| `pw paste <page> [ref or css]` | pastes it. `--native` pastes your Mac's clipboard instead, if [you allow that](../browser/settings.md#switches-in-the-purowser-menu) |

## What happened

| Command | What it does |
|---|---|
| `pw journal [--since N]` | the agent's actions and events |
| `pw events [--follow] [--kinds a,b] [--page P]` | events as they come |

## Network

| Command | What it does |
|---|---|
| `pw net [--page P] [--url S] [--since N]` | the requests its pages made |
| `pw net-get <id>` | one request in full |
| `pw net-replay <id>` | sends it again |
| `pw net-block <address>` | drops the requests that fit. `*` stands for anything |
| `pw net-mock <address> <body>` | answers them with that body |
| `pw net-rules` and `pw net-unrule <id>` | the rules in force, and taking one away |
| `pw net-decrypt <on or off>` | [decrypts HTTPS](../agents/network.md), or stops it |

## Yours only

These change what agents may do.

| Command | What it does |
|---|---|
| `pw approvals` | each kind of question and its answer |
| `pw approval <name> <ask, allow, refuse or default>` | sets one ([Approvals](../agents/approvals.md)) |
| `pw site-policies` | the sites with a rule |
| `pw site-policy <site> <allow, ask, read-only, block or default>` | sets one ([Rules for a site](../agents/sites.md)) |
| `pw site-policy <site> <sends-go or sends-ask>` | lets agents' sends there go without a question, or asks again |
| `pw credentials` | the saved sign-ins, without passwords |
| `pw credential-add <site> <username>` | saves one for agents. Asks for the password |
| `pw credential-remove <site> <username>` | takes it out |
| `pw credential-grant <agent> <site>` | lets an agent use it |

## Workflows and sessions

| Command | What it does |
|---|---|
| `pw workflows [--url U]` | the saved ones |
| `pw workflow-show <name>` | the steps of one |
| `pw workflow-run <name> [--params JSON] [--allow-side-effects]` | runs it |
| `pw workflow-save <file.json or ->` and `pw workflow-delete <name>` | saves and deletes one |
| `pw sessions` and `pw session-new [name]` | headless sessions, and a new one |
| `pw session-close <id>` and `pw session-delete <id>` | ends one, and removes it |
