---
title: Meet Paw
description: "Paw is the assistant in the window. It reads the page beside it and answers, or takes a job and works in tabs of its own."
icon: paw
---
Press the paw in the toolbar. The panel opens beside the page you are on.

![A note called Office coffee is open. Beside it, Paw, with a request typed in.](../img/order-1-ask-light.webp){ data-look="69.6 8.4 29.8 90.6" }

## Ask and Agent

The switch at the top of the panel says how far Paw may go.

| | What Paw does |
|---|---|
| **Ask**{ data-at="80.9 10.6 3.5 4.4" } | reads the page beside it and answers. It changes nothing |
| **Agent**{ data-at="84.1 10.6 4.7 4.4" } | acts in tabs of its own, with all of the browser's tools |

In Agent, Paw opens its tabs in the background. Your page stays in front, and its steps are listed as they happen. What it does with a step that can't be taken back is on [What Paw asks first](asks-first.md).

## What it may read

The first time, Paw asks before it reads the page: **Allow**, **Always Allow** or **Refuse**. What it reads is sent to the model you chose. A page with a sign-in or payment form asks each time, whatever you answered before.

Go to another page and ask on in the same chat. Paw is told that you have left the page it read, and reads the new one when your question is about it.

A PDF in the tab is read page by page. One that is only pictures has no text to read.

What you type into a password, card or one-time code field is not in what Paw reads, and Paw never types into one.

## Choose a model

Paw needs a model to answer. There are two ways to give it one:

- **Sign In with ChatGPT** uses the models in your ChatGPT plan.
- **An API key** uses models you pay for as you go, from OpenAI, Anthropic, Google or OpenRouter. You type the key in the bar above the page. The browser tries it, keeps it sealed, and sends it to that provider only. The model never sees it.

The menus under the box you type in choose the provider, the model and the effort: how hard it thinks. You can set up several providers. The chat goes on with the one you choose, and each keeps the model you last used there. **Sign Out** and **Forget the Key** are beside the menus.

The models are the ones your plan or your key can use, as the provider lists them. With ChatGPT and OpenRouter, a new model is in the menu as soon as it is in their list. With the others it comes with an update of Purowser.

## Files, code and charts

Attach up to six files at a time: pictures, and text files. For a question with numbers in it, Paw can run code and draw a chart from what the page says. Tables, diagrams and formulas are on [What an answer can show](answers.md).

![Paw drew a bar chart of the cups of coffee per day from the table on the page.](../img/paw-chart-light.webp){ data-look="57.5 38.8 39.3 34.9" }

## Chats and what they cost

Chats are kept in your profile, on this Mac. The list goes back to an earlier one, and **Delete This Chat** removes it. Pictures of pages are left out of what is kept.

**Usage** shows what the chat has used: requests, input tokens, how many came from the provider's cache, output tokens, and the cost.
