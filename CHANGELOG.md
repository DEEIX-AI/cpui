# Changelog

All notable changes to CPUI are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The [versioning policy](https://cpui.io/guides/versioning/) defines breaking changes and how APIs are deprecated.

## [Unreleased]

### Fixed

- On Windows, application windows now open. They were created hidden and waited for a paint request before their first frame, which Windows never sends to a hidden window, so no window was ever shown.
- Animations no longer crash an application on a display that reports a refresh rate of 0 Hz, as Windows can in a virtual machine or over Remote Desktop, and as Wayland does for an unknown rate. Such a display, or one reporting 1 Hz, animates at 60 frames a second.
- Clicks in web applications land on the controls they point at when the browser reports different display and input pixel scales, as it can under device emulation.
- With a screen reader on, items that share a key no longer crash the application. The accessibility tree listed both under one id, which the platform adapters reject; it now lists the first. Focus on a control the tree leaves out, such as an input inside a widget described as a button, no longer crashes it either and falls on the window.
- Modal dialogs keep keyboard and assistive technology actions inside the active dialog, including when they are declared in a table, accordion or another dialog.
- On macOS, quitting with the Quit menu item, Command + Q or the Dock asks `App::close_requested` for each window, as closing them does, and quits only if all agree. It quit at once, so a confirmation such as "Discard changes?" was skipped. A logout, restart or shutdown still quits without asking.
- Sliders snap to the nearer of the last step and the upper endpoint when the step does not divide the range. Adjacent large integer values keep distinct positions.
- On Windows and X11, keys still held when a window gains focus no longer act in it. winit reports them as presses, so the Enter that confirmed a file dialog could press the focused button again, and the W of a Ctrl + W that an application binds to close another window could be typed into the focused input.
- On Linux, closing a window while Zenity or KDialog is open could send the old dialog's paths to a new window of the same name or clear its pending dialog. Results now go only to the request that opened the dialog.
- On Linux, the dark appearance is applied when the desktop portal answers after the first window opened. A first window waits up to 100 ms for the answer, which a portal started on demand, as at the first launch after login, can miss; the later answer was stored but no window was told, so the application kept the fallback appearance, usually light, until it was resized or the appearance changed.
- Calendars leave cells before year 1 and after year 9999 blank. Boundary dates appear once and stay in the correct weekday column.
- Shortcuts work on keyboard layouts whose letters are not Latin, such as Russian, Greek or Hebrew. With Ctrl or Command, a key that types such a letter or other non-ASCII character counts as the Latin letter or digit at its place on a US layout, so Ctrl + C copies and Ctrl + V pastes. They did nothing before. Keys typed alone keep their character, and Latin layouts such as Dvorak or AZERTY keep their letters.
- In right-to-left text inputs, Left now moves the caret left, and Right moves it right. Word navigation and selection follow the same direction through mixed text, wrapped lines and paragraphs of either direction, and reach every letter of a right-to-left word at the start or end of a wrapped line. Where right-to-left and left-to-right text meet, one position can be drawn in two places and two positions in one: the caret now stops at each of those places, against the character it crossed, so every position can be reached with the arrow keys, and a click puts the caret where it was clicked.
- On Windows, the title bar and the content agree after the appearance changes at run time. Switching between the system, light and dark appearances left the content on the appearance the window was created with, and for a window opened with the system appearance, any settings broadcast from Windows put back the system's title bar over a light or dark one. The system appearance is now read from `AppsUseLightTheme` in the registry and followed as it changes.
- The input method's candidate window follows the text after a window moves to a display with another scale, on Windows and X11, and after switching between windows, on Windows. The position was sent in pixels of the old scale, or left where another window of the application had put it, and kept until the caret moved, so the candidates for Chinese or Japanese input opened away from the text.
- Read-only text inputs no longer advertise or accept a set-value action through assistive technology.
- On Windows, a minimized window with a running animation, such as a spinner, no longer keeps a processor core busy. Minimized windows draw no frames, but the animation kept asking for one, and Windows delivers that request to a minimized window at once, so the requests followed each other without a wait until the window was restored.
- Wide glyphs drawn in monospaced cells with `Frame::cell_char` no longer spill into neighboring cells. When a character's advance exceeded its cells, such as East Asian ambiguous symbols in a CJK monospaced font given one cell, it was drawn from the left edge at full size and overlapped the next character. Its ink is now centered inside its cells when it fits, or scaled down to fit, keeping letters and digits on the baseline and symbols on the vertical center of their ink. Box drawing and block elements are left as they were, so frames and bars still join.

## [0.1.1] - 2026-11-29

Faster long trees, selects and text inputs, input method text for editors that draw their own text, platform font sizes, and fixes.

### Added

- `FontSystem::revision`, which changes whenever the fonts change, for caches of measurements.
- Canvases take text with `Canvas::ime`: typing, pasting and input methods such as Pinyin, read with `Ui::ime_on` and drawn with `Painter::ime`. `Painter::ime_caret` places the candidate window, so an editor that draws its own text needs no hidden text input.

### Changed

- Trees build and draw only the rows near their visible part, so a tree of 100,000 items takes about 3 ms a frame instead of 690 ms.
- Open selects and comboboxes build only the options near view, and a select or combobox without a width measures its options only when they change, so a thousand options no longer cost several milliseconds a frame.
- Multiline inputs keep their wrapped lines between frames and wrap again only the paragraphs an edit changes, so a text of 100,000 lines takes about 1 ms a frame instead of 65 ms, and about 1.5 ms per keystroke instead of 200 ms.
- Frames that lay out more than about 500 lines of text, such as a long tree or an open select with many options, keep their shaped text between frames instead of shaping it again every frame.
- A field with an error frames its control in the danger color, border and focus ring, as well as showing the message: text inputs, selects, comboboxes and pickers. `Field::error_frame(false)` keeps only the message.
- Switches, checkboxes and radios respond to the pointer: their edge or track deepens on hover, and a held switch stretches its knob.
- An empty state sets its icon in a tile and its title in a larger, medium weight, with more room before its actions.
- The default font sizes follow the platform: 13, 11, 17 and 22 on macOS, as in its own interface, and 14, 12, 18 and 24 elsewhere as before. Control and row heights are unchanged. `with_font_size` sets one size on every platform.
- `Theme::with_font_size` rounds the note, heading and title sizes to whole pixels, and keeps control and row heights for text smaller than 14 px instead of shrinking them. An application that sets text below 14 px gets the default control heights; set `control_height` and `row_height` to keep smaller ones.

### Fixed

- A multiline input no longer wraps its text one character per line in its first frame, which took time and kept memory for every character.
- Screen readers announce tree items at their real level; each item was reported one level deeper.
- Text in tinted badges and alerts meets the 4.5:1 contrast of WCAG AA in every tone; success and warning text was below 3:1 in the light theme.
- Without fontconfig, as on Windows and Android, a font set by name uses its family's regular face. A family with one file per weight, such as MiSans, loaded its bold file, or its medium one when its weights are numbered unusually, so regular text rendered heavier.

## [0.1.0] - 2026-11-28

The first release.

### Added

#### Framework

- **Immediate mode.** The interface is declared every frame, and a frame is rebuilt until it settles, so what is presented always matches the state.
- **Efficient redraws.** Nothing is drawn while idle, only changed regions are redrawn, large redraws use several threads, and a stable frame allocates no memory.
- **Windows and applications.** Window options, full screen, window icons, several windows per application, wake-ups from background threads, close confirmation and system file dialogs on macOS, Windows and Linux.
- **Offscreen rendering** for tests and screenshots through `Offscreen`.

#### Layout

- Rows, columns and stacks whose children fit their content, fill the remaining space or take a fixed size, with minimum and maximum sizes and aspect ratios.
- Alignment along and across the main axis, including baselines and even spacing; per-child alignment, layout priority and offset; separate horizontal and vertical gaps.
- Wrapping flows, adaptive and fixed-column grids with spans, layouts chosen by available width, overlays, scrolling in either direction, virtual lists and resizable panes.

#### Widgets

- **Text and display:** text, headings and titles; icons (290 built in, in 17 categories) and images; avatars and avatar groups; badges, alerts, key hints, skeletons, spinners, progress bars and empty states.
- **Inputs:** buttons in six variants and three sizes; text inputs (single-line, multi-line, password, read-only, with icons and a clear button); number inputs; checkboxes with an indeterminate state; radio buttons; switches; toggles and toggle groups; sliders and range sliders; color pickers; selects and comboboxes with single or multiple selection; calendars and date pickers for single days or ranges.
- **Navigation:** tabs in two variants, sidebar items, collapsible sections and accordions.
- **Forms:** fields with a label, description and error, and forms that align their labels.
- **Data:** tables with sorting, multiple selection and resizable columns; trees; virtual lists.
- **Overlays and menus:** popovers, dialogs, sheets, drawers, alert dialogs, dropdown menus, context menus, a menu bar, tooltips, and toasts at any of six positions.
- **Custom drawing:** canvases and custom-drawn areas.

#### Text

- Line breaking for Chinese, Japanese and Korean with punctuation rules, and by word for Thai, Lao, Khmer and Myanmar behind the `word-break` feature.
- Shaping and bidirectional layout for Arabic, Hebrew and similar scripts; kerning and ligatures for Latin, Greek and Cyrillic, with ligatures disabled in monospaced text.
- Emoji, nine font weights from thin to black, and automatic fallback to system fonts for characters the configured fonts lack. On Linux, fonts are found through fontconfig.
- Truncation, selection, the clipboard and input methods, with touch selection handles and an edit menu on phones.

#### Fonts

- `Options::font` and `Options::mono_font` add fonts by name, file, bytes or generic family ahead of the system fonts. `Options::fonts` takes a complete `FontSet`, including the language used for Han glyph forms (`cjk_language`) and additional `FontStack`s for other kinds of text.
- Text widgets choose a font kind with `.font` and a weight with `.font_weight` or `.font_thin` to `.font_black`. A `Font` draws and measures text in a `Painter` or `Frame`.
- `installed_fonts` lists the installed families, and `OutlineFonts` provides glyph outlines.

#### Input

- Mouse, wheel, and touch with inertia and long press; keyboard focus and navigation; dropped files.
- Actions with user-configurable keymaps.

#### Themes

- Light and dark themes built from design tokens, following the system appearance as it changes, including through the XDG desktop portal on Linux.
- Custom themes, five gray families (`BaseColor`), accent color, font size, radius and compact density.
- A shared control height, row height, radius and focus ring for every widget, with transitions for hover, focus, state and theme changes.

#### Accessibility

- Roles, names and states for every widget through AccessKit, and actions from assistive technology: clicking, focusing and setting values. `aria_label` and `alt` set names.
- Arrow-key navigation within radio and toggle groups, each a single Tab stop. Focus returns to the trigger when a dialog or sheet closes.

#### Internationalization

- The framework's own text comes from a `Locale`, with English, Simplified Chinese, Traditional Chinese, Japanese and Korean built in. `Locale::for_language` and `Locale::system` select one by language tag or system language, and `preferred_languages` returns the user's languages.
- Application text is translated with Fluent files behind the `i18n` feature. `Translations` installs them in the user's language, `t!` looks up messages with arguments and plural forms, `Ui::set_language` switches languages at runtime, and `Translations::check` reports missing or inconsistent messages. Messages without arguments do not allocate.

#### Custom widgets

- A canvas can take keyboard focus and keys (`focusable`, `keys`, `Ui::key_pressed_on`) and describe itself to assistive technology (`aria_role`, `aria_value`, `aria_range`, also available on any `Element`).
- `Element::with` lets widget libraries add chained settings, `Ui::tooltip` shows a tooltip that follows the pointer, and `Style::focus_ring`, `Style::item` and `Style::dimmed` provide the built-in looks.

#### Icons

- `cpui-icons`, a crate with no dependencies that supports `no_std`: 290 line icons on a 24 × 24 grid as `Shape`s (lines, circles and arcs), each with a name, search keywords and a `Category`, and, with the `std` feature, SVG output. CPUI re-exports `IconName` and `IconCategory` and draws the icons from them.

#### Images and dates

- `Bitmap::from_png` and `Bitmap::from_jpeg`, behind the `png` and `jpeg` features.
- `Date`, a calendar day without a time or time zone.

#### Rendering (`cpui-render`)

- Monospaced cell drawing for terminals and editors: `Frame::cell_char`, `cell_text`, `cell_sequence` and `cell_ligatures`, with `clusters` returning `TextCluster`s and the number of cells each needs.
- Window background images through `Wallpaper` and `Renderer::set_wallpaper`.
- Effects: `Frame::capture` to restore or blend drawn pixels, `with_fade`, `checker` for transparency backdrops, `Renderer::set_zoom`, and `draw_transparent` for icons with alpha.
- `FontSystem` loads fonts and measures text independently of any window, and can be shared between renderers.

#### Platforms

- macOS, Windows and Linux.
- Experimental iOS and Android support, including input methods and system insets, with Xcode and Gradle projects to copy for packaging.

#### Documentation

- Guides in English and Chinese, published at [cpui.io](https://cpui.io), and a runnable example for every public item.

[0.1.1]: https://github.com/DEEIX-AI/cpui/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/DEEIX-AI/cpui/releases/tag/v0.1.0
