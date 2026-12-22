---
title: Passwords
description: "Purowser saves the passwords you sign in with, fills them on their own site, and keeps them sealed."
icon: key
---
When you sign in to a site, Purowser offers to save the password: **Save**, **Not Now**, or **Never for This Site**. The next time, it offers to fill it in.

On a sign-up form it offers **Use a Strong Password**, and saves the one it made.

## See, copy or delete one

**Purowser → Passwords…** lists them. **Show** and **Copy** ask for Touch ID or your login password first. A password you show hides again after two minutes, or when you leave the page. A password you copy is taken off the clipboard after 90 seconds, unless you copied something else.

Deleting one can't be undone.

## Bring them from another browser

Another browser's saved passwords are sealed with its own key, so they come in a file:

1. In the other browser or password manager, export the passwords as a CSV file.
2. In **Purowser → Passwords…**, press **Import…** and choose the file.
3. When it is done, let Purowser move the file to the Trash. It holds your passwords in plain text.

A password you already have for the same site and username stays as it is.

## Where they are kept

Each password is sealed with AES-256-GCM. The key is an item in your macOS Keychain, one for each profile. Your profile's files hold the site and the username in plain text, and never the password.

## Let agents sign in with them

Agents can't reach your saved passwords unless you turn on **Settings → Passwords → Share saved passwords with agents**. Even then an agent never sees one: Purowser types it, only on that site, and only after you allowed that agent there. The whole story is on [Saved sign-ins](../agents/sign-ins.md).

## In a private window

Saved passwords don't fill there, and Purowser doesn't offer to save any. **Settings → Passwords → Fill saved passwords in private windows** lets them fill.
