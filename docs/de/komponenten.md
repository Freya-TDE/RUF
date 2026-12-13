# Komponenten-Referenz

Alle Komponenten implementieren `ruf::Component` und besitzen damit:

| Methode | Beschreibung |
|---|---|
| `set_position(x, y)` / `position()` | Position relativ zum Elternteil |
| `set_size(w, h)` / `size()` | Größe in Pixeln |
| `set_geometry(x, y, w, h)` / `geometry()` | beides zusammen |
| `set_anchors(a)` | Verankerung an den Kanten des Elternteils (wie Delphis `Anchors`), siehe unten |
| `show()` / `hide()` / `is_visible()` | Sichtbarkeit |
| `set_enabled(b)` / `is_enabled()` | Bedienbarkeit |
| `set_tool_tip(text)` | Hinweistext |
| `set_style_sheet(css)` | Gestaltung per CSS-Teilmenge, z. B. `"color: red; font-weight: bold;"` – siehe [Gestaltung](#gestaltung) |
| `set_name(n)` / `name()` | eindeutiger Bezeichner (`objectName`) |
| `widget()` | das zugrunde liegende `ruf::Widget` |
| `properties()` / `property(n)` / `set_property(n, v)` | Eigenschaftsmodell |

**Basis-Eigenschaften** (jede Komponente): `name`, `x`, `y`, `width`, `height`,
`visible`, `enabled`, `tool_tip`, `style_sheet`.

**Eigenschaftstypen:** Bool, Int, Text und Liste (`PropertyValue::TextList`, z. B. für
Einträge und Seitentitel).

| Kategorie | Komponenten |
|---|---|
| Container | `RnclWindow`, `RnclPanel`, `RnclGroupBox`, `RnclTabView`, `RnclScrollView`, `RnclSplitter` |
| Standard | `RnclButton`, `RnclLabel` |
| Input | `RnclTextField`, `RnclTextArea`, `RnclCheckBox`, `RnclRadioButton`, `RnclComboBox`, `RnclListBox`, `RnclSpinBox`, `RnclSlider` |
| Display | `RnclProgressBar`, `RnclImageBox`, `RnclImageScrollBox` |

Jede Komponente hat zwei Konstruktoren: `new(&eltern, …)` und
`with_parent(Option<&Widget>, …)` (für Registry-Fabriken und zusammengesetzte Komponenten).

**Anchors (Verankerung):** Statt in `on_resized` alles neu zu rechnen, hängt man
Komponenten an Kanten des Elternteils. Ändert sich dessen Größe, behalten sie den
Abstand zu diesen Kanten: links und rechts verankert wächst die Breite mit, nur rechts
verankert wandert die Komponente mit dem rechten Rand, ohne linke und rechte Kante
bleibt sie mittig. Bezug ist die Lage beim Setzen (bzw. beim nächsten `set_geometry`),
das Elternteil sollte dann schon seine Größe haben. Verschachtelte Container geben die
Änderung an ihre Kinder weiter.

```rust
window.set_size(600, 400);
let memo = RnclTextArea::new(&window);
memo.set_geometry(16, 16, 568, 320);
memo.set_anchors(Anchors::ALL);            // wächst in Breite und Höhe
let ok = RnclButton::new(&window, "OK");
ok.set_geometry(474, 352, 110, 32);
ok.set_anchors(Anchors::BOTTOM_RIGHT);     // bleibt unten rechts
```

Vorgaben: `TOP_LEFT` (Standard), `ALL`, `TOP_STRETCH`, `BOTTOM_STRETCH`, `TOP_RIGHT`,
`BOTTOM_RIGHT`, `BOTTOM_LEFT` oder frei `Anchors::new(links, oben, rechts, unten)`.

---

## `RnclWindow` – Fenster

Nativ: GTK `GtkWindow` · Container · Kategorie *Container*

```rust
let window = RnclWindow::new("Titel");   // Standardgröße 640×480, noch unsichtbar
window.set_size(400, 300);
window.show();
window.close();                          // letztes Fenster zu → exec() endet

window.on_resized(|w, h| println!("{w}×{h}"));          // Kinder neu anordnen
window.add_shortcut("Ctrl+S", || println!("Speichern"));
window.add_shortcut("Ctrl+,", || println!("Einstellungen")); // auch Satzzeichen
window.on_close_requested(|| {                           // false = offen lassen
    ruf::dialog::confirm(None, "Beenden", "Wirklich schließen?")
});

// Menüleiste; Auswahl per Maus oder Kürzel meldet on_menu mit der Kennung.
// Kürzel gelten im ganzen Fenster und gehen dem fokussierten Widget vor
// (Strg+Enter in einem Textfeld löst den Eintrag aus, keinen Zeilenumbruch).
window.set_menu_bar(vec![(
    "Datei".into(),
    Menu::new().item("file.open", "Öffnen …", Some("Ctrl+O")).separator()
               .item("file.quit", "Beenden", Some("Ctrl+Q")),
)]);
window.on_menu(|id| println!("Menü {id}"));
// Mehrere Fenster: die Kürzel des Hauptmenüs gelten auch hier (eigene gehen vor).
other_window.inherit_menu_shortcuts(&window);
label.widget().popup_menu(&Menu::new().item("copy", "Kopieren", None), 10, 10); // Kontextmenü

// Bildschirmposition (Fensteranordnung speichern/wiederherstellen).
window.set_screen_position(100, 80);     // vor show() vorgemerkt; false unter Wayland
let pos = window.screen_position();      // Some(Point) solange angezeigt

// Fenster bündig anordnen (seit 0.4.3): sichtbares Rechteck samt Titelleiste,
// ohne unsichtbaren Schatten; Arbeitsfläche ohne Taskleiste/Dock.
let frame = window.frame();              // Some(Rect) solange angezeigt
window.set_frame(Rect::new(0, 0, 1920, 240));
let area = window.work_area();           // Bildschirm, auf dem das Fenster liegt
window.set_maximizable(false);           // Werkzeugfenster: nur von Hand vergrößern
window.on_maximize_requested(|| {        // eigene Anordnung statt Maximieren
    anordnen();
    true                                 // true = erledigt, das Fenster bleibt normal
});
window.set_shadow(false);                // Windows: ohne unsichtbaren Schattenrand

// Startbildschirm: ohne Rahmen, mittig auf dem Hauptbildschirm.
window.widget().set_window_decorated(false);
if let Some(screen) = Application::screen_rect() { /* zentrieren */ }

// Programmsymbol aller Fenster (Titelleiste, Taskleiste, Alt+Tab) aus PNGs.
Application::set_icon("meine-app", &[(32, include_bytes!("icon-32.png")), (256, …)]);
```

`Application::set_icon` legt die Bilder als Symbolthema in den Cache-Ordner und setzt sie
für alle Fenster; GTK gibt das Symbol unter X11 (`_NET_WM_ICON`) und Windows weiter.
Unter macOS zeigt das Dock das Symbol des App-Bundles.

GTK 4 kann Fenster nicht selbst positionieren; RUF setzt die Position nativ
(X11, Win32, macOS). Unter Wayland verbietet das Protokoll das – dort liefert
`set_screen_position` `false`.

`frame`/`set_frame` rechnen den Rahmen selbst heraus: unter Windows den Schatten, den GTK
dort um das Fenster zeichnet (`surface_transform`), unter X11 den Rahmen des Fenstermanagers
(`_NET_FRAME_EXTENTS`), unter macOS den Rahmen des NSWindow. `work_area` fragt das System:
`GetMonitorInfo` (Windows), `_NET_WORKAREA` geschnitten mit dem Bildschirm (X11),
`visibleFrame` (macOS). `set_maximizable(false)` nimmt den Knopf aus der Titelleiste, die GTK
unter Windows zeichnet, bittet den Fenstermanager per `_MOTIF_WM_HINTS` darum (nicht jeder
hält sich daran) bzw. schaltet unter macOS den grünen Knopf aus – ein Maximieren auf anderem
Weg (Doppelklick, Aero Snap) hebt RUF wieder auf. Unter macOS zoomt der grüne Knopf bei
RUF-Fenstern, statt einen Vollbild-Space zu öffnen; sonst käme „Maximieren“ dort nie an.
`set_shadow(false)` braucht es unter Windows, wenn ein Fenster bis an die Bildschirmkanten
reichen soll: GTK lässt ein Fenster samt Schattenrand nicht breiter als den Bildschirm werden.

| Eigenschaft | Typ | |
|---|---|---|
| `title` | Text | Fenstertitel |

## `RnclPanel` – Container

Nativ: GTK `RufFixed` · Container · Kategorie *Container*

```rust
let panel = RnclPanel::new(&window);
panel.set_geometry(10, 10, 300, 100);
let ok = RnclButton::new(&panel, "OK");  // Position relativ zum Panel
```

## `RnclButton` – Schaltfläche

Nativ: GTK `GtkButton` · Kategorie *Standard*

```rust
let button = RnclButton::new(&window, "Speichern");
button.on_clicked(|| println!("gespeichert"));
button.click();                          // programmatisch klicken

// Mit Bild (links vom Text; ohne Text nur das Bild, z. B. eine Werkzeugpalette).
let icon = ruf::Image::from_bytes(include_bytes!("save-48.png")).with_display_size(24, 24);
button.widget().set_image(Some(&icon));
```

| Eigenschaft | Typ | |
|---|---|---|
| `text` | Text | Beschriftung |

## `RnclLabel` – Text

Nativ: GTK `GtkLabel` · Kategorie *Standard*

```rust
let label = RnclLabel::new(&window, "Status: <b>bereit</b>"); // einfaches HTML¹
label.set_text("Fertig");
label.set_word_wrap(true);                  // lange Texte umbrechen
label.set_elide(Elide::Middle);             // oder einzeilig mit „…“ kürzen (Pfade)
```

`set_elide(Elide::Start | Middle | End)` kürzt einen zu langen einzeiligen Text auf
die gesetzte Breite, statt ihn über den Rand laufen zu lassen; `Elide::None` (Standard)
schaltet das ab.

| Eigenschaft | Typ | |
|---|---|---|
| `text` | Text | angezeigter Text |
| `word_wrap` | Bool | Zeilenumbruch |

¹ `<b> <i> <u> <small> <br>` – unter GTK formatiert, unter Windows und macOS als
reiner Text (Tags entfernt, `<br>` wird zum Zeilenumbruch).

## `RnclTextField` – Eingabefeld

Nativ: GTK `GtkEntry` · Kategorie *Input*

```rust
let field = RnclTextField::new(&window);
field.set_placeholder("E-Mail");
field.on_text_changed(|t| println!("neu: {t}"));
field.on_return_pressed(|| println!("Enter"));

let pass = RnclTextField::new(&window);
pass.set_password_mode(true);
```

| Eigenschaft | Typ | |
|---|---|---|
| `text` | Text | eingegebener Text |
| `placeholder` | Text | Hinweis bei leerem Feld |
| `password` | Bool | Eingabe verdecken |
| `read_only` | Bool | nur lesbar |

## `RnclCheckBox` – Kontrollkästchen

Nativ: GTK `GtkCheckButton` · Kategorie *Input*

```rust
let check = RnclCheckBox::new(&window, "AGB akzeptiert");
check.on_toggled(|an| println!("aktiv: {an}"));
check.set_checked(true);
```

| Eigenschaft | Typ | |
|---|---|---|
| `text` | Text | Beschriftung |
| `checked` | Bool | Häkchen gesetzt |

## `RnclRadioButton` – Optionsfeld

Nativ: GTK `GtkCheckButton` · Kategorie *Input*

Optionsfelder mit demselben Elternteil schließen sich gegenseitig aus – für mehrere
Gruppen je Gruppe eine `RnclGroupBox` (oder ein `RnclPanel`) verwenden.

```rust
let group = RnclGroupBox::new(&window, "Zahlungsart");
let card = RnclRadioButton::new(&group, "Karte");
card.set_position(12, 26);
let cash = RnclRadioButton::new(&group, "Bar");
cash.set_position(12, 52);
card.set_checked(true);
cash.on_toggled(|an| println!("Bar: {an}"));
```

| Eigenschaft | Typ | |
|---|---|---|
| `text` | Text | Beschriftung |
| `checked` | Bool | ausgewählt |

## `RnclGroupBox` – Gruppe mit Rahmen

Nativ: GTK `GtkFrame` · Container · Kategorie *Container*

```rust
let group = RnclGroupBox::new(&window, "Adresse");
group.set_geometry(10, 10, 300, 120);
RnclTextField::new(&group).set_position(12, 28);   // Titel belegt oben ca. 20 px
```

| Eigenschaft | Typ | |
|---|---|---|
| `title` | Text | Titel im Rahmen |

## `RnclTextArea` – mehrzeiliger Text (Memo)

Nativ: GTK `GtkTextView` · Kategorie *Input*

```rust
let notes = RnclTextArea::new(&window);          // Standardgröße 240×120
notes.set_text("Zeile 1");
notes.append_line("Zeile 2");
notes.on_text_changed(|t| println!("{} Zeichen", t.len()));
notes.set_word_wrap(true);                      // lange Zeilen umbrechen
let (needed, line) = notes.widget().text_height(240).unwrap(); // Höhe mit Umbruch, Zeilenhöhe
```

Als **Code-Editor** (Schrift mit fester Breite, Syntax-Hervorhebung über reguläre
Ausdrücke, markierte Fehlerzeile):

```rust
let code = RnclTextArea::new(&window);
code.set_monospace(true);
code.add_highlight_rule(r"^\s*\[.*\]", "#8e44ad", true);   // TOML-Abschnitte, fett
code.add_highlight_rule("#.*$", "gray", false);             // Kommentare
code.set_marked_line(Some(4), "#f5b7b1");                   // Zeile 5 hinterlegen
code.goto_line(4);
code.set_marked_line(None, "");                             // Markierung entfernen
```

Regeln gelten zeilenweise, spätere überschreiben frühere. Die Muster folgen der
Syntax der [`regex`-Crate](https://docs.rs/regex) – ohne Lookarounds. Ersatz: Hat
ein Muster eine **Gruppe 1**, wird nur diese eingefärbt, z. B. `^\s*(\w+)\s*=` färbt
nur den Schlüssel vor dem Gleichheitszeichen. `add_highlight_rule` liefert `false`
bei ungültigem Muster oder ungültiger Farbe.

| Eigenschaft | Typ | |
|---|---|---|
| `text` | Text | Inhalt |
| `placeholder` | Text | Hinweis bei leerem Feld (Windows/macOS: nur gespeichert, nicht angezeigt) |
| `read_only` | Bool | nur lesbar |
| `monospace` | Bool | Schrift mit fester Zeichenbreite |

## `RnclComboBox` – Auswahlliste

Nativ: GTK `GtkDropDown` (mit freier Eingabe: `GtkEntry` + Vorschlagsliste) · Kategorie *Input*

```rust
let city = RnclComboBox::new(&window);
city.set_items(&["Berlin", "Hamburg", "München"]); // erster Eintrag wird gewählt
city.set_item_tooltips(&["Hauptstadt", "Hafen", "Bayern"]); // Hinweis je Eintrag in der Liste
city.set_current_text("Hamburg");
city.on_current_index_changed(|i| println!("Index {i}"));
city.set_editable(true);                           // zusätzlich freie Eingabe
```

| Eigenschaft | Typ | |
|---|---|---|
| `items` | Liste | Einträge |
| `current_index` | Int | ausgewählter Eintrag (`-1` = keiner) |
| `text` | Text | aktueller Text |
| `editable` | Bool | freie Eingabe erlauben |

## `RnclListBox` – Liste

Nativ: GTK `GtkListBox` · Kategorie *Input*

```rust
let list = RnclListBox::new(&window);              // Standardgröße 160×120
list.set_items(&["Rot", "Grün", "Blau"]);
list.on_current_index_changed(|i| println!("Zeile {i}"));
if let Some(t) = list.current_text() { println!("{t}"); }
```

| Eigenschaft | Typ | |
|---|---|---|
| `items` | Liste | Einträge |
| `current_index` | Int | ausgewählte Zeile (`-1` = keine) |

## `RnclSpinBox` – Zahlenfeld

Nativ: GTK `GtkSpinButton` · Kategorie *Input* · Standardbereich 0…99

```rust
let age = RnclSpinBox::new(&window);
age.set_range(0, 120);
age.set_value(30);
age.on_value_changed(|v| println!("{v}"));
```

| Eigenschaft | Typ | |
|---|---|---|
| `value` / `minimum` / `maximum` | Int | Wert und Bereich |
| `read_only` | Bool | nur lesbar |

## `RnclSlider` – Schieberegler

Nativ: GTK `GtkScale` · Kategorie *Input* · Standardbereich 0…99, waagerecht

```rust
let volume = RnclSlider::new(&window);
volume.set_range(0, 100);
volume.on_value_changed(|v| println!("{v} %"));
volume.set_vertical(true);                         // Breite/Höhe ggf. tauschen
```

| Eigenschaft | Typ | |
|---|---|---|
| `value` / `minimum` / `maximum` | Int | Wert und Bereich |
| `vertical` | Bool | senkrechte Ausrichtung |

## `RnclProgressBar` – Fortschrittsbalken

Nativ: GTK `GtkProgressBar` · Kategorie *Display* · Standardbereich 0…100

```rust
let bar = RnclProgressBar::new(&window);
bar.set_value(75);
bar.set_busy(true);                                // "beschäftigt" ohne Prozentwert
```

| Eigenschaft | Typ | |
|---|---|---|
| `value` / `minimum` / `maximum` | Int | Wert und Bereich |
| `vertical` | Bool | senkrechte Ausrichtung |

## `RnclImageBox` – Bild

Nativ: GTK `GtkPicture` · Kategorie *Display* · Standardgröße 96×96

```rust
let photo = RnclImageBox::new(&window);
photo.set_geometry(10, 10, 200, 150);
photo.set_file("photo.png")?;                       // oder set_image(Some(&image))
photo.set_fit(ImageFit::Cover);                     // Contain (Standard), Cover, Stretch, Center
photo.set_gamma(1.4);                               // 1 = unverändert, darüber heller (0,1…5)
photo.set_opacity(0.8);                             // 0 = unsichtbar, 1 = deckend
photo.on_clicked(|| println!("Bild angeklickt"));
```

Formate nach den Bildladern des Systems (PNG, JPEG, meist auch GIF, WebP, TIFF).
Gamma und Deckkraft wirken über [`Image::with_tone`](https://docs.rs/ruf/latest/ruf/struct.Image.html#method.with_tone)
und werden einmal beim Dekodieren angewendet. `Widget::click()` löst einen Klick per Code aus.

| Eigenschaft | Typ | |
|---|---|---|
| `file` | Text | Bilddatei (leer = kein Bild; eine fehlende Datei lässt das Bild leer) |
| `fit` | Text | `Contain`, `Cover`, `Stretch` oder `Center` (sonst `PropertyError::InvalidValue`) |
| `gamma` | Int | Gamma in Hundertsteln (100 = 1,0; 10…500) |
| `opacity` | Int | Deckkraft in Prozent (0…100) |

## `RnclImageScrollBox` – Bildergalerie

Nativ: GTK `GtkFlowBox` in `GtkScrolledWindow` · Kategorie *Display* · Standardgröße
240×128, Raster, Vorschau 96×96, Abstand 8, Einpassung `Cover`

Die Fortsetzung der ImageBox für mehrere Bilder: eine Zeile (`Horizontal`), eine Spalte
(`Vertical`) oder ein umbrechendes Raster (`Grid`), ein Klick wählt ein Bild.

```rust
let gallery = RnclImageScrollBox::new(&window);
gallery.set_geometry(10, 170, 320, 200);
gallery.set_layout(GalleryLayout::Horizontal);
gallery.set_thumb_size(64, 64);
let failed = gallery.set_files(&["a.png", "b.png", "c.png"]); // nicht lesbare Pfade
let g = gallery.clone();
gallery.on_current_index_changed(move |i| println!("{i}: {:?}", g.current_file()));
```

Eine Datei, die sich nicht lesen lässt, bleibt als leerer Platz stehen, damit die
Indizes zu den Pfaden passen. Neue Bilder heben die Auswahl auf.
Auf Widget-Ebene: `WidgetKind::ImageGallery` mit `set_images`, `set_gallery(Gallery { layout, thumb, spacing })`,
`set_image_fit`, `current_index`, `on_current_index_changed`.

| Eigenschaft | Typ | |
|---|---|---|
| `images` | Liste | Bilddateien |
| `layout` | Text | `Horizontal`, `Vertical` oder `Grid` |
| `thumb_width` / `thumb_height` | Int | Größe der Vorschaubilder |
| `spacing` | Int | Abstand zwischen den Bildern |
| `current_index` | Int | ausgewähltes Bild (`-1` = keins) |
| `fit` / `gamma` / `opacity` | Text / Int / Int | wie bei `RnclImageBox` |

## `RnclTabView` – Registerkarten

Nativ: GTK `GtkNotebook` · Container (Seiten) · Kategorie *Container*

```rust
let tabs = RnclTabView::new(&window);
tabs.set_geometry(10, 10, 400, 300);
let general = tabs.add_tab("Allgemein");           // jede Seite ist ein RnclPanel
RnclCheckBox::new(&general, "Autostart").set_position(10, 10);
let expert = tabs.add_tab("Erweitert");
tabs.on_current_index_changed(|i| println!("Seite {i}"));
tabs.remove_tab(1);                                // entfernt Seite samt Inhalt
```

| Eigenschaft | Typ | |
|---|---|---|
| `tabs` | Liste | Seitentitel (Setzen benennt um, ergänzt bzw. entfernt Seiten) |
| `current_index` | Int | sichtbare Seite |

Reiter zum Schließen, Herausziehen und Sortieren (jeweils eingeschaltet, sobald ein
Handler gesetzt ist):

```rust
tabs.on_tab_close_requested(|i| println!("Seite {i} schließen?"));  // „x“, Mittelklick
tabs.on_tab_detach_requested(|i| println!("Seite {i} ins Leere gezogen"));
tabs.on_tab_moved(|from, to| println!("Seite {from} jetzt an {to}")); // auf einen Reiter gezogen
tabs.move_tab(0, 2);                               // ohne on_tab_moved
```

Beim Sortieren ist die Seite samt Inhalt schon verschoben, wenn `on_tab_moved` läuft. Ein Reiter, der in der
Reiterleiste hinter den Reitern landet, rückt ans Ende (seit 0.4.3); auf dem Inhalt der Seite bleibt er, wo er ist.

## `RnclScrollView` – Scrollbereich

Nativ: GTK `GtkScrolledWindow` · Container (Inhalt) · Kategorie *Container*

Für Inhalte, die größer als der sichtbare Bereich sind – z. B. eine zur Laufzeit
erzeugte Liste von Checkboxen. Kinder kommen in `content()`.

```rust
let scroll = RnclScrollView::new(&window);
scroll.set_geometry(10, 10, 300, 200);
for i in 0..30 {
    RnclCheckBox::new(scroll.content(), &format!("Option {i}")).set_position(8, 8 + i * 24);
}
scroll.set_content_size(0, 8 + 30 * 24);   // Breite 0 = folgt dem sichtbaren Bereich
scroll.scroll_to(0, 20 * 24);              // Option 20 nach oben holen
```

| Eigenschaft | Typ | |
|---|---|---|
| `content_width` / `content_height` | Int | Mindestgröße des Inhalts |

---

## `RnclCanvas` – Zeichenfläche

Nativ: GTK `GtkDrawingArea` · Kategorie *Display*

Malt eine Liste von Formen (`ruf::Shape`: Rechteck mit Füllung, Rahmen, Radius,
gestrichelt; Text; Linie) und meldet Maus und Tastatur – die Grundlage eigener
Ansichten wie der Designfläche von Freya TDE.

```rust
let canvas = RnclCanvas::new(&window);
canvas.set_geometry(0, 0, 400, 300);
canvas.set_shapes(vec![
    Shape::Rect { rect: Rect::new(10, 10, 120, 40), fill: Some(Color::rgb(250, 250, 250)),
                  stroke: Some(Color::rgb(160, 160, 160)), radius: 4, dashed: false },
    Shape::Text { x: 20, y: 20, text: "OK".into(), color: Color::rgb(0, 0, 0), size: 13, bold: false },
]);
canvas.on_mouse(|e| println!("{:?} {} {} Taste {}", e.action, e.x, e.y, e.button));
canvas.on_key(|e| if e.key == ruf::Key::Delete { /* … */ });
// Ziehen und Ablegen: jedes Widget kann Text tragen, auch in ein anderes Fenster.
button.widget().set_drag_text("core/Button");
canvas.widget().on_drop(|e| match e.action {
    ruf::DropAction::Motion => { /* Einfügemarke bei e.x, e.y; e.text sobald bekannt */ }
    ruf::DropAction::Leave => { /* Marke entfernen */ }
    ruf::DropAction::Drop => println!("abgelegt: {:?} bei {} {}", e.text, e.x, e.y),
});
// Ablegen geht auch auf Fenstern, Panels und Registerkarten; ins Leere gezogen meldet:
button.widget().on_drag_cancelled(|| println!("neben jedes Fenster gezogen"));
// Rechtsklick auf ein beliebiges Widget (Position für ein Kontextmenü):
button.widget().on_context_menu(|x, y| println!("Rechtsklick bei {x} {y}"));
```

Ein Klick (oder `canvas.widget().focus()`) gibt der Zeichenfläche den
Tastaturfokus. `MouseAction`: `Pressed`, `Released`, `Moved`, `DoubleClicked`,
`ScrollUp`, `ScrollDown` (Mausrad); Taste 1 = links, 3 = rechts. `KeyEvent::text`
ist das Zeichen, wie getippt (`A`, `ä`, `@`), `key` die Taste. Für Texteingabe mit
toten Tasten (`^` + `e` = `ê`), Akzenten und Eingabemethoden (IME):
`canvas.on_text_input(|text| …)` – Zeichen ohne Strg/Alt kommen dann dort an, Pfeile,
Enter, Strg+C usw. weiter über `on_key`; `widget().set_input_cursor(rect)` setzt die
Stelle für Kandidatenfenster.

Festbreitentext (z. B. ein Terminal) mit `Shape::MonoText` (Hintergrund, fett,
kursiv, unterstrichen); die Zellengröße liefert
`ruf::measure_text("M", 13, false, true)`. Bilder (PNG, JPEG) mit
`Shape::Image { rect, image }`: `ruf::Image::from_bytes(include_bytes!("logo.png"))`
wird einmal dekodiert und auf `rect` skaliert (Seitenverhältnis bleibt, mittig);
`image.size()` nennt die Pixelgröße. Die Zwischenablage:
`ruf::clipboard::set_text("…")` und `ruf::clipboard::read_text(|t| …)` (asynchron).
Für Tests: `canvas.widget().simulate_mouse(…)` / `simulate_key(…)`.

## `RnclCodeEditor` – Code-Editor

Nativ: GtkSourceView 5 · Kategorie *Input*

Syntax-Hervorhebung, Zeilennummern, aktuelle Zeile, Einrückung mit Leerzeichen,
passende Klammern und Marken am Rand. Das Farbschema folgt Hell/Dunkel.

```rust
let editor = RnclCodeEditor::new(&window);   // Sprache: Rust
editor.set_text(&std::fs::read_to_string("src/main.rs")?);
editor.set_language("toml");                  // oder "json", "markdown", "" …
editor.set_line_marks(vec![
    LineMark::new(12, MarkKind::Error, "cannot find value `x`"),   // Tooltip an der Marke
]);
editor.goto_line(12);                         // ab 1
editor.set_read_only(true);
editor.on_text_changed(|text| println!("{} Zeichen", text.len()));

editor.set_cursor(3, 8);                      // Zeile ab 1, Spalte ab 0
editor.show_completions(&[Completion { label: "len".into(), detail: None, insert: "len".into() }]);
editor.on_mouse(|e| if e.modifiers.ctrl { /* Strg+Klick */ });
```

**Faltung:** Klammerblöcke (`{}`, `[]`, `()`) über mehr als zwei Zeilen lassen
sich mit dem Pfeil am Rand falten (Rust, JSON, C-ähnliche Sprachen). Der Zustand
wandert beim Bearbeiten mit; springt der Cursor in einen gefalteten Bereich,
klappt er auf. Marken verborgener Zeilen stehen an der Kopfzeile. Die Bereiche
berechnet `ruf::fold_regions(text)` ohne Oberfläche.

```rust
for fold in editor.folds() {                  // Fold { start, end, folded }
    println!("{}–{} gefaltet: {}", fold.start, fold.end, fold.folded);
}
editor.set_folded(7, true);                   // Bereich ab Zeile 7 falten
editor.set_all_folded(false);                 // alles aufklappen
// Änderungsbalken (z. B. Git): grün neu, blau geändert, rotes Dreieck = Zeilen fehlen
editor.set_diff_marks(vec![DiffMark { kind: DiffKind::Added, line: 3, count: 2 }]);
```

**Debuggen:** Ganz links steht eine Spalte für Haltepunkte (roter Punkt, orange =
bedingt, rote Raute = Logpoint, grau = abgeschaltet, grauer Kreis = nicht aufgelöst)
und den gelben Pfeil der Zeile, an der der Debugger steht; diese Zeile ist
hinterlegt. Ein Klick in die Randleiste meldet Zeile und Maustaste.

```rust
editor.set_breakpoint_marks(vec![BreakpointMark { line: 8, kind: BreakpointKind::Normal }]);
editor.set_execution_line(Some(8));           // None entfernt den Pfeil
editor.on_gutter_clicked(|c| println!("Zeile {}, Taste {} bei {}, {}", c.line, c.button, c.x, c.y));
```

## `RnclSplitter` – verschiebbarer Teiler

Nativ: Zeichenfläche mit Größenänderungs-Mauszeiger · Kategorie *Container*

Der Teiler legt nichts selbst um: Er meldet beim Ziehen die Verschiebung in
Pixeln, die Anwendung passt ihre Bereiche an (und setzt den Teiler neu).

```rust
let splitter = RnclSplitter::new(&window, true);   // waagerecht: oben/unten
let split = Rc::new(Cell::new(200));               // Höhe des oberen Bereichs
splitter.on_dragged(move |delta| split.set(split.get() + delta)); // dann neu anordnen
```

## `RnclTreeView` – Baumansicht

Nativ: GTK `GtkListBox` mit eingerückten Zeilen · Kategorie *Input*

```rust
let tree = RnclTreeView::new(&window);
tree.set_items(vec![
    TreeItem::new("main", "main").with_child(TreeItem::new("main.ok", "ok_button")),
    TreeItem::new("services", "services").with_child(TreeItem::new("services.pool", "db_pool")).collapsed(),
]);
tree.select(Some("main.ok"));
tree.on_selection_changed(|id| println!("ausgewählt: {id}"));
tree.on_item_activated(|id| println!("Doppelklick: {id}"));
tree.toggle("services");                  // auf-/zuklappen
tree.on_item_toggled(|id, open| { /* z. B. Kinder erst jetzt laden */ });
// Farbe und Zusatz rechts (z. B. Git-Status):
// TreeItem::new("src/main.rs", "main.rs").with_color(Color::rgb(0xd1, 0x9a, 0x3c)).with_badge("M")
// Rechtsklick: der Knoten ist dann gewählt; die Wahl meldet `on_menu` des Fensters.
let t = tree.clone();
tree.on_context_menu(move |id, x, y| {
    let menu = Menu::new().item("node.rename", "Umbenennen …", None);
    t.widget().popup_menu(&menu, x, y);
});
```

Knoten werden über ihre Kennung angesprochen; die Auswahl bleibt beim Ersetzen
der Knoten erhalten, solange ihr Knoten sichtbar ist.

## `RnclTable` – Tabelle

Nativ: GTK `GtkColumnView` · Kategorie *Input* · seit 0.4.4

Für lange Listen wie Kunden, Artikel oder Belege. Die Tabelle ist virtualisiert:
nur die sichtbaren Zeilen bekommen Widgets, auch zehntausende Zeilen bleiben
flüssig. Jede Zeile trägt eine Kennung (z. B. eine UUID); Auswahl und Ereignisse
nennen sie.

```rust
let table = RnclTable::new(&panel);
table.set_columns(vec![
    Column::new("nr", "Kd.-Nr.").width(80).align(Align::Right).sort(SortKind::Number),
    Column::new("name", "Name").width(220).stretch(),         // nimmt übrigen Platz
    Column::new("seit", "Kunde seit").width(110).sort(SortKind::Date),
    Column::new("offen", "Offen").width(100).min_width(60).align(Align::Right).sort(SortKind::Number),
]);
table.set_rows(vec![
    Row::new(id, vec!["10001".into(), "Familie Schäfer".into(), "07.07.2021".into(), "1.234,56 €".into()])
        .sort_key(3, "1234.56"),                     // sortiert nach dem Schlüssel, zeigt den Text
    Row::new(id2, vec![/* … */]).with_color(Color::rgb(0xd0, 0x30, 0x30)), // z. B. überfällig
]);
table.on_selection_changed(|id: Option<String>| { /* Maske füllen */ });
table.on_row_activated(|id| { /* Doppelklick / Enter: Bearbeiten öffnen */ });
table.select(Some(&id));                 // z. B. nach dem Speichern wieder dieselbe Zeile
table.sort_by(3, SortOrder::Descending); // wie ein Klick auf den Spaltenkopf
```

- **Spalten:** Titel, Breite, Mindestbreite, Ausrichtung (`Align::Right` für Beträge
  und Nummern), `stretch()` für den übrigen Platz; die Breite lässt sich mit der Maus
  ziehen (`fixed()` verhindert es).
- **Sortieren:** Klick auf den Spaltenkopf sortiert, ein zweiter Klick dreht die
  Richtung, ein Pfeil zeigt sie. Je Spalte `SortKind::Text` (deutsche Reihenfolge:
  Ä wie A, ß wie ss, „Rechnung 2“ vor „Rechnung 10“), `Number` („1.234,56 €“,
  „-3,5“), `Date` („13.12.2026“, „2026-12-13T14:30“) oder `None`. Leere oder nicht
  lesbare Zellen stehen immer am Ende. Mit `Row::sort_key` sortiert eine Zelle nach
  einem eigenen Schlüssel statt nach dem angezeigten Text – so sortiert die Tabelle
  richtig, ohne die Typen des Programms zu kennen.
- **Daten ersetzen:** `set_rows` füllt neu (z. B. beim Filtern während der Eingabe);
  Sortierung, Scrollposition und Auswahl bleiben. Fehlt die gewählte Zeile danach,
  meldet `on_selection_changed` `None`.
- **Tastatur:** Pfeiltasten, Bild auf/ab, Pos1/Ende, Enter (wie Doppelklick) und
  Typeahead: Tippen springt zur ersten passenden Zeile in der sortierten (sonst der
  ersten) Spalte; nach einer Sekunde Pause beginnt die Suche neu.
- **Kontextmenü:** `on_context_menu(|id, x, y| …)` wie bei der Baumansicht (die Zeile
  ist dann gewählt).
- **Umordnen per Ziehen** (seit 0.4.5): `set_reorderable(true)`, z. B. für die Positionen
  eines Belegs. Eine Linie zeigt beim Ziehen, wo die Zeile landet. Wirkt nur ohne
  Sortierung (Spalten mit `SortKind::None` oder nach `clear_sort`). Die Tabelle
  verschiebt die Zeile selbst und meldet `on_row_moved(|id, neue_stelle| …)`; die
  Anwendung zieht ihre Daten nach (Positionsnummern) und füllt bei Bedarf mit `set_rows`
  neu – danach wählt die Tabelle die Zeile. Beispiel mit Knöpfen „Nach oben“/„Nach unten“:
  `cargo run -p rncl --example positions`.
- Anker und Hell/Dunkel wie bei allen Komponenten.

Noch nicht enthalten: Mehrfachauswahl, bearbeitbare Zellen, Spaltenzustand speichern
(Breite, Reihenfolge, Sichtbarkeit), Fußzeile mit Summen. Beispiel:
`cargo run -p rncl --example table` (20.000 Kunden mit Suchfeld).

## Gestaltung

`set_style_sheet` (bzw. die Eigenschaft `style_sheet`) versteht auf allen Systemen
dieselbe CSS-Teilmenge:

| Angabe | Wirkung |
|---|---|
| `color: #c0392b` | Textfarbe |
| `background: #fff8e1` / `background-color: …` | Hintergrund |
| `font-weight: bold` | fett (`normal` = normal) |

Farben: `#rgb`, `#rrggbb` oder Namen wie `red`, `gray`, `darkblue`
(siehe `ruf::Color::NAMES`). Andere Angaben werden ignoriert – das System bestimmt
das übrige Aussehen.

```rust
status.set_style_sheet("color: #1e8449; font-weight: bold;");
```

## Dienste für dynamische Oberflächen

### Widgets zur Laufzeit erzeugen und entfernen

Kinder, die nach `show()` des Elternteils entstehen, sind sofort sichtbar.
`widget().delete_later()` entfernt ein Widget samt Kindern; alle Verweise darauf
werden danach "tot" (`is_alive() == false`), ohne dass etwas abstürzt.

```rust
let row = RnclCheckBox::new(scroll.content(), "neu");   // sofort sichtbar
row.widget().delete_later();                            // wieder entfernen
```

### `ruf::Timer` – zeitgesteuerte Callbacks

```rust
let timer = ruf::Timer::new();
timer.set_single_shot(true);
timer.on_timeout(|| println!("300 ms Ruhe"));
timer.start(300);              // erneutes start() setzt die Wartezeit zurück (Entprellen)
ruf::Timer::single_shot(1000, || println!("einmalig nach 1 s"));
```

### `ruf::GuiSender` – Ergebnisse aus Hintergrund-Threads

Widgets dürfen nur im GUI-Thread benutzt werden. Lange Arbeiten (Netzwerk, Dateien,
externe Programme) laufen in einem eigenen Thread und schicken das Ergebnis per
`GuiSender` zurück; der Handler läuft im GUI-Thread und darf Widgets anfassen.

```rust
let label = RnclLabel::new(&window, "lädt …");
let l = label.clone();
let sender = ruf::GuiSender::new(move |text: String| l.set_text(&text));
std::thread::spawn(move || {
    let antwort = "fertig".to_owned();     // z. B. eine HTTP-Antwort
    sender.send(antwort);
});
```

`GuiSender` ist `Clone + Send + Sync`; Panics im Handler werden abgefangen.

### `ruf::dialog` – Standarddialoge

```rust
ruf::dialog::information(Some(window.widget()), "Hinweis", "Gespeichert.");
ruf::dialog::warning(None, "Achtung", "Datei fehlt.");
ruf::dialog::error(None, "Fehler", "Speichern fehlgeschlagen.");
if ruf::dialog::confirm(None, "Frage", "Änderungen verwerfen?") { /* … */ }
// Texteingabe; der Vorschlag ist bis zum letzten Punkt ausgewählt (Dateinamen).
if let Some(name) = ruf::dialog::input(None, "Umbenennen", "Neuer Name:", "main.rs") { /* … */ }
let secret = ruf::dialog::password(None, "Anmeldung", "Passphrase für den SSH-Schlüssel:"); // verdeckt
```

Dateiauswahl (liefert `None` bei Abbruch):

```rust
use ruf::dialog::FileFilter;
let rust = [FileFilter::new("Rust", &["*.rs"])];
let file = ruf::dialog::open_file(Some(window.widget()), "Öffnen", &rust);
let target = ruf::dialog::save_file(None, "Speichern unter", "main.rs", &rust);
let folder = ruf::dialog::choose_folder(None, "Projektordner");
// Startordner aller Dateidialoge (z. B. ein Arbeitsverzeichnis aus den Einstellungen);
// None = Vorgabe von GTK.
ruf::dialog::set_default_folder(Some(std::path::Path::new("/home/ich/Projekte")));
// Tests ohne Bildschirm: alle Dialoge sofort beantworten (Some(true) = „Ja“),
// die Frage steht in stderr; None schaltet zurück.
ruf::dialog::set_automatic(Some(true));
```

Die Dialoge sind modal und blockieren bis zur Antwort – in automatischen Tests
nicht aufrufen.

### `ruf::i18n` – Mehrsprachigkeit

Texte liegen als TOML je Sprache vor (`locales/de.toml`, `locales/en.toml`), das Programm
bettet sie ein und meldet sie an. Fehlt ein Text, gilt Englisch, zuletzt der Schlüssel selbst.

```rust
use ruf::{i18n, tr};

i18n::register(&[
    ("de", include_str!("../locales/de.toml")), // [menu] save = "Speichern"
    ("en", include_str!("../locales/en.toml")), // [menu] save = "Save"
]);
i18n::set_language(&i18n::system_language()); // z. B. de_DE.UTF-8 → de
let text = tr!("menu.save");
let status = tr!("status.saved", path = "main.rs"); // "{path} gespeichert"
// Weitere Sprachen ohne Neukompilieren: alle *.toml eines Ordners.
let _ = i18n::load_dir(std::path::Path::new("/pfad/zu/sprachen"));
```

`i18n::system_language()` liest unter Linux `LC_ALL`/`LC_MESSAGES`/`LANG`, unter Windows
die Sprache des Benutzers und unter macOS die Systemeinstellung. `name_of("de")` liefert
den Namen einer Sprache in ihr selbst (Schlüssel `language.name`), `available()` alle
angemeldeten Sprachen.

---

## Hinweise

- Signale feuern auch bei programmatischen Änderungen (`set_text`, `set_checked`).
- Mehrere Handler pro Signal sind erlaubt; sie laufen in Registrierungsreihenfolge.
- Für Funktionen, die (noch) keine eigene Methode haben, steht `komponente.widget()`
  mit der vollständigen `ruf::Widget`-API bereit.
