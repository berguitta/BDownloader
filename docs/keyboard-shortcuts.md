# Keyboard shortcuts

BDownloader can be used without the mouse. Press **Ctrl+K** to open the
**command palette**: type a few letters of what you want ("pause", "theme",
"settings"), pick it with the arrows and press Enter. The palette shows the
shortcut of each command, so it doubles as a cheat sheet. It is also behind
the keyboard button of the title bar.

Shortcuts work whenever no dialog or menu is open and the cursor is not in a
text field. In a text field, keys keep their usual meaning (Ctrl+C copies the
text, Delete deletes a character); press **Esc** to leave the field and give
the keyboard back to the list.

Key names follow the interface language in the palette and in the menus
(for example "Strg" and "Entf" in German).

## Everywhere

| Keys | Command |
|---|---|
| Ctrl+K or Ctrl+Shift+P | Command palette |
| Ctrl+N | Add links (dialog) |
| Ctrl+V | Add the links found in the clipboard |
| Ctrl+R | Start all |
| Ctrl+P | Pause all |
| Ctrl+L | Speed limit box |
| Ctrl+T | Switch between the light and dark themes |
| Ctrl+M | Mini mode |
| F1 | Help and documentation |
| Ctrl+1 … Ctrl+5 | Downloads, Link grabber, Accounts, Extraction, Settings |
| Ctrl+, | Settings |

On an AZERTY keyboard, Ctrl+& é " ' ( (the digit keys without Shift) switch
pages too.

## Downloads list

| Keys | Command |
|---|---|
| ↑ ↓ | Select the previous or next download |
| Home, End | Select the first or last download |
| Space | Pause or resume the selected download |
| Enter | Open the file when it is finished, else start or pause it (like a double-click) |
| Del | Remove from the list (the files stay on disk) |
| F2 | Rename |
| Ctrl+C | Copy the link |
| Ctrl+E | Open the folder |
| Ctrl+↑, Ctrl+↓ | Move up or down in the queue |
| Ctrl+Home, Ctrl+End | Move to the top or bottom of the queue |
| Ctrl+F | Filter by name or hoster |

Deleting the files of a download stays in its right-click menu on purpose: no
single key deletes files. The menu shows the shortcut of each entry.

## Dialogs, menus and the palette

| Keys | Where | Command |
|---|---|---|
| Esc | Add links, rename, palette, context menu, speed limit box | Close it |
| Ctrl+Enter | Add links | Add the links (Enter starts a new line) |
| Enter | Rename, speed limit of a file | Confirm |
| ↑ ↓, Page Up, Page Down, Enter | Palette | Choose and run a command |
| ↑ ↓ ← →, Home, End, Enter | Context menu | Move, open a submenu, choose |

## For contributors

- The bindings are `KeyBinding` elements of the `shortcuts` scope in
  `crates/bd-app/ui/app.slint`, one per line. Each calls
  `run-command("<id>")`.
- `crates/bd-app/src/commands.rs` holds the command table (id, label,
  shortcuts, palette section), the palette search and the commands that run
  in Rust. Its tests fail when the table and `app.slint` disagree, when a key
  is used twice, or when a command has no handler.
- To add a shortcut: add the `KeyBinding` line, add or update the entry in
  `commands()`, handle the id in `run-command` (window-only commands) or in
  `commands::run`, translate any new text (see
  [translations.md](translations.md)), and list it on this page.
- Slint matches the character a key produces (logical keys), so a shortcut
  on a digit or punctuation key may need an extra binding for other keyboard
  layouts, as done for AZERTY.
- Check a change without a window: `BD_SNAPSHOT_KEYS` presses keys in a
  headless screenshot, see [building.md](building.md#headless-screenshots).
