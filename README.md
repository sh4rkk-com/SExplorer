<h1 align="center">SExplorer</h1>

<p align="center">
  <b>A 1:1 recreation of the Windows 11 File Explorer, open source and yours to change.</b>
</p>

<p align="center">
  SExplorer looks and works exactly like the File Explorer you already use, built on the fast
  Rust engine of <a href="https://github.com/mtucciarone/EdenExplorer">EdenExplorer</a>.
  Because every pixel of it is open code, you can edit it, restyle it and add your own features.
</p>

## Why

Windows does not let you change how File Explorer looks or works beyond a few settings.
SExplorer gives you the same Explorer, pixel for pixel, as a project you can open and modify:
change colours, move buttons, add commands or build something new on top of it. Nothing to
relearn, nothing to install: download the zip and run `SExplorer.exe`, no admin rights needed.

## Editions

- **SExplorer** (this repository): the faithful 1:1 recreation. A clean base to fork and
  customise yourself.
- **SExplorer+** (coming later): a custom edition with many more features on top of the
  Explorer look.
- **SExplorer Troll**: a harmless prank edition that looks exactly like the normal Explorer,
  for messing with your friends. Every time they press Refresh, one more file vanishes from
  the list and stays gone. Files are only hidden on screen, never touched on disk; restart the
  app or press Ctrl+Shift+F5 to bring them all back. Not part of this repository.

## What matches Windows 11 File Explorer

- Tabs, the back / forward / up / refresh row, breadcrumbs and search box
- The command bar: New, Cut, Copy, Paste, Rename, Share, Delete, Sort, View, See more,
  with Explorer's two-tone icons
- Context buttons: Extract all for zip files, Set as background and Rotate for images,
  Empty Recycle Bin and Restore in the Recycle Bin
- The navigation pane: Home, Gallery, pinned folders, This PC with an expandable folder tree
- Details view columns, the column header menu, grouping and the status bar
- Drag and drop with Explorer's move / copy rules, drag image and "Move to" label
- Undo (Ctrl+Z) and Redo (Ctrl+Y) for copy, move, rename and delete
- Your Windows file icons, shell context menus, progress and conflict dialogs

Layouts were measured against Windows 11 Explorer pixel by pixel.

## Running it

Download the portable zip from Releases, unzip it anywhere and double-click `SExplorer.exe`.
No install and no admin rights; settings are kept in `%LOCALAPPDATA%\SExplorer`.

## Using it as your default

`tools\SExplorer-ON.bat` makes Windows open folders (and Win+E) in SExplorer for your user
account only. `tools\SExplorer-OFF.bat` switches back to File Explorer.

## Building and customising

Install Rust, then:

```
cargo build --release
```

The Explorer look lives in `src/gui/explorer_style.rs` (sizes, colours, icons) and
`src/gui/windows/containers/explorer_chrome.rs` (toolbar, address bar, navigation pane, menus).
Start there to restyle it.

## Credits

SExplorer is based on [EdenExplorer](https://github.com/mtucciarone/EdenExplorer) by
Matthew Tucciarone, released under the MIT licence. Eden's original README is kept in
[EDEN-README.md](EDEN-README.md).

SExplorer is an independent project. It is not made by, affiliated with or endorsed by
Microsoft. Windows and File Explorer are trademarks of Microsoft Corporation.

## Licence

MIT, see [LICENSE](LICENSE).
