# CraftShots

Gathers the screenshots of all your Minecraft instances in a single folder,
without mods and without having to tell it where each instance is, and shows
them to you in a gallery.

It is for Windows. To get the program, build it as told in [Code](#code).

## How to use it

1. Open `craftshots.exe` (it is a single file; put it wherever you like).
2. The first time it shows the instances it found and asks you which folder to
   gather the screenshots in. Press **Gather screenshots**.
3. Done. An icon stays in the system tray (next to the clock) and every new
   screenshot shows up in that folder about a second later.

Click the icon to open the window. Right-click it to open the screenshots folder or quit.

## The window

It opens maximized; F11 switches to fullscreen. Its tabs are:

- **Gallery**: every screenshot in the library folder, by month and newest
  first. One click opens the viewer. Pointing at one shows when it was taken
  and the instance it came from; the **Instance** list above the grid leaves
  only the screenshots of one of them (see below).
- **Players**: everyone who appears in them, with a search box (see below).
  Only if you turn on finding players.
- **Instances**: the ones it found, grouped by launcher, with a switch to stop
  collecting from any of them.
- **Import**: for screenshots you kept by hand in another folder.
- **Settings**: screenshots folder, starting with Windows and how they are saved.

In the viewer:

| Action | How |
| --- | --- |
| Go to another screenshot | ← and →, or the arrows on the sides |
| Zoom in and out | mouse wheel or the buttons; double-click to see it at its real size |
| Move the image | drag it, when zoomed in |
| Delete | Del or the **Delete** button |
| Undo a deletion | Ctrl+Z or **Undo** in the note |
| Copy the image | Ctrl+C |
| Copy the path of the file | the link button |
| Show or hide the boxes over the names | the eye button |
| Fullscreen | F11 |
| Back to the gallery | Esc |

### The instance of a screenshot

CraftShots remembers where it collected every screenshot from, so it can tell
the instance of each one: the one whose `screenshots` folder it was in. If that
instance no longer exists, it goes by the name of its folder in the launcher
(`…\instances\<name>\…`, `profiles` or `modpacks`), which is all that is left
of it. Screenshots it did not collect itself (imported by hand, or put in the
library folder by you) have no instance: nothing is shown for them, and the
list has an **Unknown instance** entry to see only those. The list appears when
the screenshots come from more than one place, and the viewer goes through the
ones it leaves.

Deleting sends the screenshot to the Windows recycle bin. It only removes the
copy in the library folder: the original stays in its instance, unless you use
“Move instead of copy”, because then there is no other one.

## Players

This part is optional and comes turned off, because it is extra work for the
computer that gathering the screenshots does not need. Turn on **Find players**
the first time you open the app or later in Settings, and the tab shows up.
While it is off no screenshot is read. If you turn it off and on again, it
carries on where it left off.

Nobody has to be added: the app reads the names floating above the heads in all
your screenshots and lists every player it finds, even those who show up only
once, with the most frequent ones first. The search box finds any of them by
name, and the page of each one has all their screenshots.

It reads the names with the game's own font, so it works with Minecraft's normal
font and not with packs that change it. Every screenshot is looked at twice, by
its brightest colour and by its darkest one: white names stand out over grass,
sky or anything of a strong colour in the second, coloured ones in the first.
Where many players are together, their names one above another are told apart
from the lines of a list by the box the game draws behind each.

A name partly covered by something is joined to whoever was around at that
time. The game's own logs help with that: whoever wrote, joined or left while
you were playing is known by name, so a piece of their name, or their name with
a letter read wrong, is still theirs. What the game writes on the screen itself
(the chat, the scoreboard, a minimap) is not taken for a player.

Each name is kept with the place where it was read and how large it is. In the
viewer, a faint white box over every one of them shows what made the screenshot
count as someone's; every few seconds a glint crosses them from left to right,
and the eye button in the bar hides them. Pointing at a box says whose name it
is and clicking it opens the page of that player, like the names over the bottom
edge do; pointing at one of those names lights up its box. When only
part of a name could be read, the box still covers the whole of it, going by how
wide the letters of the game's font are.

If something is wrong: **Hide player** takes off the list a name that was not a
player (a sign, a pet), and in the viewer, opened from a player, **… isn't
here** takes that screenshot out of theirs. In the viewer, the names over the
bottom edge are the players in that screenshot; click one to see all of theirs.

Limits: a name that is always partly covered, of someone the logs never tell
about, is not listed, because there is no telling who it is; names seen through
a wall are too faint to read over some colours, and the game never draws your
own name, so you are not in the list. Each screenshot is read once, in a
fraction of a second on an ordinary computer; with many of them the first time
still takes a minute or two. It
runs in the background, with low priority and only while the window is open,
and it carries on where it left off. No screenshot leaves your computer.

An earlier version also recognized players by their skin. It was set aside, and
its code is still in the history of the repository.

## How it finds the instances

- **Known launchers**: the global `.minecraft` folder (and the profiles with a
  folder of their own), Prism Launcher, MultiMC, PolyMC, Modrinth App,
  CurseForge, Lunar Client, ATLauncher, GDLauncher, Technic, FTB App and
  Minecraft Bedrock. New instances show up on their own.
- **Running game**: every few seconds it checks whether a Minecraft Java is open
  and works out its folder (`--gameDir`, the `natives` folder or the working
  directory). That way it detects instances of launchers it does not know or
  that are on another drive: just open the game once with the app running.
- **By hand**: **Add by hand…**, in Instances, for whatever the two above miss.

## Screenshots you kept by hand in another folder

If you used to copy screenshots to a folder of your own, the **Import** tab
brings them into the library folder in one go:

1. You choose the folder (its subfolders count too).
2. The app checks it without copying anything and tells you how many
   screenshots are new and how many you already have. It compares the content of
   the images, so it recognizes a repeated screenshot even if you renamed it.
3. When you confirm, it copies only the missing ones.

Your folder is left alone: when it finishes, everything in it is in the library
folder and you can delete it yourself. If a new screenshot has the same name as
a different one that was already there, the name of your folder is added to it.

## What it does with the files

- It **copies** the screenshots; the originals stay in their instance. On the
  same drive it uses hard links, which take no extra space. If the library
  folder is in OneDrive it makes real copies (and OneDrive will upload them).
- It keeps Minecraft's name (`2026-12-09_14.32.05.png`). If two instances have a
  screenshot with the same name, the second one gets the name of its instance
  added. Bedrock screenshots are named by their date.
- It remembers what it already collected: if you delete a screenshot, from the
  viewer or from the folder, it is not copied again.
- Options: move instead of copy, always add the name of the instance, start with
  Windows.

Everything it keeps is in `%APPDATA%\CraftShots`: the settings
(`settings.json`), the list of collected files (`imported.json`), the names read
in your screenshots and what you corrected (`names.json`) and a log
(`activity.log`). To uninstall: turn off “Start with Windows”, quit from the
tray and delete the `.exe` and that folder.

The versions that also recognized skins keep their own album (`players.json` and
the `skins` folder). This one leaves it alone and only takes from it, the first
time, the players you had hidden and the screenshots you had taken out.

## Code

- `core/`: all the logic, without an interface (finding folders, watching, copying).
- `players/`: recognizing names in the screenshots. Uses nothing from Windows.
- `app/`: the program. A background process with the tray icon and, only while it
  is open, the window (egui, in `app/src/window/`) as a separate process.

You need [Rust](https://rustup.rs) 1.95 or later. This leaves the program in
`target\release\craftshots.exe`:

```powershell
cargo build --release -p craftshots
```

And these are the tests:

```powershell
cargo test --workspace
powershell -ExecutionPolicy Bypass -File tools\e2e-test.ps1 -Exe target\release\craftshots.exe
```

The last line is an end-to-end test with made-up launchers in a temporary
folder; it does not touch your instances, your settings or your Windows startup.
It refuses to start with a Minecraft open. If CraftShots is open, it skips the
part that imitates a running game, because the real app would detect it too.

Two read-only modes, which copy nothing: `craftshots.exe --diagnose` writes which
folders it sees on this computer, and `craftshots.exe --check <folder>` how many
screenshots of that folder are missing from the library folder.

It builds with Rust `windows-gnu` (no Visual Studio needed). Embedding the icon
needs `windres` in the `PATH` (it comes with MinGW or Strawberry Perl).

Bug reports and pull requests are welcome. Please leave the names of real
players, and screenshots where they can be read, out of tests and reports.

## License

[MIT](LICENSE). The libraries it uses have their own licenses.

CraftShots is not an official Minecraft product, and it is not approved by or
associated with Mojang or Microsoft. The font and the rest of the game's files
are not in this repository: they are read from the game installed on your computer.
