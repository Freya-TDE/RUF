# Troubleshooting

## Building

| Message | Cause | Fix |
|---|---|---|
| `The system library gtk4 required by crate gdk4-sys was not found` | GTK development files missing (Linux) | `sudo pacman -S gtk4 gtksourceview5` / `sudo apt install libgtk-4-dev libgtksourceview-5-dev` / `sudo dnf install gtk4-devel gtksourceview5-devel` |
| `package gtk4 … was not found in the pkg-config search path` | `pkg-config` missing or searching the wrong place | install `pkg-config`; set `PKG_CONFIG_PATH` if needed |
| `pkg-config` cannot find `gtk4` (Windows) | build outside the MSYS2 UCRT64 shell | build in the UCRT64 shell, install `mingw-w64-ucrt-x86_64-gtk4` |
| program does not start on Windows/macOS: DLL/dylib missing | GTK runtime not shipped | bundle with `tools/bundle-windows.sh` / `tools/bundle-macos.sh` ([Release](release.md)) |

## Runtime

| Message / behaviour | Cause | Fix |
|---|---|---|
| `ruf: Vor dem ersten Widget muss eine ruf::Application erzeugt werden` | component created before `Application::new()` | create the `Application` first |
| `ruf: Es darf nur eine Application pro Prozess existieren` | second `Application` | one instance per process; in tests use an own `main()` (`harness = false`) |
| `ruf: GTK could not be initialised` | Linux without a graphical session | `xvfb-run -a …`; under Wayland also `GDK_BACKEND=x11` |
| window does not appear | `RnclWindow` was dropped | keep the window variable alive until `exec()` |
| widget does not get smaller (Linux) | GTK never goes below the natural size | shorten text, use wrapping (`set_word_wrap`) or allow more space |
| `on_resized` reports later (Linux) | GTK distributes sizes via its frame clock | call `Application::process_events()` after `show()` |
| callback does not run | signal not available for this kind | check the return value of `on_…` (`false` = not supported) |
| callback is not re-entered | re-entrancy protection | intended: a running handler is not called nested |
| `ruf: Panik in einem Callback abgefangen: …` | panic inside a closure | fix the closure; the application keeps running |
| `Gdk-CRITICAL: gdk_surface_thaw_updates: assertion …` (macOS) | bug in GTK's macOS backend when opening drop-down lists (also in `gtk4-demo`) | harmless; RUF hides the message on macOS |
| The program gets no focus on macOS: windows grey, the menu bar shows the previous program, no keyboard input (macOS 27) | without `GtkApplication` nobody registers the program fully with AppKit | since 0.4.2 RUF calls `setActivationPolicy`, `finishLaunching` and `activate` after `gtk::init` |
| Menu shortcuts react only to Control on macOS, not to ⌘ | in GTK 4.24 `<Primary>` is Control on macOS too | since 0.4.2 RUF maps `Ctrl+…` explicitly to the Command key (`<Meta>`) on macOS; Control stays free for terminal and code |
| Windows come up 39 px lower at every start on Windows | the title bar GTK draws itself on Windows counts towards the default size; a visible window does not take a new default size | since 0.4.3 RUF measures it before the window is first shown and adds it |
| A window does not reach the screen edges on Windows | the invisible shadow border is part of the window; GTK does not let it plus border grow wider than the screen | `Widget::set_window_shadow(false)` or `RnclWindow::set_shadow(false)` (since 0.4.3) |
| Maximizing cannot be turned off / the green button opens full screen on macOS | GTK 4 offers no such option | `set_window_maximizable(false)`, `on_maximize_requested` (since 0.4.3); on macOS RUF windows zoom instead of going full screen |
| `Gtk-WARNING: GtkGizmo … (slider) reported min width -2` | bug in KDE's Breeze GTK theme (scroll bars) | harmless; RUF hides the message |
| task bar/start menu show a foreign icon or do not match the window to its launcher (Linux) | window class (X11 `WM_CLASS`) or app id (Wayland) does not match the `.desktop` file | since 0.3.1 RUF uses the executable's name (`my-program` → `my-program.desktop`); name the `.desktop` file accordingly and add `StartupWMClass=my-program` |

## Tests

- **Linux without a display:** `xvfb-run -a cargo test`. Inside a sandbox that protects
  `/tmp/.X11-unix`, Xvfb cannot create its socket – run the tests outside the sandbox.
- **Modal dialogs** (`ruf::dialog`) block – don't call them in automated tests.
