# Graphite in the real app

What the window (`locallm-app`, package `llm-panel-qt`) looks like with Graphite in it, next to the design's pictures, and the scenarios
that took the pictures. Everything here ran on a private headless display with a fake HOME and demo
chats; nothing touches the desktop, the real `~/local-llm` or the model server.

| What | Where |
|---|---|
| Design on the left, Qt on the right | `compare/chat.png`, `empty.png`, `narrow.png`, `notices.png`, `error.png`, `streaming.png` |
| Every state the app has, on one sheet | `compare/states.png` |
| The app's own screenshots | `shots/*.png` |
| The scenarios | `states.txt`, `twin.txt`, `sizes.txt`, `zoom.txt`, `pointer.txt` |
| The runner and the driver | `run.sh`, `drive.py` (the foundation's `qt/kit/drive.py` with two additions) |
| The bar | `suite.sh`: the workspace builds with 0 warnings, the whole suite passes under a fake HOME (in the worktree; the tests' sockets go to a short folder of their own in `/tmp`, removed after: a socket's path may be 107 bytes at most) |

The pictures in `shots/`:

- `01`–`15`: the app's states at 1440 × 900 with the foundation's demo chats (`states.txt`): a new
  chat, a long chat, streaming, a finished reply, stopped, an artifact being written, artifact rows,
  each kind of artifact open (page, app, diagram, document, picture), an artifact's code, maximised
  at 1920 × 1080, and 1000 × 700 without and with the pane;
- `t01`–`t07`: the design's own conversation as chats (`twin.txt`), in a window 2 px larger than the
  design's pictures so that its 1 px edge can be cut off and the two line up pixel for pixel;
- `s01`–`s05`: narrow windows down to the smallest, 760 × 520 (`sizes.txt`);
- `z…`: the four text sizes, 0.9 to 1.25 (`zoom.txt`).

`pointer.txt` drives a real pointer and keyboard: what lights up under the pointer, a click on every
control that is wired, the shortcuts, typing, Enter, Esc, Tab, selecting text, the wheel, the scroll
bar, maximise, restore, and resizing by the window's edge. Its pictures stay in `target/qt-test/shots`.

## Running it again

From the repository's root. `T` is the test folder; it is in `target/`, so git ignores it, and it is
on disk (`/tmp` is RAM).

```sh
cargo build --release -p llm-panel-qt
T=$PWD/target/qt-test
mkdir -p $T/home $T/run $T/logs && chmod 700 $T/run

# the private display (qt/kit/up.sh says what it needs); it writes $T/session.env
env -i PATH=/usr/bin:/bin T=$T HOME=$T/home XDG_RUNTIME_DIR=$T/run LANG=C.UTF-8 MON=1920x1080 \
  setsid dbus-run-session -- sh qt/kit/up.sh &

# demo chats, then the design's own conversation, into the fake HOME only
LLM_PANEL_QT_DEMO=1 HOME=$T/home target/release/locallm-app --demo-data
python3 design/src/qt_twin.py $T/home

# the pictures, then the sheets
for s in states twin sizes zoom; do SHOTS=$PWD/design/qt/shots design/qt/run.sh design/qt/$s.txt $s; done
design/qt/run.sh design/qt/pointer.txt pointer
python3 design/src/qt_compare.py

# the bar (a few minutes)
design/qt/suite.sh
```

Each run's log is `target/qt-test/logs/<name>.log`; a QML warning shows there as a line with
`.qml:`. Stop the display with `kill $MUTTER_PID` (the number is in `$T/session.env`), then stop
what the session leaves behind, each by its pid: its `dbus-daemon`, `gvfsd` and `gvfsd-fuse` (the
processes whose `XDG_RUNTIME_DIR` is `$T/run`).

## The Running list's gallery

The Running list isn't in the window yet, so its pieces have a gallery of their own,
`design/system/RunningGallery.qml`, and a script that drives it and takes its pictures
(`design/system/running.png`, `running-states.png`; the quit prompt is `system/quit.png`):

```sh
python3 design/src/qt_running.py             # no screen at all: Qt's offscreen platform
python3 design/src/qt_running.py --display   # on the private display above, inside the GPU wall
```

Use `--display` for the pictures that go into git. With no screen Qt draws in software, and that
renderer doesn't clip an icon to a list's edge: the icons of a row scrolled out of the popover show
through under it. On the display Qt draws with OpenGL (in software, llvmpipe), as the app does. The
script sets text up as `qt/cpp/app.cpp` does, so both draw it the same way. It needs the display
running (`$T/session.env`) but not the app, the fake HOME's chats or the model server.

Two runs give the same pictures byte for byte (the script holds the spinners at one angle), so a
run that changes nothing leaves the tree clean. The gallery window is 1680 × 1090 and no taller:
the display's window manager maximizes a window that nearly fills its 1920 × 1200 monitor.

## The agent's settings' gallery

The coding agent's settings (the Limits tab of Settings › Code agent) aren't in the window either.
Their gallery is `design/system/SettingsGallery.qml`: the tab at 704 wide and at 520, both on the
stand-in `AgentSettingsStandIn`. Its script presses and types as a person would and takes
`design/system/settings.png`, `settings-states.png` and `settings-tab.png`:

```sh
python3 design/src/qt_settings.py             # no screen at all
python3 design/src/qt_settings.py --display   # on the private display above, inside the GPU wall
```

`design/src/qt_bench.py` holds what a gallery script needs (loading a gallery with the app's QML
and fonts, finding items, the pointer and keyboard, checks, crops and their stacked picture, the
two ways to run), so a new gallery's script is only its checks. It also asks Qt for eight bits a
colour channel. A Wayland window without decorations asks for no depth, and Mesa then gives it a
16-bit surface, which moves every colour a little (the background came out `#101010` where the
token is `#111214`). `qt_running.py` is older than `qt_bench.py` and still has its own copy of
this code, with the same request for eight bits; it can move onto `qt_bench.py` when it next
changes.

## What the driver adds

`drive.py` runs the foundation's `qt/kit/drive.py` unchanged after two additions:

- keys `b`, `k`, `n`, `2` and `backslash`, for the shortcuts;
- `find KEY TEXT[:N]`: asks the app where the Nth button named TEXT is (its text or its tooltip; the
  app's step is `rect:TEXT[:N]`), so that `click %KEY` and `move %KEY` find a button by name instead
  of by a point that moves with the layout.

## Three things about the kit worth knowing

- **The first key of a session is lost.** The virtual keyboard's first key press never arrives
  (typing i, h, a gives "ha"). Send a key that does nothing first.
- **Put a `mark` after every `app shot:`** before the pointer moves on. `app` steps are sent without
  waiting, so the picture can be taken after the next `move`.
- **The test overlay took the hover.** `TestSteps` fills the window, and its `HoverHandler` (the
  `hover` step's) made it the item under the pointer, so nothing beside it saw hover in a test run
  (a normal run was never affected). The handler now sits on the window's content item. The
  foundation's own `TestSteps.qml` has the same overlay.
