---
title: Rules for a site
description: "For any site you can say what agents may do there: everything, ask first, only read, or nothing."
icon: globe
---
| Rule | In the panel | Agents on that site |
|---|---|---|
| `allow` | **Allowed** | work as everywhere. This is so for every site without a rule |
| `ask` | **Ask me first** | open and read freely. Each action that changes something waits for your yes in the bar |
| `read-only` | **Read only** | open, read, look, scroll and wait. Nothing that changes the page |
| `block` | **Blocked** | never open it |

A rule covers the site and its subdomains: `example.com` covers `mail.example.com`. Where two fit, the more specific one wins.

It counts for every agent and every way an agent acts: its calls, its scripts, the steps of its workflows, and Paw.

## What each rule stops

- **`ask`**: a click, typing, a choice, a key, an upload, or a request that isn't a plain read. With no one to ask, it is refused.
- **`read-only`**: all of those, and scripts in the page. What still works is reading, scrolling, pointing at things, waiting, saying *cancel* to a dialog, a link that only leads to an address, and `GET` and `HEAD` requests.
- **`block`**: the page is stopped before its request goes out, whether an agent opened it, followed a link, was redirected or met it in a frame. The site never sees the tab. Paw doesn't read it either.

An agent that a rule stops gets `forbidden`, with the site and the rule named, and is told not to look for another way.

## Set one

=== "In the browser"

    Press the lock before the address, and choose under **Agents on this site**.

=== "From a shell"

    ```sh
    pw site-policies                         # every site with a rule
    pw site-policy bank.example block
    pw site-policy news.example read-only
    pw site-policy shop.example ask
    pw site-policy shop.example default      # back to allow
    ```

    Name the site by its host or by an address: `https://www.shop.example/cart` is `shop.example`. A name with other letters is written in its `xn--` form. The browser picks a change up within a second.

=== "For headless sessions"

    ```sh
    purowserd --site-policy bank.example=block \
      --site-policy news.example=read-only
    ```

    These win over each session's own file, and the panel shows them as fixed.

## What comes first

A site's rule comes before everything else: before your [approvals](approvals.md), before the [hold on sends](sends.md), and before Paw's YOLO. None of them lets an agent past it.

What you are asked for each time stays yours to answer: a copy of your tab, work in it, and your site data. A rule doesn't answer those for you.
