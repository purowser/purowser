# Purowser design language

Source: Purowser's own decisions.

Principles:
1. **The page comes first.** The chrome recedes; its colors come from the system or the user's theme, and accents only
   signal state.
2. **Native to the system, themeable by the user.** macOS semantic colors (light/dark and Increase Contrast automatic),
   SF Symbols, the system font. The user may force Light or Dark, pick an accent from fixed swatches or the system's palette and tint the
   frame (Settings); by default everything follows the system. Agents' pages never follow the user's theme. Custom
   colors otherwise only for the agent marker.
3. **Humans and agents are clearly distinct.** An agent tab is recognizable at a glance (color + icon + accessibility label).
4. **macOS 14 baseline.** Only APIs available on 14. macOS 26's glass effect only later, optionally, behind a version check.

## Layout

```
┌───────────────────────────────────────────────────────────────────────────┐
│ ● ● ●  [ favicon  Tab title   × ] [ ▌⚙ Agent tab  × ]  +                    │  tab row      38 pt
│  ‹  ›  ↻   [ 🔒 example.com/path                                   ☆ ]       │  toolbar row  40 pt
│ ╭───────────────────────────────────────────────────────────────────────╮ │
│ │━━━━━━━━━━ (progress line, 2 pt)                                       │ │
│ │                                                                       │ │  content: 8 pt inset,
│ │                          web page                                     │ │  10 pt corner radius,
│ │                                                                       │ │  1 px separator border
│ ╰───────────────────────────────────────────────────────────────────────╯ │
└───────────────────────────────────────────────────────────────────────────┘
```

- Window: transparent title bar + full-size content; an empty `NSToolbar` (`unifiedCompact`) makes the title bar 38 pt so the traffic lights center on the tab row. The toolbar's own view is hidden (again after full screen): since macOS 26 it is a sheet of glass over the whole title bar that would take every press meant for the tab row.
- A press anywhere on a tab (its title, its icon) is the tab's: a drag moves the tab, never the window. The window
  server moves a window from its title bar before the app sees the press, wherever a view there says it may (AppKit's
  own views inside a label or an image do), so while the pointer is on a tab the window is held still (`isMovable`
  off) and lets go off the tabs. A press on the strip's empty part moves it by hand if it was left held.
- Background: `NSVisualEffectView` (`underWindowBackground`, behind-window blending, follows window active state).
- The tab row starts after the traffic lights (8 pt from the left in full screen). Dragging empty space moves the window; double-click zooms it.

## The sheet
With tabs on top, the active tab, the toolbar and the page are one surface, the sheet: `controlBackgroundColor`
(white) in light, a grey lighter than the strip in dark (`white 0.215`), with `content_radius` corners, from under the
tab row to the window's lower inset. The page is its lower part (square at the top, its border the line under the
toolbar). The active tab is filled with the sheet's color and its outline runs into the sheet: rounded shoulders,
and feet that curve outward past the tab's own width. The other tabs have no plate; the pointer over one gives it a
soft plate (`fill_hover`, radius 8, clear of the sheet). Between two quiet tabs stands a `hairline`, 1 × 14 pt, in
the middle of the gap and level with the icons (on whole pixels at 2x): none beside the active tab, the one under the
pointer or the one being dragged, none before an agent's tab (its bar divides already), none between two pinned
tabs, none after the last tab. Beside a column of tabs there is no sheet: the page is a
card of its own, and the active row is a plate in the sheet's color (`tab_radius`; with Increase Contrast it also
gets the `border`, 1 pt).

## The toolbar's end
After the address field, from the left: the notes button, the assistant's, the downloads button while something
downloads or waits to be seen, and the menu (`ellipsis`, its dots upright). The bookmark star sits inside the address
field's end. The menu holds copies of the menu bar's own items, in groups: new tab and windows; history, bookmarks,
passwords, workflows; zoom; find, print, save; settings. A private window shows its mark in place of the notes and
assistant buttons, and no star.

## No focus rings
A field that has the keys shows it by its caret and selection, never by a ring in the accent color: the address
field, the new tab page's field, the find bar, the search fields and text fields of the windows and panels, the
assistant's composer, and the tab strip (the active tab shows where the arrow keys go).

## Metrics (pt)

| Token | Value |
|---|---|
| `tab_row_height` | 38 (roomy: 39) |
| `toolbar_height` | 40 (roomy: 46) |
| `content_inset` | 8 |
| `content_radius` | 10 |
| `traffic_light_space` | 78 (85 in the title band beside a column of tabs) |
| `tab_height` | 28 (a row of a tab column) |
| `tab_joined` | 31 (roomy: 34): a top tab, standing on the sheet |
| `tab_shoulder` / `tab_foot` | 10 / 8: the active top tab's upper corners, and the curve its lower corners make into the sheet |
| `tab_radius` | 7 |
| `tab_min_width` / `tab_max_width` | 96 / 220 |
| `tab_gap` | 4 |
| `icon_button` | 28 × 28, radius 6 |
| `address_height` | 30 (roomy: 34), a capsule: its ends' radius is half its height |
| `title_band` | 52: beside a column of tabs, the system's tall title bar, where the traffic lights are |
| `bookmarks_bar` | 32 |
| `progress_height` | 2 |

## Colors (all derived from system semantic colors)

| Token | Source | Use |
|---|---|---|
| `fill_active` | `labelColor` 10% | pressed button, a button's plate under the pointer |
| `fill_hover` | `labelColor` 6% | hover |
| `fill_field` | `labelColor` 6% | address bar |
| `border` | `separatorColor` | content border |
| `hairline` | `labelColor` 10% (40% with Increase Contrast) | between two quiet top tabs (`separatorColor` blends away over the window's material) |
| `text` / `text_secondary` | `labelColor` / `secondaryLabelColor` | |
| `progress` | `controlAccentColor` | progress line |
| **`agent`** | `systemPurpleColor` | agent tab: 2 pt bar on the leading edge, icon tint (an active one stands on the sheet, or on its plate in a column, as any tab does); 14% as the agent bar's ground |

With Increase Contrast on, fills go to 16% and the border becomes 1 pt `labelColor` at 40%. With Reduce Motion on, nothing animates.

## Motion
Only a change the user's own pointer caused moves, and only on layer properties run by Core Animation (nothing
repeats, nothing per frame on our side). Everything else snaps, agents' changes and page updates included.
- Tab fill (hover, selection by click): 0.12 s from the current color (a top tab's shape, a column row's layer). It counts as the pointer's when it
  comes within 0.15 s of its event. The hairlines beside a tab come and go with it, in the same time.
- A toolbar button has no bezel: a plate behind it (`fill_active`, radius 7) comes up under the pointer and goes
  as it leaves, 0.15 s each way. A disabled button gets none.
- The new tab button ("+") is the same, with a round plate. On top it sits level with the tabs' icons (centred on
  the tabs' row, not on the strip above it), the gap between tabs after the last one; the active tab's foot curves
  out only at the strip's bottom edge, below the plate.
- The top row, when the user's pointer opens or closes a tab or drags one: each tab that changes place slides there
  from where it shows (0.18 s, ease-out; a slide running goes on from where it is). A tab opened with "+" comes in
  from 18 pt before its place and from transparent, in the same time (it counts as the click's for 1 s: its page
  takes a moment to make). A tab closed with its × or a middle click fades where it stands (0.10 s) while the others
  close the gap, then leaves the strip (taking no clicks meanwhile). "+" and the hairlines go with the tabs; a
  dropped tab settles into its place. Only the layers' transforms and opacity move: widths snap. An agent's tabs,
  keys (⌘T, ⌘W), menus and the pages' own changes move nothing; neither does a column of tabs.
- Nothing moves with Reduce Motion or in background mode. Test hooks count the fades and slides started: IT-304 and
  IT-486 check that agents' tab changes start none.

## Tab titles
Every tab keeps room for its close button (20 pt), shown or not, so a title never jumps when the button appears on
hover; a title too long ends in "…".

## Loading ring and site icons
- A human tab that loads shows a three-quarter arc in `controlAccentColor` (1.75 pt, round caps) in place of its icon,
  turned by Core Animation (0.9 s a turn) and removed when the load ends. It stays still with Reduce Motion. Agent tabs
  never show it (they keep `cpu`), and neither do windows in background mode.
- Bookmarks bar items show the site's icon at 16 pt before the title (`globe` until it is known), with no bezel:
  each is as wide as its icon and title plus 7 pt at both ends, measured to the ink (180 pt at most, the title cut
  inside that room), 24 pt high, 2 pt apart; the title in `labelColor`, 5 pt after the icon. Under the pointer a pill
  (`fill_active`, round ends) fades in behind it. An empty bar
  takes no room: it shows (when turned on) once there is a bookmark.
- Bookmarks are on the bar or among the other bookmarks. While there are other bookmarks, the bar ends with Other
  Bookmarks (`folder`, the bar's item look, 2 pt from the bar's right end; the bar's own items fill the room before
  it, 6 pt clear of it): a menu of the first 300 with their icons, then Edit Bookmarks…. An import puts what sat right
  on the other browser's bar on the bar and the rest (its folders flattened) among the other bookmarks.
- Site icons are fetched for the user's tabs as soon as the page has a title, and saved in the profile
  (`favicons/<host>`), so the bar, the new tab page and restored tabs have them at once on the next launch. Agents'
  tabs show no icon and fetch none.

### Compact and roomy bars
Settings → Tabs → Tab row and toolbar: Compact (the default) or Roomy. Roomy makes the bars at the window's top
taller while the tabs are on top: the tab row, a tab in it, the toolbar and the address field (the table's second
numbers). Nothing else changes: the buttons, the symbols and the text keep their sizes and stay centred in the taller
bars. A change is in force at once in every window (it snaps), and `settings.json` keeps it (`"bars": "roomy"`; a
file without the key means compact).

Beside a column of tabs the toolbar is in the title band, whose height is the system's title bar, where the traffic
lights sit. So the column's layout keeps the compact sizes whatever the setting, and the row in Settings waits (dimmed)
while the tabs are on a side, as Collapse does while they are on top. The choice is kept for when the tabs are on top
again.

## Tab hover card
264 pt wide, under the tab and aligned to its leading edge (6 pt gap), on the `panel` surface with a 0.5 pt `border`,
`content_radius` and the window shadow. 12 pt padding. The title is 13 pt semibold, up to two lines. The site is 11.5
pt in `secondaryLabelColor`. Then rows 8 pt under the site and 4 pt apart, each a 14 pt symbol and 11.5 pt text at
31 pt:
- An agent's tab: `cursorarrow.rays` in the `agent` color and "Agent: <name>", or `exclamationmark.circle.fill` in the
  `attention` color and "<name> needs you: see the bar"; up to two lines.
- `memorychip` and "<n> MB memory · <n>% CPU", or `moon.zzz` and "Sleeping". The CPU share is the page process's,
  one core being 100 % as in Activity Monitor, over the last second; it fills in once two readings are there (the
  first is taken while the pointer rests).

It appears after a 0.45 s rest and follows to the next tab without waiting. While it shows its numbers are read
again each second; hidden, nothing is read. All of Purowser's use is on its own page (Purowser → Usage).

## Watching an agent's tab
- An agent's tab the user looks at is read-only until Take Over: the agent bar above it ("<agent> is
  working in this tab — …" with Take Over and Stop) stays, and the page takes no clicks, keys, scrolling, hover or
  drops. Its cursor stays the arrow.
- A click or key on the page, or a chrome action that would change it, never pauses the agent. For 2.5 s the bar
  reads "<agent> is working here. Take Over to use this page." and Take Over flashes twice (its pressed look, 120 ms
  apart).
- Take Over gives the page the keyboard; Give Back locks it again.
- Once Paw has answered, the bar over a tab it worked in reads "Paw is done here. Take Over to use this page.",
  without Stop (Stop closes the tab, and with it what Paw did there). Its next call on the tab brings the working bar
  back. For other agents the bar stays as it is: between two calls nobody can tell that they are done.
- The watched page is drawn by the agent stage, placed exactly over the page area as a child window. Its
  bottom corners take the content area's radius and its edge the content's 1 pt border, so it looks like any page.
- An agent that waits for the user's answer (a request in the bar) marks its tabs: a 9 pt `systemOrangeColor` dot,
  ringed 1.5 pt in the window background, on the icon's top trailing corner. It shows in the top row, the side
  column and the collapsed rail, and fades in and out twice when it appears (none with reduced motion). The hover
  card says "<agent> needs you: see the bar" with an orange `exclamationmark.circle.fill`, and VoiceOver reads
  "needs you" after the tab's name. The Dock icon's badge counts the requests waiting in every window.
- Every request shows in the agent bar on whatever tab the user is on, with a 3 pt orange stripe on its leading
  edge that fades in and out twice when one more request comes. It stays until the request is answered and never
  takes the keyboard. A help request (`page.ask_help`) reads "<agent> needs your help: “<reason>”" with Go to Tab
  and Decline, and "· N more waiting" when there are others. On the agent's tab it says to Take Over, do it and give
  the tab back; taken over, it waits for Give Back.

## The browser's own pages
- History (⌘Y), Workflows, Edit Bookmarks (⌥⌘B), About and Usage open as pages in a tab (`purowser://history`, …;
  D-59): one shell for all, in system colours and fonts. An 880 px column with 40 px sides; a sticky top with the
  page's name (28 px bold), the search (300 px) and at most one action; a hairline under it once the list scrolls. 38
  px rows with 9 px corners that fill under the pointer or the keyboard; their buttons show on hover or focus, the one
  that removes turning red under the pointer. Group headings in 13 px semibold secondary. One sentence where an empty
  list would be.
- Usage (Purowser → Usage, `purowser://usage`): all of Purowser's memory, CPU and disk activity as three figures in a
  row (14 px corners on the `fill`; the label 13 px semibold secondary, the number 30 px with tabular figures, what it
  covers in 12.5 px, then the last minute as a 64 px plot: a 2 px line in the accent (over a 12 % area where it starts
  at zero: CPU and disk; memory's spans what it did), a faint baseline; under the pointer the nearest sample is marked
  and its value and age show above it). CPU counts as Activity Monitor does (one core is 100 %, so it can pass it);
  disk activity is bytes read and written a second. Under them "Where it goes": Purowser itself, the pages (with their
  processes' count), network, graphics, helpers, each with a 6 px bar of its share of the memory and its memory, CPU
  and disk. Helpers are the programs of Purowser's bundle that run (the agents' bridge, the command line, a script
  worker). Then "On disk": this profile's folder, its website data and caches (WebKit's store, outside the profile),
  the app's caches and the app, with a total; measured off the main thread every 10 s. A sample a second only while
  the page is in front; between two the numbers count and the plots slide (and rescale) in 420 ms (ease-out), and
  settle on the sample's value; none of that under Reduce Motion.
- History: days, the time, the site's icon, the title and the host; the trash or Delete removes a page; Clear
  History… opens a small sheet under it (the last hour, 24 hours, 7 days, everything) with a red Clear.
- Bookmarks: the bar's order, then (once there are any) the other bookmarks, each part under a heading in the
  history's day-heading style; the folder button on a row moves it to the other part's end. A grip at a row's start
  (shown under the pointer) drags it within its part: it lifts with a shadow and follows the pointer while the others
  slide to make room. ⌥↑ / ⌥↓ move the focused row. The pencil turns the row
  into Name and Address fields with Cancel and Save (Enter saves, Esc puts the row back; an address that isn't one
  is said under it). The trash (or Delete) folds the row away, and a line at the bottom says which one went, with
  Undo, for 6 s.
- A right click on a bookmark in the bookmarks bar: Open in New Tab (in the background), Edit… (an alert sheet with
  Name and Address, labels right-aligned, Save / Cancel), Delete, then Edit Bookmarks….
- Play (`purowser://play`): a small game, for when the connection is gone or any time. Out in space, a tabby cat
  runs along the ground catching meteors as they drift down, past a ball of yarn, a mug, the router (its light
  blinking) and a pile of books; harder things come as the run speeds up. The screen fills the page: whole pixels,
  as many as the width takes (at least 272 across, never smoothed), the sky growing to the page's height and the
  page around it in the sky's colour. The sky is plain: a ringed planet and a small blue one drift slower than
  the ground (not at all for those who asked for less motion); the ground is a line and its grain, on the sky's
  colour. Space, ↑ or a click jumps (held,
  higher), once more in the air pounces, P pauses; a tab out of sight pauses itself. Drawn on the screen, top
  right in 3 × 5 digits: the count (the way run, 5 a meteor; none before the first run), the meteors caught before
  it, and the best score under it after a trophy. In the middle while no run goes on: a big pixel 404 before the
  first, two bars when paused, and a space bar that is pressed now and then. Over the screen, top left: the two
  looks as pictures (four colours; a black-and-white check), their names for VoiceOver and the pointer's tip; C
  switches. Black and white until the user picks a look; then theirs, kept. Not picked, colour comes back with the
  connection, wiping in from the left while the run goes on. Space is dark in both looks, whatever the browser's.
- View Source (`view-source:<address>`, also typed in the address bar): the source as the server sent it, in a tab
  of its own whose address is that one; Reload fetches it again. Numbered lines (the numbers in a column of their
  own, never selected or copied with the text), 12 px monospaced; tags, attribute names, values, comments,
  keywords, strings, numbers and selectors in colours of their own, in light and in dark (a source past 1 MB
  plain). `href` and `src` values are links to their own sources (against the document's `<base>` where it has
  one; with ⌘ or the middle button, in a new tab). Read in the page's own encoding. A sticky bar on top with "Wrap
  lines", on by default and remembered.
- A page that can't be reached for want of a connection: the game in its place, the address bar still on that
  address and the tab named after its host. Top middle, a pill as tall as the looks: "No connection: <host>" (what
  the system said as its tip); once the connection is back, "Open <host>". Any other failure:
  the screen with Try Again, as before.

## Notifications
- A site's question is the tab's permission dialog, as for the camera: "<site> wants to show notifications." with
  Allow and Don't Allow. The site panel lists the answer under Permissions (`bell.fill`, Allowed or Blocked) and
  resets it.
- In Notification Center: the page's title as the title, the site as the subtitle, the page's body; grouped by site;
  the default sound. Shown as a banner even while Purowser is in front. A click brings Purowser forward on that tab.

## Passwords
- Saving: after a sign-in on a user's tab, a 34 pt bar along the page's top (the memory saver's look:
  `fill_field`, a hairline at the bottom): "Save the password for <username> on <site>?" with Save, Never for This
  Site and Not Now; "Update the saved password…" with Update and Not Now when the username has another one. It never
  takes the keyboard, and stays until answered, replaced or the tab closes.
- Filling: a click into a sign-in field of a site with saved passwords opens a menu under the field, without its
  check-mark column so the icons line up with its edge. Each account is two lines: the username (No username where
  there is none), and under it the site and the password as eight dots, as the system's subtitle (which follows the
  row's highlight; before macOS 14.4, a second line in 11 pt secondary); the site's icon at
  18 pt, a `person.crop.circle` where none is known. The last used first. A field for a new password begins with
  Use a Strong Password (`key.fill`) and under it where it will be kept ("Saved for <site> in Passwords"). A
  separator, then Passwords… (`key`).
- Purowser → Passwords… opens `purowser://passwords` in a tab (D-59): the search and Import… on top, then rows:
  the site's icon, the site, the username in secondary, and Show (an eye), Copy and Delete on the right under the
  pointer. Show and Copy ask for Touch ID or the login password first (the system's question); once passed, that
  page (that very document) stays unlocked for 2 minutes. A shown password sits after the username in 12.5 px
  monospaced on a soft fill, not selectable; a click copies it. It goes on Hide, when the unlock ends, when the tab
  is hidden or left. A copied one is marked concealed and leaves the clipboard after 90 s unless something else was
  copied. Delete asks first, on a sheet; Import… is the file panel and a sheet.
- Settings → Passwords: a Passwords… button, and "Share saved passwords with agents" with an 11 pt secondary hint.
- Settings → Import from Another Browser: a row for each profile of a browser on the Mac that keeps bookmarks or a
  history ("Google Chrome — Person 1"), with Import; under it what the import did ("Added 12 bookmarks, and 340
  pages to the history") or why it couldn't. One sentence when none is found. Passwords come from an export file
  (the Passwords page's Import…).

## Dragging tabs
- A press on a tab selects it; moving it 4 pt makes it a drag. The tab follows the pointer along the row (or the
  column), within the strip, above its neighbours; the others take their places around the slot nearest its centre.
  Dropped, it settles into its place. Pinned tabs move among the pinned, the others after them. In the top row the
  others slide to their places (see Motion); a column snaps.
- The press is followed with AppKit's tracking loop, so the moves and the release reach the strip wherever the pointer
  goes.

## Find bar
- Edit → Find: Find… ⌘F, Find Next ⌘G, Find Previous ⇧⌘G, Use Selection for Find ⌘E.
- A 340 × 38 pt card at the page's top right, 12 pt from the edge and 10 pt below the content's top (under the agent
  and memory bars when they show), on the `panel` surface with a 0.5 pt `border` and 10 pt corners. A borderless
  13 pt field, the count in 11.5 pt `secondaryLabelColor` ("3 of 143", "1000+" past 1000, "No results"), then
  `chevron.up`, `chevron.down` and `xmark` circle buttons.
- Return and ⇧Return move to the next and previous match, Escape closes it and gives the page the keyboard back.
  Another tab closes it and clears its highlights. WebKit draws the matches (all highlighted, the current one
  marked, the page dimmed around them). Built the first time it opens.

## Theme and settings
- Purowser → Settings… (⌘,) opens `purowser://settings` in a tab (D-59): groups on cards (12 px corners, a hairline
  between rows): Appearance (Light or dark as a segmented control, Accent color and Window tint as 22 px swatches
  with the chosen one ringed and its name under the row, Translucent window frame), Tabs (where, the bars' size,
  Collapse),
  Language, Typing, Passwords (Open… opens the passwords page; Share with agents; private windows), When an
  agent asks (a menu per approval, D-42), Experiments. Switches as the system's. A row's text on the left, its hint
  under it, the control on the right.
- What widens what agents may do (Share saved passwords with agents turned on, an approval set to Allow) asks first
  in a sheet on the window, with the browser's words; the page shows the old value until the answer.
- Swatches: Blue, Green, Orange, Pink, Graphite (`systemBlue`… `systemGray`). No purple or indigo (agents' color), no
  red (failures). The accent's "System" uses `controlAccentColor`; the tint's "None" adds no layer.
- After the fixed swatches of each row, a swatch of the same size in the spectrum's colors, "Custom": it opens the
  system's color picker. The color picked there is the user's own (`{"custom":"#rrggbb"}` in the settings file),
  for the accent or for the tint, and may be any color, purple and red included: the fixed swatches keep clear
  of those, a user who picks one has chosen it. While such a color is in force no fixed swatch has the ring: the
  spectrum swatch has it, with the color in its middle.
- Under Typing, "Correct and replace text as you type", off by default: off, nothing changes what is typed, in pages
  or in the browser's own fields (no spelling correction, text replacements, smart quotes or dashes, capitals or a
  period after two spaces); on, pages follow the Mac's Keyboard settings. An agent's typing is never changed. The
  Edit menu keeps Spelling and Grammar → Check Spelling While Typing (marks only); the Substitutions menu, and the
  same items of a page's right-click menu, gave way to this switch.
- Under Experiments, "Zoom pages with a trackpad pinch", on by default: on, a pinch magnifies the user's pages
  (never an agent's), scaled by the browser rather than by the web view's own pinch (D-51); turned off again, or
  with Actual Size, a magnified page goes back to its size.
- A forced appearance is the app's (`NSApp.appearance`): chrome, menus, panels and the user's pages follow; agents' web
  views are pinned to the system's appearance.
- The tint is a plain layer under the chrome at 10 % (the page covers it: only the frame shows it).
- Everything the chrome draws in the accent goes through `theme::accent()`: focus rings, the loading ring, page
  progress, download progress and the finished disc, link buttons, selections, the notes button. AppKit's own
  accents don't follow (text selection, standard controls such as segmented controls and checkboxes, the menu
  highlight); they keep the system's.

## Side tabs
- View → Tabs on Top / on the Left / on the Right (`settings.json`, every window at once). A change snaps: no
  animation, no hover-expand, no drag-resize.
- The column is the widest top tab plus the content inset on each side: `TAB_MAX + 2 × CONTENT_INSET` = 236 pt.
  A row is a top tab's height (`TAB_HEIGHT`) with the same gap, and "+" follows the last row.
- The toolbar moves into the title band beside the column, at the compact sizes. The band is the system's tall title
  bar (`TITLE_BAND` = 52 pt: the window's toolbar style is Unified, on top it is UnifiedCompact), so the field, the
  buttons and the traffic lights share its middle line, with 11 pt above and below the field. With the column on the
  right the toolbar starts after the traffic lights (`TRAFFIC_LIGHTS_BAND`). The page starts right under the band.
- The bookmarks bar starts 8 pt up in the band, so its icons are 11 pt under the field too. The column's first tab is
  on the bookmarks' line; without the bar it is level with the page's top.
- The column scrolls with the wheel when it doesn't fit; a newly active tab is scrolled into view. ↑/↓ switch tabs
  when the column has focus. The hover card opens beside the tab, on the page's side.
- View → Collapse Tab Column: a pinned top tab's width plus the inset each side (`TAB_PINNED + 2 × CONTENT_INSET` =
  56 pt), icons alone, "+" centred; the hover card gives the title. On the left the toolbar still starts after the
  traffic lights, which are wider than the collapsed column.
- A pinned tab in a full column keeps its title (it has the room), without a close button.

## Address suggestions
A child window under the field (`windowBackgroundColor`, 1 pt `border`, `address_radius`). Its first row is what
Return does with what was typed, so Return never surprises: the address it opens, or "Search for “…”", in a 30 pt
row, highlighted until another row is chosen (↓ goes on from it). Then the window's open tabs that match (at most
two; the user's own, not the one in front; "Switch to Tab — <address>" under the title: picked, that tab comes
forward and nothing loads; an empty new tab it was picked in goes), bookmarks that match (at most two;
"Bookmark — <address>"), the history (40 pt rows: the title and the URL), and search suggestions (30 pt rows with
`magnifyingglass` and the text). An address shows once, as its first kind. Each row has the site's icon, or a symbol
for what it is where none is known (`square.on.square` a tab, `star` a bookmark, `globe` an address). The
highlighted row is filled with `selectedContentBackgroundColor`. A private window lists no bookmarks and no history.

There is one selection. The arrows move it, and the field then shows the chosen row's address or words (what Return
opens); Escape puts back what was typed and closes the list. The pointer over a row selects it without changing the
field and gives it up on leaving; the arrows go on from the pointer's row. The selected row's words and symbol are
drawn in `alternateSelectedControlTextColor`. A press on a row opens it.

## Downloads button
- While the user's downloads run, a 2 pt ring in the accent color around the arrow fills with their combined
  progress, over a faint track; an arc turns (one turn a second) while a size is unknown, and stays still under
  Reduce Motion. The arrow drops in from 7 pt above once when a download starts (0.35 s, ease out).
- When the last one ends well, the ring closes and fades (0.7 s) and the button shows a white arrow on an accent disc
  (red when it failed) until the panel is opened. The color is in the image: the toolbar bezel ignores a tint.
- A 4 Hz refresh runs only while something downloads; motion only for the user's downloads, never in background mode.

## Downloads panel
360 pt wide, on the `panel` surface. The header is "Downloads" (14 pt semibold) with an "Open Folder" text button.
The rows sit in a `card`, 58 pt each, at most 8, newest first:
- A symbol for the file's kind (`doc.zipper`, `photo`, `film`, `music.note`, `doc.text`, `doc.richtext`,
  `shippingbox`, else `doc.fill`) in `tertiaryLabelColor`. macOS's file icons cost about 9 MB more.
- A finished image (PNG, JPEG, GIF, HEIC, WebP, TIFF, BMP) shows its thumbnail there instead, 32 pt with 5 pt
  corners. ImageIO makes it at 72 px on a background thread while the panel shows (the image is decoded at that
  size, never whole), kept for the session. Measured: no footprint difference against a non-image row.
- The name, 13 pt medium. Then the status, 11.5 pt: "12 MB of 98 MB · 4 MB/s · 20s left", the size when done,
  "Cancelled" or "Failed: …".
- A running row has a 3 pt bar (`fill_field` track, `controlAccentColor` fill) and `xmark.circle.fill` (Cancel). A
  finished row has `magnifyingglass` (Show in Finder), and a click on it opens the file.

## Panels
Popovers (site panel, notes) draw their own opaque surface instead of the system material: over a light page the
material left white text on light glass.

The site panel's cards, top to bottom: the certificate (or what an insecure connection means), Permissions (the
user's answers, Reset Permissions), Cookies and site data (what clearing costs, in a line, and Clear This Site's
Data: everything the page's data store keeps for the site goes, the page loads again, the panel closes), and the
workflows agents learned there.

| Token | Value |
|---|---|
| `panel` | the panel's surface: `windowBackgroundColor`, blended 4.5% toward black in light so white cards stand out |
| `panel_width` | 340 (site panel) |
| `panel_padding` | 16 (2 × `content_inset`) |
| `card` | rows grouped on a `content_radius` shape: `controlBackgroundColor` with a 0.5 pt `border` in light, `fill_field` in dark |
| `card_row` | 30, 12 pt inner padding, 0.5 pt `border` hairlines between rows, inset by the padding |
| `section_heading` | system 12 pt semibold, `secondaryLabelColor`, above its card |
| `badge` | 32 × 32, radius 8, the state color at 16% (26% with Increase Contrast) behind its symbol |
| `chip` | 18 tall capsule, system 11 pt medium in the state color, on that color at 16% |
| state colors | `systemGreenColor` secure / allowed, `systemOrangeColor` not secure, `systemRedColor` blocked / delete |
| text buttons | borderless, system 12.5 pt medium, `controlAccentColor` (`systemRedColor` when destructive) |

## Paw's steps
What Paw does is said in the user's words, one line per tool ("Opening example.com", "Taking the page's data"):
every tool it may use has such a line, never its bare name. One step stays a line. From the second step of one
part of a turn (between two parts of the answer) the steps gather in one block: a head (while it runs, the step
being done, after a pulsing dot; once done, a check and what it came to, "Worked on example.com", "Worked on 3
sites", "Read this page"), a card listing what the steps touched (each site with `globe`, a workflow used or
learned, code run, a chart, how many steps didn't work, in an orange tone), and "N steps" with a chevron that
shows the lines themselves. The head says only what the steps show: no model writes it. A kept chat opened again
draws the same blocks.

## Typography
- Tab title: system 12.5 pt regular; medium on the selected tab.
- Address bar: system 13 pt; when not editing, the host is primary and the path secondary.
- New tab greeting: system 26 pt semibold.

## Icons (SF Symbols)
`chevron.left`, `chevron.right`, `arrow.clockwise`, `xmark`, `plus`, `lock.fill`, `magnifyingglass`, `star` / `star.fill`, `pawprint` (a tab with no favicon of its own; `globe` elsewhere), `exclamationmark.triangle` (errors), **`cpu`** (agent tab); in the site panel `lock.fill` / `exclamationmark.triangle.fill` (connection), `video.fill`, `mic.fill`, `hand.raised` (permissions).

## New tab page (native)
Built the first time a window shows it (`newtab.rs`); engine hosts never build it. On one axis, a little above the
middle of the page:
- The paw: the app icon's own shape (`icon.svg`) as one shape layer, 28 pt, in `labelColor`, on no plate; 14 pt
  above the date.
- Today's date, 13 pt medium, `secondaryLabelColor`, in the weekday-day-month form of the interface's language (as
  the greeting is), not the Mac's.
- The greeting, 26 pt semibold, 2 pt under the date.
- The search field, 22 pt under it: the toolbar field's sibling, in its fill (`fill_field`), with no border and no
  shadow, a capsule 44 pt tall and up to 600 pt wide. The glass leads (18 pt from the start), the words 15 pt at
  42 pt, where the suggestions' icons and words stand in the list under it; it is no button and there is none at the
  end (Return searches).
- The tiles, 30 pt under the field: "Frequently visited" (hosts visited at least twice, ranked by
  recency-weighted visits), else the bookmarks, with no title over them. Up to 8, in rows centred under the field (as
  many to a row as its width takes, 10 pt apart).
  - Each tile is 66 pt wide: a 44 pt plate (radius 12, `fill_field`, `fill_active` under the pointer) holding the
    site's icon at 20 pt (never scaled up past its size) or a monogram, and its short name under it, 11 pt
    ("ycombinator"). The page title is in the tooltip.
- No fill of its own (a flat background; an accent glow was tried and not kept), layer properties and a few labels.

## App icon
A plain black paw (`#111111`) on a white rounded square, nothing else. Source: `crates/pw-macos/resources/icon.svg`
(1024 canvas, 824 body, radius 186). `Purowser.icns` next to it is generated, and the bundle step copies it:

```
mkdir Purowser.iconset
for s in 16 32 128 256 512; do
  rsvg-convert -w $s -h $s icon.svg -o Purowser.iconset/icon_${s}x${s}.png
  rsvg-convert -w $((s*2)) -h $((s*2)) icon.svg -o Purowser.iconset/icon_${s}x${s}@2x.png
done
iconutil -c icns Purowser.iconset -o Purowser.icns
```

## Accessibility
- Tab: role `radio button` (within a tab group), label = title; agent tabs are labelled "Agent tab: <title>".
- Every icon button has an accessibility label and tooltip (from the language pack).
- Keyboard: Tab cycles focus; arrow keys move within the tab strip.
