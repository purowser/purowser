# D-70: Languages the user adds

- Status: Decided (built)

## Context
Every language of the interface was compiled in, and each one is work with every text that is added or changed. Three can
be looked after: English, Spanish and Turkish. That leaves out most people, though the agent they work with could
translate the interface in minutes. A pack is a file of lines, `key = value`, so it can be read when Purowser opens as
well as when it is built.

## Decision
**Any other language is a file of the user's own.** `<code>.lang` in
`~/Library/Application Support/Purowser/languages`, in the format of the built-in packs, is read once as Purowser opens
and stands in the list after the built-in ones. The folder is beside the profiles, not in one: an agent is sent there, and
it should find nothing else.

**No file replaces a built-in language**, by its code or by its name in the list. A file for a language that becomes
built in later is no longer used.

**It is in force only when the user chooses it.** "System" picks among the built-in languages. A file that appears in the
folder changes nothing by itself, since the texts include the questions by which the user allows or refuses.

**What can't be used is left out, never an error.** A pack is made for one version and stays while Purowser changes. A
text that is missing, empty or has other placeholders is in English, a key nobody knows is ignored, and a file that isn't
a pack isn't listed. Settings says which files aren't used and how many texts are in English; the log says why.

**The file is named by a language code**: a language, and a script or a region where it takes one. Pages hand the code to
the engine, which throws at one that isn't well formed.

**An agent makes the file.** Add Language… in the list copies what it has to know: where the English texts are, where the
new file goes, and what must stay as it is. The English texts are those of the running version, written into a folder of
their own inside, where they aren't taken for a language. The window doesn't show the instructions; it says to copy them
and shows the folder.

**A pack is text.** It is shown as text everywhere and never becomes part of a page.

## Consequences
A translation can say something else than the English does, also in a question about permission. Whoever can write that
folder can write the profile too, so this opens no new way in, and choosing the language is the user's.

Languages with more than one plural form, and those written from right to left, are shown with the two forms and in the
layout there is.

To have a language built in, a prepared issue asks for the file, and for someone who looks after it.
