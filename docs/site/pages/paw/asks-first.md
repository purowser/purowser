---
title: What Paw asks first
description: "Paw works on its own until a step can't be taken back. Then it stops, shows you what would go, and waits for your yes."
icon: send
---
## When it stops

You gave Paw a job: *Order the coffee this page asks for.* It opened the shop in a tab of its own, picked the coffee and filled in the form. One press is left, **Place order**, and that can't be taken back.

Paw shows what would go, field by field:

![Paw asks before it presses Place order, and lists the name, the address and the delivery it would send.](../img/order-3-question-light.webp){ data-look="70.6 42.8 28 34.2" }

| Button | What it does |
|---|---|
| **Do It**{ data-at="71.3 71.5 4.9 4.5" } | lets that one step go |
| **Refuse**{ data-at="92 71.5 5.8 4.5" } | stops it. Nothing is sent, and Paw is told so |

What goes is the form as you saw it. If the page changes it as the button is pressed, the press is stopped and nothing goes.

## What it asks about

| Before Paw | The question reads |
|---|---|
| presses a button that sends, posts, buys or deletes | Click “Place order” |
| presses a key that would do the same | Press Enter in “Message” |
| uploads a file | Upload report.pdf |
| sends a request of its own | Send a POST request to … |
| loads a page again that a form led to | Load the page again, which sends its form again |
| runs a saved workflow that sends | Run the saved workflow “weekly-shop” with its steps that send |
| says yes to a page's own “are you sure?” | Answer OK to the page's question |

Reading, opening pages, scrolling and filling in a form are not asked about.

## Turn the questions off

Under the box you type in, the menu reads **Ask First**. Choose **YOLO** and Paw's steps go without a question, until you switch it back.

!!! warning "YOLO sends without you"
    Use it for a job you would let run while you are away. The steps are still listed in the chat afterwards.

## What comes before both

A rule you set for a site counts first. Paw doesn't get into a site you block, YOLO or not, and on a site set to **Read only** it reads and changes nothing. The rules are on [Rules for a site](../agents/sites.md).
