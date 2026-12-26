# Capability matrix

Generated from the conformance runs (`docs/reference/capabilities/<platform>.json`, written by IT-254) by `cargo xtask schema`; don't edit by hand. A method a platform lacks answers `unsupported`.

| | macos |
|---|---|
| Engine | webkit 21622.2.11.11.9 |
| Trusted input | yes |
| Clients passing conformance | rust, python, cli, mcp |

## Methods

| Method | macos |
|---|---|
| `hello` | yes |
| `host.health` | yes |
| `session.create` | daemon |
| `session.list` | daemon |
| `session.open` | daemon |
| `session.close` | daemon |
| `session.delete` | daemon |
| `session.attach` | daemon |
| `session.export` | yes |
| `session.import` | yes |
| `page.open` | yes |
| `page.list` | yes |
| `page.close` | yes |
| `page.navigate` | yes |
| `page.fork_request` | yes |
| `page.access_request` | yes |
| `page.ask_help` | yes |
| `page.back` | yes |
| `page.forward` | yes |
| `page.reload` | yes |
| `page.sleep_after` | yes |
| `page.awake` | yes |
| `page.dialog` | yes |
| `page.screenshot` | yes |
| `events.poll` | yes |
| `events.subscribe` | yes |
| `events.unsubscribe` | yes |
| `wait.text` | yes |
| `wait.selector` | yes |
| `journal.query` | yes |
| `journal.note` | yes |
| `journal.export` | yes |
| `notes.list` | yes |
| `notes.add` | yes |
| `notes.update` | yes |
| `notes.delete` | yes |
| `tree.view` | yes |
| `tree.describe` | yes |
| `tree.sends` | yes |
| `tree.read` | yes |
| `tree.extract` | yes |
| `act.click` | yes |
| `act.dblclick` | yes |
| `act.drag` | yes |
| `act.upload` | yes |
| `act.copy_image` | yes |
| `act.paste` | yes |
| `act.fill` | yes |
| `act.fill_secret` | yes |
| `act.type` | yes |
| `act.press` | yes |
| `act.hover` | yes |
| `act.focus` | yes |
| `act.scroll` | yes |
| `act.check` | yes |
| `act.select` | yes |
| `act.fill_form` | yes |
| `script.run` | yes |
| `script.cancel` | yes |
| `net.list` | yes |
| `net.get` | yes |
| `net.config` | yes |
| `net.intercept` | yes |
| `net.rules` | yes |
| `net.unintercept` | yes |
| `net.resolve` | yes |
| `net.replay` | yes |
| `net.send` | yes |
| `net.fetch` | yes |
| `net.save` | yes |
| `file.save` | yes |
| `net.capture` | yes |
| `net.watch` | yes |
| `workflow.save` | yes |
| `workflow.list` | yes |
| `workflow.get` | yes |
| `workflow.delete` | yes |
| `workflow.run` | yes |
| `workflow.learn` | yes |
| `workflow.spawn` | yes |
| `workflow.status` | yes |
| `workflow.cancel` | yes |
| `workflow.resume` | yes |
| `workflow.mark` | yes |
| `challenge.handle` | yes |
| `challenge.done` | yes |
| `page.observe` | yes |
| `resources.block` | yes |
| `challenge.list` | yes |
| `credential.add` | yes |
| `credential.remove` | yes |
| `credential.list` | yes |
| `act.fill_credential` | yes |
