# aimer-inspector

The widget tree of a running Aimer app in a window: what is in it, where each
element is, and what it says. It is itself an Aimer app.

```bash
aimer inspect
```

The first time, on a machine with a display, that offers to build it; `aimer
inspect --install` does so without asking, and `aimer components remove
inspector` takes it out. Over SSH, without a display, or with `--tui`, `aimer
inspect` shows the same tree in the terminal instead.

It shows the tree with an icon for each element and lines joining siblings, the
selected element's rectangle, identity, text and properties in a panel on the right, headed
by its name (click a heading to fold it, or a line to see all of a long value),
and the way down to that element
along the bottom, where clicking a step goes to it. At the end of that bar is how
many elements are listed out of how many there are; rest the pointer on it to
read more. The tree scrolls sideways,
and the line between it and the panel can be dragged.

The toolbar's buttons, left to right, collapse or expand the whole tree, give
each element its own line (wrappers of one rectangle share a line otherwise),
switch inspecting, list off-screen elements too, read the tree again and show or
hide the panel. Rest the pointer on one to read what it does.

In it, the line under the pointer has its element boxed in the app. Clicking a
line chooses it and keeps the box (clicking it again takes the box away). While
it is open, a click in the app selects what was clicked and does not reach the
app; the inspect button (or `Esc` in the app) gives the app its clicks back.
Clicking the badge in the app switches between the two, and the badge is dimmed
while the clicks are the app's. The tree is read again when the app's widgets
change.

Run by hand it takes the app from `AIMER_INSPECT`, or from the app's
`aimer_prendre: listening, endpoint is ...` line pasted into its field. While it
is connected, the app shows a dark pink badge in its top-right corner.

It is a workspace of its own, so building the CLI does not build the GUI
framework.
