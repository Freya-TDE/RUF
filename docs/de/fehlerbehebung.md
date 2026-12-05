# Fehlerbehebung

## Bauen

| Meldung | Ursache | Lösung |
|---|---|---|
| `The system library gtk4 required by crate gdk4-sys was not found` | GTK-Entwicklungsdateien fehlen (Linux) | `sudo pacman -S gtk4 gtksourceview5` / `sudo apt install libgtk-4-dev libgtksourceview-5-dev` / `sudo dnf install gtk4-devel gtksourceview5-devel` |
| `package gtk4 … was not found in the pkg-config search path` | `pkg-config` fehlt oder sucht falsch | `pkg-config` installieren; ggf. `PKG_CONFIG_PATH` setzen |
| `pkg-config` findet `gtk4` nicht (Windows) | Build außerhalb der MSYS2-UCRT64-Shell | in der UCRT64-Shell bauen, `mingw-w64-ucrt-x86_64-gtk4` installieren |
| Programm startet unter Windows/macOS nicht: DLL/dylib fehlt | GTK-Laufzeit nicht mitgeliefert | mit `tools/bundle-windows.sh` bzw. `tools/bundle-macos.sh` bündeln ([Release](release.md)) |

## Laufzeit

| Meldung / Verhalten | Ursache | Lösung |
|---|---|---|
| `ruf: Vor dem ersten Widget muss eine ruf::Application erzeugt werden` | Komponente vor `Application::new()` erzeugt | `Application` als Erstes anlegen |
| `ruf: Es darf nur eine Application pro Prozess existieren` | zweite `Application` | eine Instanz pro Prozess; in Tests ein eigenes `main()` (`harness = false`) |
| `ruf: GTK could not be initialised` | Linux ohne grafische Sitzung | `xvfb-run -a …`; unter Wayland zusätzlich `GDK_BACKEND=x11` |
| Fenster erscheint nicht | `RnclWindow` wurde gedroppt | Fenster-Variable bis `exec()` am Leben halten |
| Widget wird nicht kleiner (Linux) | GTK unterschreitet nie die natürliche Größe | Text kürzen, Umbruch (`set_word_wrap`) oder größeren Platz vorsehen |
| `on_resized` meldet erst später (Linux) | GTK verteilt Größen über die Frame-Clock | nach `show()` `Application::process_events()` aufrufen |
| Callback läuft nicht | Signal gibt es für diese Art nicht | Rückgabewert von `on_…` prüfen (`false` = nicht unterstützt) |
| Callback ruft sich nicht selbst erneut auf | Re-Entranz-Schutz | gewollt: ein laufender Handler wird nicht verschachtelt aufgerufen |
| `ruf: Panik in einem Callback abgefangen: …` | Panik in einer Closure | Fehler in der Closure beheben; die Anwendung läuft weiter |
| `Gdk-CRITICAL: gdk_surface_thaw_updates: assertion …` (macOS) | Fehler in GTKs macOS-Teil beim Öffnen von Auswahllisten (auch in `gtk4-demo`) | harmlos; RUF blendet die Meldung unter macOS aus |
| Programm bekommt unter macOS keinen Fokus: Fenster grau, Menüleiste zeigt das vorige Programm, keine Tastatureingaben (macOS 27) | ohne `GtkApplication` meldet niemand das Programm vollständig bei AppKit an | RUF ruft seit 0.4.2 nach `gtk::init` `setActivationPolicy`, `finishLaunching` und `activate` auf |
| Menükürzel reagieren unter macOS nur auf Control, nicht auf ⌘ | `<Primary>` ist in GTK 4.24 auch unter macOS Control | RUF legt `Ctrl+…` seit 0.4.2 unter macOS ausdrücklich auf die Befehlstaste (`<Meta>`); Control bleibt für Terminal und Code frei |
| Fenster kommen unter Windows bei jedem Start um 39 px niedriger heraus | die Titelleiste, die GTK unter Windows selbst zeichnet, zählt zur Standardgröße; ein sichtbares Fenster übernimmt eine neue Standardgröße nicht | RUF misst sie seit 0.4.3 vor dem ersten Anzeigen und rechnet sie dazu |
| Fenster reicht unter Windows nicht bis an die Bildschirmkanten | der unsichtbare Schattenrand zählt zum Fenster; GTK lässt es samt Rand nicht breiter als den Bildschirm werden | `Widget::set_window_shadow(false)` bzw. `RnclWindow::set_shadow(false)` (seit 0.4.3) |
| Maximieren lässt sich nicht abschalten / grüner Knopf öffnet unter macOS den Vollbildmodus | GTK 4 bietet das nicht an | `set_window_maximizable(false)`, `on_maximize_requested` (seit 0.4.3); unter macOS zoomen RUF-Fenster statt Vollbild |
| `Gtk-WARNING: GtkGizmo … (slider) reported min width -2` | Fehler im Breeze-GTK-Theme von KDE (Scrollbalken) | harmlos; RUF blendet die Meldung aus |
| Taskleiste/Startmenü zeigen ein fremdes Symbol oder ordnen das Fenster nicht dem Starter zu (Linux) | Fenster-Klasse (X11 `WM_CLASS`) bzw. App-ID (Wayland) passt nicht zur `.desktop`-Datei | RUF nimmt seit 0.3.1 den Namen der ausführbaren Datei (`mein-programm` → `mein-programm.desktop`); die `.desktop`-Datei so benennen, dazu `StartupWMClass=mein-programm` |

## Tests

- **Linux ohne Bildschirm:** `xvfb-run -a cargo test`. In einer Sandbox, die `/tmp/.X11-unix`
  schützt, kann Xvfb seinen Socket nicht anlegen – Tests dann außerhalb der Sandbox starten.
- **Modale Dialoge** (`ruf::dialog`) blockieren – in automatischen Tests nicht aufrufen.
