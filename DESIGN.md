# Design

How the interface of LifScope looks and behaves, and why. The code is `src/theme.rs`; nothing outside it names an interface colour, a font size or an icon glyph.

## Principles

1. **The image comes first.** It gets the largest area, on pure black. Everything around it is quieter than the data.
2. **Colour belongs to the data.** Wavelengths, channels, curves and regions are colourful; the interface is grey. Blue means *selected* or *has the focus* and nothing else.
3. **Display is not data.** Range, colours and zoom never change a count. Text says so where it could be doubted ("brighter than Max, display only").
4. **One command, one place in the code.** Menus, toolbar, keys and right-click menus all run the same `Action` (`src/app/action.rs`), with one name, icon and shortcut.
5. **Nothing that does not work.** No menu or button for a function the program lacks. What cannot be done now is greyed out, not hidden.
6. **The strip of images over the curve is the signature.** Each image sits right above its point on the axis.

## Layout

```
menu bar
toolbar                                              dock switches
explorer   | series, what it is         view mode | properties
           |                                      |  channels / display
           |              image                   |  projection
           |                                      |  regions
           | position: |< < > >| slider  12 / 30  |  profile, fit
metadata   |--------------------------------------|  lanthanide lines
           | Profile  Results  Messages           |  results
status bar: pointer, progress, messages     size, depth, pixel size, zoom
```

Properties show only what applies to the series and the view. In 3D they become rendering, camera, clipping and overlays. Docks resize by their edge and close with Ctrl+B, Ctrl+J and Ctrl+I (Cmd on a Mac). Sizes and folded sections are kept between runs.

## Colour

| Token | Value | Use |
|---|---|---|
| `STAGE` | `#000000` | behind images |
| `FIELD` | `#191C21` | inputs, plots |
| `PANEL` | `#202329` | docks |
| `HEADER` | `#252930` | dock and section heads, menus |
| `BAR` | `#292D34` | toolbar, status bar |
| `RAISED`, `HOVER`, `PRESSED` | `#2F343C`, `#3A414C`, `#474E59` | buttons |
| `LINE`, `EDGE` | `#353A43`, `#474E59` | separators, stronger borders |
| `TEXT` | `#E6E9EF` | text |
| `MUTED` | `#ABB3BF` | labels, units, icons at rest |
| `DIM` | `#777F8C` | disabled only, never text to be read |
| `ACCENT` | `#4DA3FF` | focus, open tab, range |
| `SELECTED` | `#24476A` | selected rows, active tools |
| `STACK`, `TIME`, `PICTURE` | `#4FD1B5`, `#F2A65A`, `#B7A6F2` | marks of the kinds of series only |
| `WARNING`, `ERROR` | `#E9B44C`, `#E76F6F` | always with an icon and words |
| `SERIES` | 8 colours | curves and regions, in this order |

Contrast, computed after WCAG 2.1: `TEXT` is at least 7.9:1 and `MUTED` at least 4.5:1 on every surface, selection and hover included.

## Type

Segoe UI and Segoe UI Semibold from Windows; IBM Plex Sans, which comes with the program, elsewhere and for missing characters. Both have figures of equal width, so numbers do not jump.

| Token | Size | Use |
|---|---|---|
| `BODY` | 13 | controls, lists; semibold for heads |
| `SMALL` | 12 | labels, metadata, axes, status bar |
| `TITLE` | 16 | dialogs, empty window |

Sentence case. No heading is larger than `TITLE`. Saved figures keep IBM Plex, so they look the same from every computer.

## Space and shape

A 4-point grid: gaps of 4, 8 and 12. Controls are 26 high, dock heads 28, the toolbar 32, list rows 24. Corners have a radius of 3, borders are 1 wide, and only menus and dialogs cast a shadow. Sizes are in points, so they follow the scaling set in Windows or macOS.

## Icons

[Lucide](https://lucide.dev) (ISC), cut down to the glyphs in use (`assets/Lucide.ttf`, 14 KB), 16 points in buttons and 14 in rows. One icon has one meaning. Every icon button has a tip with its name and shortcut. To add one, put its code point into the `Icon` list and into the subset.

Each kind of series has its own mark (`paint_kind`), different in shape and in colour: a spectrum in the scanned colours for a lambda scan, stacked sheets (`STACK`) for a z-stack, a clock (`TIME`) for a time series and a picture (`PICTURE`) for a single image. It stands in the explorer, in the filter of the explorer and beside the name of the open series.

## Controls

| Control | Function | Notes |
|---|---|---|
| Icon button | `icon_button` | rest, hover, pressed, on, disabled, focus ring |
| Section | `section` | folds away, stays as it was left |
| Row | `row` | label in an 80-point column, control in the rest |
| Drop-down, number | `pick`, `number` | numbers can be dragged or typed |
| View switch, tabs | `segments`, `tabs` | for two to four choices that stay in sight |
| Choice in words | `words` | for the parts of one tab |
| Table, plain graph | `sheet`, `graph` in `src/app/chart.rs` | what is shown is what is copied and saved |
| Histogram | `histogram` | log counts, two handles, ramp of the colour table below |
| Range of planes | `span` | whole steps |
| Menu line | `menu_item`, `menu_switch` | check mark, name, shortcut |

## Behaviour

- **Feedback**: the status bar shows what is under the pointer, progress with *Cancel*, or the last message for 8 seconds. Only errors come up over the image, and they stay until closed. All messages are kept in the *Messages* tab.
- **Analyses** (*Compare*, *Beads*, *Unmixing*) are tabs of the dock. An empty one says what it is for and offers the first step.
- **Undo** covers regions and the background region, per series, one step per drag.
- **Waiting**: small copies of the images show at once; a spinner only where there is nothing to show yet. Work on data never blocks the window.
- **Motion**: folding a section, 60 ms. Nothing else moves by itself unless *Play* or *Turn slowly* is on.
- **Keyboard**: every command in a menu can be reached with Tab; plain keys wait while text is being typed.

## Not possible yet

egui, the toolkit, has no docking, so docks cannot be moved to another side or into a window of their own. There is no light theme.
