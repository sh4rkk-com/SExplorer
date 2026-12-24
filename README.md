<h1 align="center">SExplorer</h1>

> [!WARNING]
> **SExplorer is vibecoded and not properly tested yet.** Please don't use it to handle important files: copying, moving or deleting with it could lead to data loss. Keep backups and use it at your own risk.

<p align="center">
  <b>A 1:1 recreation of the Windows 11 File Explorer in Rust, open source and yours to change.</b>
</p>

<p align="center">
  SExplorer looks and works like the File Explorer you already use. It is a fork of
  <a href="https://github.com/mtucciarone/EdenExplorer">EdenExplorer</a> and runs on its fast Rust engine.
  Because every pixel of it is open code, you can edit it, restyle it and add your own features.
</p>

## Side by side

Windows 11 File Explorer on the left, SExplorer on the right, same window size and folder.

![Home, dark theme](docs/screenshots/compare-home-dark.png)
![A folder in Details view, dark theme](docs/screenshots/compare-folder-dark.png)
![This PC, dark theme](docs/screenshots/compare-thispc-dark.png)
![A folder, light theme](docs/screenshots/compare-folder-light.png)
![Home, light theme](docs/screenshots/compare-home-light.png)

Compact view changes the whole window, the navigation pane included, the same way it does in Explorer:

![A folder with Compact view on](docs/screenshots/compare-folder-compact.png)

## Why

Windows does not let you change how File Explorer looks or works beyond a few settings.
SExplorer gives you the same Explorer, pixel for pixel, as a project you can open and modify:
change colours, move buttons, add commands or build something new on top of it. Nothing to
relearn, nothing to install: download the zip and run `SExplorer.exe`, no admin rights needed.

## Linux

SExplorer also runs on Linux (X11, and Wayland through XWayland). Build and install it for
your own user, no root needed:

```sh
tools/install-linux.sh
```

That puts `sexplorer` in `~/.local/bin` and adds **SExplorer** and **Everything** to the
application menu. It does not replace your default file manager; `sexplorer --make-default`
does, and `sexplorer --undo-default` puts the old one back. `tools/install-linux.sh --remove`
uninstalls it.

- **Address bar**: type a path, `~`, `$HOME/...` or a file to open it. Anything that is a
  command runs in a terminal in the folder you are looking at, for example `git status` or
  `ffmpeg -i input.png output.jpg`. Aliases and programs your shell adds to `PATH` work too.
- **Everything** (in the navigation pane, or Ctrl+Shift+F): finds any file or folder on every
  mounted drive as you type. It understands `*.txt`, `a|b`, `!word`, `"exact words"`,
  `ext:jpg;png`, `size:>1gb`, `dm:today`, `folder:`, `regex:` and more. The index stays on your
  computer, in `~/.cache/sexplorer`, readable only by you. `sexplorer --everything [text]` and
  the application menu open it in a window of its own.
- **Network** lists connected shares and computers that announce themselves. An address such as
  `smb://server/share` or `sftp://host` in the address bar connects to it (this needs GVfs).
- **Copying** works with other programs both ways, including Nemo, Nautilus and Dolphin.
- Deleted files go to the normal desktop trash.

The entries that Windows programs add to the right-click menu do not exist here.

## Editions

- **SExplorer** (this repository): the faithful 1:1 recreation. A clean base to fork and
  customise yourself.
- **SExplorer+** (coming later): a custom edition with many more features on top of the
  Explorer look.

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
- Right-click entries added by your apps (Blip, WinRAR, VS Code, PowerToys and so on), and the
  classic menu under "Show more options"
- Compact view, following the Windows setting
- Your Windows file icons, progress and conflict dialogs

Layouts were measured against Windows 11 Explorer pixel by pixel.

What is still different is listed in [What is missing for a perfect 1:1](#what-is-missing-for-a-perfect-11).

## More than Explorer

- **Settings** at the bottom of the navigation pane, or Ctrl+comma: theme, shortcuts, updates
  and more
- **Always show the full path in the address bar**, a setting: the real path in place of
  breadcrumbs, with every folder in it a link
- Ctrl+Shift+T reopens a closed tab, Ctrl+Shift+D duplicates one, Ctrl+1 to Ctrl+9 go to one
- F12 opens a terminal in the folder, Ctrl+H shows or hides hidden files, Ctrl+Shift+S splits
  the tab in two
- **Go to anything** (Ctrl+Shift+P): type a few letters of a folder, an open tab or a command
- **Rename several items at once**: select them and press F2. Numbers, dates, find and replace
  and letter case, with the new names shown first; one Ctrl+Z takes it all back
- On Linux, copies never leave half a file behind: a cancelled or failed one is cleaned up

## What is missing for a perfect 1:1

The goal is that nobody could tell the two apart, except that SExplorer is faster. This is what
still gives it away, most noticeable first. Tick a box when it is done.

**You would notice in the first minutes**

- [x] Drag a box over empty space to select several files
- [x] Shift+Delete to delete for good
- [x] Number order in names: `file2` before `file10`
- [x] Click a selected file's name once more to rename it
- [x] Ctrl + mouse wheel to change the icon size
- [x] The Share button
- [x] The Details pane
- [x] The info box when the pointer rests on a file: type, size, date
- [x] Right-click on a tab: Close other tabs, Close tabs to the right, Duplicate tab
- [x] Drag a tab out into its own window, or into another window

**Home, Gallery and the navigation pane**

- [ ] Favorites and Shared lists, the Activity column and the Filter button on Home
- [ ] A real Gallery: all photos by date (today it opens the Pictures folder)
- [ ] Network inside SExplorer, with its folder tree (done on Linux; on Windows it opens
  File Explorer)
- [ ] Phones, cameras and Control Panel inside SExplorer (today they open File Explorer)
- [ ] Libraries, Linux and "Show all folders" in the navigation pane

**Files and folders**

- [ ] OneDrive: the cloud and tick icons and the Status column
- [x] Rename several selected files at once
- [ ] Every column Windows has (Dimensions, Length, Artists and so on)
- [ ] The filter arrow on each column header
- [ ] View > Show: Navigation pane, Item check boxes and File name extensions
- [ ] Working previews: play a video, scroll a PDF, view Office files (today it shows a picture of
      the first page or frame)
- [ ] Drag with the right mouse button, with its "Copy here / Move here" menu
- [ ] Map network drive and the other rarer commands in See more

**Search**

- [ ] Search inside files, not only their names
- [ ] Windows' search index, filters such as `kind:` and `date:`, and Search options
- [ ] Search from This PC across every drive, and from Home

**Around the app**

- [ ] The window in your Windows language (its buttons and menus are English only)
- [ ] Windows' high contrast themes
- [ ] Tested with Narrator, touch and pen
- [ ] Pinned and recent folders when you right-click the taskbar icon
- [ ] "Show in folder" in other apps opens SExplorer (it opens File Explorer)

**What Windows does not allow**

- The Open and Save windows inside other apps belong to Windows and stay as they are.
- The desktop and the taskbar are also part of File Explorer. SExplorer replaces its windows, so
  File Explorer keeps running behind it.
- The Recycle Bin on the desktop opens in File Explorer.

## Get it (portable, no admin rights)

1. Download `SExplorer-v1.0.0-portable.zip` from [Releases](../../releases).
2. Unzip it somewhere it can stay, for example `Documents\SExplorer`.
3. Double-click `SExplorer.exe`.

There is nothing to install. Windows may say "Windows protected your PC" the first time, because
this is a new app: choose **More info**, then **Run anyway**.

Settings are kept in `%LOCALAPPDATA%\SExplorer`. Like File Explorer, SExplorer stays in memory
after you close its window, so the next one opens instantly. `SExplorer.exe --quit` ends it.

## Replace File Explorer with it

None of this needs admin rights. It changes only your own Windows user and you can undo it.

| What you want | What to do |
| --- | --- |
| **Folders and drives open in SExplorer** | Double-click `Make SExplorer my default.bat` in the unzipped folder |
| **Win+E opens a new SExplorer window, every time** | The same file does this too. It also turns off Windows' own Win+E |
| **Ready right after you sign in** | The same file does this too |
| **The taskbar icon** | Open SExplorer, right-click its taskbar icon, **Pin to taskbar**. Then right-click the old File Explorer icon, **Unpin from taskbar** |
| **Go back to File Explorer** | Double-click `Go back to File Explorer.bat` |

Moving or deleting the SExplorer folder? Run `Go back to File Explorer.bat` first, and the other
one again from the new place.

The same two switches as commands: `SExplorer.exe --make-default` and `SExplorer.exe --undo-default`.

### What about the Open and Save windows inside apps?

Those stay the Windows ones. Apps load them from Windows itself, and it has no setting to swap them.

### And folders that other apps open in File Explorer?

They stay in File Explorer. SExplorer never closes or replaces a File Explorer window.

## Building and customising

Install Rust, then:

```
cargo build --release
```

`tools\SExplorer-ON.bat` and `tools\SExplorer-OFF.bat` make your own build the default and undo it.
`tools\Package-Release.ps1` builds the portable zip.

The Explorer look lives in `src/gui/explorer_style.rs` (sizes, colours, icons) and
`src/gui/windows/containers/explorer_chrome.rs` (toolbar, address bar, navigation pane, menus).
Start there to restyle it.

## Credits

SExplorer is a fork of [EdenExplorer](https://github.com/mtucciarone/EdenExplorer) by
Matthew Tucciarone, released under the MIT licence. Eden's original README is kept in
[EDEN-README.md](EDEN-README.md).

SExplorer is an independent project. It is not made by, affiliated with or endorsed by
Microsoft. Windows and File Explorer are trademarks of Microsoft Corporation.

## Licence

MIT, see [LICENSE](LICENSE).
