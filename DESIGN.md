---
name: Phonaut
description: A desktop dictation app. The voice is drawn on the left, the words are written on the right.
colors:
  soot: "#0f0f0e"            # the voice side, dark in both themes (#161614 beside the light page)
  scratch: "#ebe7dc"         # lines and headings on soot
  scratch-2: "#9d9a92"       # secondary text on soot
  lamp: "#f2a23c"            # only while the microphone is on
  dark:
    page: "#191918"
    raise: "#242422"
    press: "#2e2e2b"
    ink: "#eeece6"
    ink-2: "#aeaca5"
    ink-3: "#8d8b84"
    line: "ink at 9%"
    edge: "ink at 16%"
    bad: "#ee8573"
  light:
    page: "#fbfbfa"
    raise: "#f0f0ee"
    press: "#e6e6e3"
    ink: "#1b1a18"
    ink-2: "#5a5853"
    ink-3: "#6f6d67"
    line: "ink at 9%"
    edge: "ink at 17%"
    bad: "#b13b2a"
typography:
  words: { family: Literata, use: "what was said, headings, the name" }
  ui: { family: Instrument Sans, use: "labels, buttons, meta" }
  heading: "500 28px/36px words, -.01em"
  group: "500 16px/24px words"
  dictation: "400 16px/26px words"
  body: "400 14px/20px ui"
  hint: "400 13px/20px ui"
  meta: "400 12px/16px ui, tabular figures"
spacing: { unit: 4px, row-padding: 24px 32px, control-gap: 8px, group-gap: 32px }
radii: { control: 8px, inner: 6px, field-large: 12px, strip: 24px }
sizes: { control: 32px, icon: 16px, icon-stroke: 1.5, band: "208 / 264 / 336 / 400px", words: 832px }
motion: { ease: "cubic-bezier(.22, 1, .36, 1)", feedback: 150ms, enter: "240-450ms" }
---

# Phonaut design

The real values live in `ui/style.css` and `ui/strip.css`. When one changes, change it here too.

## Overview

In 1857 the phonautograph scratched a voice into soot-blackened paper, as one wavering line. That is the whole design: **the voice is a line on soot, the words are ink on a page, and they always sit side by side.** Every page of the window keeps those two sides, even Settings, where the soot side holds the group names.

Character: calm, exact, a little warm. People see this app for two seconds at a time, dozens of times a day, so nothing in it may ask for attention.

## Colors

- One warm-grey ramp per theme with three text roles: `ink`, `ink-2`, `ink-3`. Surfaces step up from `page` to `raise` to `press`.
- The soot side stays dark in the light theme too. It is a material, not a theme color.
- **`lamp` is the only bright color and has one meaning: the microphone is on.** The stylus tip, the tray icon, nothing else. No amber buttons, links, badges or charts, or the one promise the color makes is gone.
- `bad` marks deleting everything. Errors use words, not red.
- Main buttons are ink on page, reversed.

## Typography

Literata for anything that is language: dictations, dictionary entries, headings, the name. Instrument Sans for anything that operates the app. Weights 400 and 500. Hierarchy comes from size and color. Times and counts use tabular figures.

Literata has Latin, Greek and Vietnamese letters. Arabic takes the system's own font, 18% larger, and runs from the right. Chinese, Japanese and Korean use the system's fonts as they are.

## Layout

- `.row` is the only layout: `--band` for the voice, the rest for words, at most 832px so lines stay readable.
- The lines of a drawn voice sit level with the lines of its text (26px each).
- Rows are divided by a hairline on the words side only. The soot side is one uninterrupted sheet.
- Everything sits on a 4px grid. Controls are 32px high.

## Elevation

None inside the window: surface steps and hairlines only. The floating strip and the "Deleted" message are the two things that lie on top of something, and only the strip has a shadow, because it lies on other people's windows.

## Shapes

Controls 8px, parts inside a control 6px, the large field 12px, the strip 24px so that it starts as a circle. Key caps have a 2px lower edge.

## Components

- **The line** (`ui/trace.js`). Height is the real loudness, the swing is drawn. At rest it is blank paper with the stylus lifted. Listening, it is written from the left with an amber tip, hollow until the first sound arrives. Writing it down, a brighter stretch travels along it. In the list it is still and quiet, and lights up when the row is hovered.
- **The strip.** A 48px bubble of the same paper with the line in it, top center of the screen with the pointer, clear of the text field that chats have at the bottom. With the first words it opens into a 440px bar, and it grows down to the newest three lines, 16px/24px words, about a second behind the voice. Only new words fade in, and older lines move up and out. It never takes the focus. Hands-free adds round "Discard" and "Done" buttons, except on macOS, where a click would take the focus. It also carries the rare one-line message.
- **Entry.** Length and line on the left, time and text on the right, Copy and Delete on hover or focus.
- **Setting.** Label, one-line hint, control at the right edge. Switches are ink when on.
- **Message.** Bottom left of the words side, always with "Undo" after a delete.
- **Icon.** The line on a soot tile with a lit tip. In the tray it has no amber until the microphone is on. `scripts/icons.py` draws them all.

## Do

- Say what happens in plain words: "Let go of Right Ctrl when you're done".
- Name the key the person actually chose, as a key cap.
- Offer undo instead of asking first. Ask only before deleting everything.
- Show a problem where the instruction would be, with the one button that solves it.

## Don't

- Don't use amber for anything but a live microphone.
- Don't add gradients, glows, emoji, exclamation marks, italics or uppercase labels.
- Don't end short labels with a period.
- Don't animate anything while the app is idle.
- Don't put controls on the soot side, except the one field of the dictionary that is about what is heard.

## Responsive

The window can be as small as 720 by 520. The soot side is 208px below 760px, 264px normally, 336px from 1200px and 400px from 1600px. On Windows the window buttons are drawn by the page so that the soot reaches the edge; macOS keeps its own buttons over the soot side, Linux its own title bar. Reduced motion removes every transition in the window. The strip still fades in and opens, but nothing pops or fades in it.

## Iteration guide

1. Decide which side a new thing belongs to: is it about the voice or about the words?
2. Build it from `.row`, `.set`, `.button`, `.tool`, `.field` before adding a class.
3. Look at it in both themes, at 720, 920 and 1600 wide, and with a long microphone name.
