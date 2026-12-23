---
title: Quick start
description: "Give an agent a tab in three steps: let agents in, connect one, and hand it a page."
icon: play
---
## Let agents in

In the menu bar, turn on **Purowser → Allow Agent Control**. It stays on for this profile until you turn it off, and turning it off drops every agent that is connected.

## Connect one

=== "Claude Code"

    ```sh
    claude mcp add purowser -- \
      /Applications/Purowser.app/Contents/MacOS/purowser-mcp \
      --agent claude
    ```

=== "Python"

    ```python
    # pip install purowser
    from purowser import Browser

    with Browser(agent="my-bot") as browser:
        page = browser.open("https://duckduckgo.com")
        page.type(page.find("combobox"), "rust webkit", submit=True)
        print(page.read()[:500])
    ```

=== "TypeScript"

    ```ts
    // npm install purowser
    import { Browser } from "purowser";

    const browser = await Browser.connect({ agent: "my-bot" });
    const page = await browser.open("https://duckduckgo.com");
    await page.type(await page.find("combobox"), "rust webkit", { submit: true });
    console.log((await page.read()).slice(0, 500));
    browser.close();
    ```

=== "Command line"

    ```sh
    alias pw=/Applications/Purowser.app/Contents/MacOS/pw
    pw open https://example.com
    pw pages
    pw read <page>
    ```

The name after `--agent` or `agent=` is the agent's own. Its tabs, its workflows, its journal and the sign-ins it saves belong to that name, and no other agent can see them. The accounts are yours: where you are signed in, so is the agent.

## Watch it work

Claude Code, or another client, needs something to do: [a first task](connect.md#give-it-a-first-task). The agent's tab opens in the background, with a purple bar before its name. Your own tab stays in front. Open the agent's tab, and [you are watching](watch.md).

![An agent's tab. The bar above the page says that claude is working in this tab, with the buttons Stop and Take Over.](../img/agent-watched-light.webp){ data-look="33 0.9 25.2 4.5" }

## Steps that send are held first

A step that sends, posts, buys or deletes doesn't go the first time. The call answers `needs_confirmation` with what would go out, and goes through with the key that answer gives. By default the browser then asks you too.

=== "Python"

    ```python
    from purowser import PurowserError

    try:
        page.click(order_button)
    except PurowserError as held:
        if held.kind != "needs_confirmation":
            raise
        print(held.data["preview"])     # the button and what its form holds
        page.click(order_button, confirm=held.data["confirm"])
    ```

=== "TypeScript"

    ```ts
    try {
      await page.click(orderButton);
    } catch (held) {
      if (!(held instanceof PurowserError)) throw held;
      if (held.kind !== "needs_confirmation") throw held;
      console.log(held.data.preview);  // the button and what its form holds
      await page.click(orderButton, { confirm: held.data.confirm as string });
    }
    ```

=== "Command line"

    ```sh
    pw click <page> <ref>                    # shows what would go, and a key
    pw click <page> <ref> --confirm <key>    # sends it
    ```

What is held, and who is asked, is on [Before an agent sends](sends.md).

## Next

- [Connect an agent](connect.md): other clients, and the options of the MCP server
- [Scripts](scripts.md): a task's steps in one call
- [Learned workflows](workflows.md): the second time is quicker
