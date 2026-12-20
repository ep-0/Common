# Side by side: two pages at once

Status: built. This is the contract for it; studio-ui.md holds for everything that is not said here.

## What it is for

Somebody reads a lesson and writes about it, or has a dialogue open beside the essay it is about. They want both in sight
without arranging windows. At most two pages side by side: a third would be too narrow to write in, and everything would
need a word for "which one".

## How it looks

- One page: exactly as before. Nothing hints at the feature until a tab is taken hold of.
- Two pages: two cards (the same rounded, bordered card as the one page has now) with a gap of 8 px. Each has its own tabs
  in the title strip, and they begin where the card under them begins. One "+" after each group of tabs.
- The side with the keyboard is the one in use. Its front tab looks as a front tab does now. On the other side the front
  tab keeps its filled background, but its words are muted and not medium. No coloured frames, no badges, no words.
- The gap is the divider. Over it the pointer becomes the left-right arrow and a 2 px line shows (`BORDER_STRONG`); it can
  be dragged, a double click makes both halves equal. Neither side gets narrower than 360 px (times the text size).
- With two pages the sidebar leaves by itself below 1280 px of window width (1024 with one) until it is asked for, with the
  same rule as now. One asked for before there were two pages makes room for the second.
- In a strip with little room (less than 120 px for each tab) only a tab in front has its cross; the others keep a few
  letters of their title. With still less they scroll, the one in front stays in sight, and an edge fades out where there
  are more behind it. Resting on a tab shows its whole title.
- When the window has no room for two pages of 360 px, only the side in use is shown, over the full width; the tabs of both
  stay in the strip, and choosing one of the other side shows that side. Nothing is closed or moved by it, and with more
  room both are back.
- Focus mode shows the page in use alone, and puts both back.

## Dragging a tab

A tab is taken hold of and dragged (a small move starts it, a click still is a click). It does not become the front one by
that. Under the pointer goes a chip with the tab's icon and title. While it is dragged:

- **Over the page, one side open:** the half under the pointer (left or right) is tinted (`SELECTED`, see-through enough to
  see the page, with a 2 px `SELECTED_BAR` border, radius 10, inset 4 px). Dropped there, the tab goes to that side and the
  others make up the other. If it is the only tab there is nothing to put beside it: no tint, and dropping does nothing.
- **Over a page, two sides open:** the whole other side is tinted; dropped there the tab goes to the end of that side's tabs
  and is in front. Over its own side nothing is tinted and nothing happens. A tab that is alone on its side changes places
  with the other side instead, and both pages stay as wide as they are.
- **Over the strip:** a 2 px upright line (`SELECTED_BAR`) shows where between the tabs it would go, on either side. Dropped
  there it goes there. That is also how tabs are put in another order. The empty rest of a side's strip is the end of it.
- Escape, another mouse button, or letting go anywhere else, changes nothing. Let go within 8 px of where it was taken, it
  was a click.
- An essay dragged from the list in the sidebar can be dropped on the page in the same way: it opens there. The strip does
  not take it.
- In focus mode nothing is moved to a side, with the mouse or without.
- When the last tab of a side leaves or is closed, the other side has the whole width again. So dragging a tab back among
  the others in the strip is how one goes back to one page.

The moved tab is in front on its side and has the keyboard. The page is moved, not built again: text, place, selection,
scroll, a reply on its way, everything stays.

## Without the mouse

- Right-click (or Shift+F10) on a tab: "Show on the right side" / "Show on the left side" (what applies; none if it is the
  only tab; with one side both), "Close", "Close the others" (of its side). Right-click on an essay in the sidebar has "Open
  beside" when a page is open; an essay behind the page in use comes out to the other side.
- Ctrl+Alt+Right and Ctrl+Alt+Left: the tab in front goes to that side, as if it were dropped on that page. F6: the
  keyboard goes to the other side.
- Ctrl+Tab and Ctrl+Shift+Tab go through the tabs of the side in use. Ctrl+W closes its front tab.
- The palette has "Show this page on the right side", "Show this page on the left side", "Go to the other side" and "Show
  one page only", each only while it can be done. "One page only" puts the tabs of both sides into one row, the left ones
  first, the page in use in front.

## Rules

- Clicking into a page, or reaching it with the keyboard, makes its side the one in use. The click does what it would do
  anyway: a button is pressed at the first click, the caret goes where the click was. The keyboard always comes along, also
  when the click was on a button, on words that can only be selected or on an empty place: what is typed next must not go
  to the page one has just left.
- What is opened goes to the side in use, also what comes back from the trash. The "+" of a side makes it the one in use.
  What is open already is shown where it is. One exception: with two pages, an essay begun from a lesson goes to the other
  side, so that the lesson stays in sight.
- What is selected or moved with the mouse stays in its page: words are selected in one page only, and a heading of the
  outline or a note set aside goes to another place in its own essay only.
- A side panel that had to give way comes back when there is room, with what it showed; nothing is looked up for that. Once
  it was opened or closed by hand it does not come back by itself.
- Closing the front tab of a side shows the one of that side that was used last.
- The status bar shows the line of the page in use.
- What counts as "seen" (a finished reply, for example) counts for both pages in sight, not only for the one in use.
- A note from the Common Book is inserted in the essay that is in sight, if one is; else in the one used last, as before.
- It is kept for the next start: which tab is on which side, the front one of each, the side in use, where the divider is.
  While the pages are being read again (10 s) one that was not in use does not take the keyboard by itself.
  A session written before this opens as it was. A session that makes no sense (a side in front that has no tabs) opens as
  one page; never a crash, never a lost tab.

## In the code

`Workspace::tabs` stays one list, the tabs of the left side first, then those of the right; `Tab::right` says which side.
`Workspace::active` stays the index of the page in use. `Workspace::beside` is the view in front on the other side; with
one side there is none. Views are known by their `EntityId`, so an index is never kept across a change of the list.

A panel that lies over its page keeps presses from what is behind it. So the workspace hears them with an element that lies
in front of everything in the page and takes nothing itself (`render_page`).

Pages ask the workspace, not the window: `page_width` for how much room they have, `in_sight` for whether somebody sees
them, `in_use` for whether they have the keyboard, and they tell it their line with `set_page_status`.
