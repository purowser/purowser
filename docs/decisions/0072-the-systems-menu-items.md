# D-72: The system's menu items are said again from the packs

## Context
Much of a menu is the system's: the page engine puts in "Copy Link" or "Look Up", AppKit adds "Emoji & Symbols" and the
places a window can take. They come in the languages the bundle declares, and it declares English alone. Declaring more
also changes what pages are told about the user's languages, so it isn't done for the sake of a menu. With another
language chosen, half of a menu was in that language and half in English.

## Decision
The items keep their place, their picture, their key and what they do; only their titles are written again, from the
language packs (`system_menu.*`). This is done as a menu opens, and for the menu bar also when AppKit adds an item or
writes a title again. "Undo Typing" becomes the pack's word for Undo, since what it would undo has no words of ours;
where that word is the English one, the longer title stays.

**An item is known by its identifier or its action, never by its words alone.** A bookmark, a window or an app may be
called "Font" or "Quarters".

**A spelling guess is left as it is.** Its title is the word that goes into the text.

**An item without words of ours stays in English.** A new version of macOS may bring one; nothing breaks when it does.

## Consequences
The titles are matched in English, which is safe only while the bundle declares English alone. Who declares another
language there has to change this too.

What macOS draws itself stays in its own language: the list of places to share to, the panels to open and save a file,
the questions about the camera and the microphone, the panels for fonts, colours and spelling.
