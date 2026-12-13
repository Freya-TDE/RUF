//! Integrationstests gegen das echte Toolkit (GTK 4).
//!
//! Native Toolkits erlauben nur eine Anwendung pro Prozess, im Hauptthread.
//! Darum läuft dieser Test mit `harness = false` und eigenem `main()`.
//! Linux ohne Bildschirm: `xvfb-run cargo test`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rncl::prelude::*;
use ruf::{Color, PropertyError};

fn main() {
    let app = Application::new();

    let tests: &[(&str, fn())] = &[
        ("toolkit", toolkit),
        ("window_basics", window_basics),
        ("button_click", button_click),
        ("text_field_signals", text_field_signals),
        ("checkbox_toggle", checkbox_toggle),
        ("properties", properties),
        ("registry_create", registry_create),
        ("dropped_window_is_safe", dropped_window_is_safe),
        ("callback_panic_is_caught", callback_panic_is_caught),
        ("radio_buttons_are_exclusive", radio_buttons_are_exclusive),
        ("group_box_title", group_box_title),
        ("text_area", text_area),
        ("combo_box", combo_box),
        ("list_box", list_box),
        ("range_components", range_components),
        ("tab_view", tab_view),
        ("text_list_properties", text_list_properties),
        ("kinds_and_classes", kinds_and_classes),
        ("scroll_view", scroll_view),
        ("dynamic_children", dynamic_children),
        ("resize_and_shortcut", resize_and_shortcut),
        ("anchors", anchors),
        ("label_elide", label_elide),
        ("dialog_default_folder", dialog_default_folder),
        ("context_menu_signal", context_menu_signal),
        ("timer", timer),
        ("gui_sender", gui_sender),
        ("text_area_code_editor", text_area_code_editor),
        ("canvas_shapes_and_input", canvas_shapes_and_input),
        ("tree_view", tree_view),
        ("table", table),
        ("table_many_rows", table_many_rows),
        ("table_reorder", table_reorder),
        ("splitter", splitter),
        ("menus", menus),
        ("window_position", window_position),
        ("adjust_size_is_stable", adjust_size_is_stable),
        ("code_editor", code_editor),
        ("code_editor_debugging", code_editor_debugging),
        ("image_icon_and_splash_window", image_icon_and_splash_window),
        ("image_box", image_box),
        ("image_scroll_box", image_scroll_box),
    ];

    for (name, test) in tests {
        test();
        println!("test {name} ... ok");
    }
    Application::process_events();
    println!("\ntest result: ok. {} passed", tests.len());
    drop(app);
}

fn toolkit() {
    let toolkit = ruf::toolkit();
    assert!(toolkit.name == "GTK", "{toolkit}");
    assert!(!toolkit.version.is_empty());
}

fn window_basics() {
    let window = RnclWindow::new("Titel");
    assert_eq!(window.title(), "Titel");
    assert_eq!(window.size(), Size::new(640, 480));
    window.set_position(10, 20);
    window.set_size(300, 200);
    assert_eq!(window.geometry(), Rect::new(10, 20, 300, 200));
    window.set_name("mainWindow");
    assert_eq!(window.name(), "mainWindow");
    assert!(!window.widget().class_name().is_empty());
    assert_eq!(window.widget().kind(), WidgetKind::Window);
}

fn button_click() {
    let window = RnclWindow::new("t");
    let button = RnclButton::new(&window, "OK");
    assert_eq!(button.text(), "OK");
    assert!(!button.widget().class_name().is_empty());
    assert!(
        button.size().width > 0,
        "adjust_size sollte eine Breite liefern"
    );

    let clicks = Rc::new(Cell::new(0));
    let c = clicks.clone();
    button.on_clicked(move || c.set(c.get() + 1));

    // Ein Klon ist ein nicht besitzender Verweis auf dasselbe Widget.
    let label = RnclLabel::new(&window, "vorher");
    let l = label.clone();
    button.on_clicked(move || l.set_text("nachher"));

    button.click();
    button.click();
    assert_eq!(clicks.get(), 2);
    assert_eq!(label.text(), "nachher");

    button.set_position(5, 6);
    assert_eq!(button.position(), Point::new(5, 6));

    let png = std::env::temp_dir().join(format!("rncl-test-{}.png", std::process::id()));
    assert!(window.widget().save_screenshot(&png));
    assert!(
        std::fs::metadata(&png)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    );
    let _ = std::fs::remove_file(png);
}

fn text_field_signals() {
    let window = RnclWindow::new("t");
    let field = RnclTextField::new(&window);
    field.set_placeholder("Name");
    assert_eq!(field.placeholder(), "Name");
    field.set_password_mode(true);
    assert!(field.is_password_mode());

    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    field.on_text_changed(move |t| s.borrow_mut().push(t));
    field.set_text("Hallo");
    field.set_text("Hallo Welt");
    assert_eq!(field.text(), "Hallo Welt");
    assert_eq!(*seen.borrow(), ["Hallo", "Hallo Welt"]);
}

fn checkbox_toggle() {
    let window = RnclWindow::new("t");
    let check = RnclCheckBox::new(&window, "Aktiv");
    let state = Rc::new(Cell::new(None));
    let s = state.clone();
    check.on_toggled(move |on| s.set(Some(on)));

    assert!(!check.is_checked());
    check.click();
    assert!(check.is_checked());
    assert_eq!(state.get(), Some(true));
    check.set_checked(false);
    assert_eq!(state.get(), Some(false));
}

fn properties() {
    let window = RnclWindow::new("t");
    let mut button = RnclButton::new(&window, "A");

    let names: Vec<_> = button.properties().iter().map(|p| p.name).collect();
    assert!(names.contains(&"text"));
    assert!(names.contains(&"x"));

    button.set_property("text", "B".into()).unwrap();
    button.set_property("x", 42.into()).unwrap();
    button.set_property("enabled", false.into()).unwrap();
    assert_eq!(button.property("text"), Some("B".into()));
    assert_eq!(button.property("x"), Some(42.into()));
    assert_eq!(button.property("enabled"), Some(false.into()));
    assert_eq!(button.property("gibt_es_nicht"), None);
    assert_eq!(button.property("visible"), Some(true.into()));
    button.set_property("visible", false.into()).unwrap();
    assert_eq!(button.property("visible"), Some(false.into()));

    assert!(matches!(
        button.set_property("text", 1.into()),
        Err(PropertyError::TypeMismatch { .. })
    ));
    assert!(matches!(
        button.set_property("x", "a".into()),
        Err(PropertyError::TypeMismatch { .. })
    ));
    assert!(matches!(
        button.set_property("gibt_es_nicht", 1.into()),
        Err(PropertyError::Unknown { .. })
    ));

    let mut check = RnclCheckBox::new(&window, "c");
    check.set_property("checked", true.into()).unwrap();
    assert!(check.is_checked());
}

fn registry_create() {
    let registry = rncl::registry();
    assert_eq!(registry.len(), 23);
    assert!(registry.categories().contains(&"Container"));

    let window = registry.create("RnclWindow", None).unwrap();
    for info in registry.iter().filter(|i| !i.container) {
        let mut c = registry
            .create(info.type_name, Some(window.widget()))
            .unwrap();
        assert_eq!(c.type_name(), info.type_name);
        c.set_property("name", info.type_name.into()).unwrap();
        assert_eq!(c.name(), info.type_name);
    }
    assert!(registry.create("Unbekannt", None).is_err());
}

fn dropped_window_is_safe() {
    let window = RnclWindow::new("t");
    let button = RnclButton::new(&window, "x");
    drop(window);
    // Fenster samt Kindern sind gelöscht – der Verweis bleibt sicher benutzbar.
    assert!(!button.widget().is_alive());
    button.set_text("egal");
    assert_eq!(button.text(), "");
}

fn callback_panic_is_caught() {
    let window = RnclWindow::new("t");
    let button = RnclButton::new(&window, "x");
    let after = Rc::new(Cell::new(false));
    button.on_clicked(|| panic!("absichtliche Test-Panik"));
    let a = after.clone();
    button.on_clicked(move || a.set(true));
    button.click();
    assert!(
        after.get(),
        "nach einer Panik laufen weitere Handler weiter"
    );
}

fn radio_buttons_are_exclusive() {
    let window = RnclWindow::new("t");
    let group = RnclGroupBox::new(&window, "Farbe");
    let red = RnclRadioButton::new(&group, "Rot");
    let green = RnclRadioButton::new(&group, "Grün");
    // Eigene Gruppe: beeinflusst die Auswahl in `group` nicht.
    let other = RnclRadioButton::new(&window, "Andere Gruppe");

    let toggles = Rc::new(RefCell::new(Vec::new()));
    let t = toggles.clone();
    red.on_toggled(move |on| t.borrow_mut().push(on));

    red.click();
    other.click();
    assert!(red.is_checked());
    assert!(other.is_checked());
    green.set_checked(true);
    assert!(green.is_checked());
    assert!(
        !red.is_checked(),
        "Optionsfelder einer Gruppe schließen sich aus"
    );
    assert!(other.is_checked());
    assert_eq!(*toggles.borrow(), [true, false]);
}

fn group_box_title() {
    let window = RnclWindow::new("t");
    let mut group = RnclGroupBox::new(&window, "Adresse");
    assert_eq!(group.title(), "Adresse");
    group.set_property("title", "Anschrift".into()).unwrap();
    assert_eq!(group.property("title"), Some("Anschrift".into()));
    assert_eq!(group.widget().kind(), WidgetKind::GroupBox);
}

fn text_area() {
    let window = RnclWindow::new("t");
    let area = RnclTextArea::new(&window);
    let last = Rc::new(RefCell::new(String::new()));
    let l = last.clone();
    area.on_text_changed(move |t| *l.borrow_mut() = t);

    area.set_text("Zeile 1");
    area.append_line("Zeile 2");
    assert_eq!(area.text(), "Zeile 1\nZeile 2");
    assert_eq!(*last.borrow(), "Zeile 1\nZeile 2");

    area.set_placeholder("Notizen");
    assert_eq!(area.placeholder(), "Notizen");
    area.set_read_only(true);
    assert!(area.is_read_only());
}

fn combo_box() {
    let window = RnclWindow::new("t");
    let combo = RnclComboBox::new(&window);
    let indices = Rc::new(RefCell::new(Vec::new()));
    let i = indices.clone();
    combo.on_current_index_changed(move |idx| i.borrow_mut().push(idx));

    combo.set_items(&["Berlin", "Hamburg", "München"]);
    assert_eq!(combo.count(), 3);
    assert_eq!(
        combo.current_index(),
        0,
        "erster Eintrag wird automatisch gewählt"
    );
    combo.set_current_index(2);
    assert_eq!(combo.current_text(), "München");
    combo.set_current_text("Hamburg");
    assert_eq!(combo.current_index(), 1);

    combo.insert_item(0, "Bremen");
    combo.remove_item(3);
    assert_eq!(combo.items(), ["Bremen", "Berlin", "Hamburg"]);
    assert!(indices.borrow().contains(&2));

    combo.set_editable(true);
    assert!(combo.is_editable());
    // Einträge bleiben; Wahl aus der Liste übernimmt Text und Index.
    assert_eq!(combo.items(), ["Bremen", "Berlin", "Hamburg"]);
    combo.set_current_index(1);
    assert_eq!(combo.current_text(), "Berlin");
    assert_eq!(combo.current_index(), 1);
    // Freier Text: keine Auswahl mehr.
    combo.set_current_text("Freitext");
    assert_eq!(combo.current_text(), "Freitext");
    assert_eq!(combo.current_index(), -1);
    // Zurück ohne Eingabe: wieder eine Liste.
    combo.set_editable(false);
    assert!(!combo.is_editable());
    combo.set_editable(true);

    combo.clear();
    assert_eq!(combo.count(), 0);
    assert_eq!(combo.current_index(), -1);
}

fn list_box() {
    let window = RnclWindow::new("t");
    let list = RnclListBox::new(&window);
    let selected = Rc::new(Cell::new(-2));
    let s = selected.clone();
    list.on_current_index_changed(move |idx| s.set(idx));

    list.set_items(&["A", "B", "C"]);
    assert_eq!(list.current_index(), -1);
    assert_eq!(list.current_text(), None);
    list.set_current_index(1);
    assert_eq!(selected.get(), 1);
    assert_eq!(list.current_text().as_deref(), Some("B"));

    list.set_item_text(1, "Beta");
    list.add_item("D");
    list.remove_item(0);
    assert_eq!(list.items(), ["Beta", "C", "D"]);
    assert_eq!(list.item_text(99), "");
}

fn range_components() {
    let window = RnclWindow::new("t");

    let spin = RnclSpinBox::new(&window);
    // Zusammengesetzte Steuerelemente (Textfeld + Pfeile) brauchen eine echte Größe.
    assert!(
        spin.size().height >= 16 && spin.size().width >= 40,
        "{:?}",
        spin.size()
    );
    let seen = Rc::new(Cell::new(0));
    let s = seen.clone();
    spin.on_value_changed(move |v| s.set(v));
    spin.set_range(1, 10);
    spin.set_value(42);
    assert_eq!(spin.value(), 10, "Wert wird auf den Bereich begrenzt");
    assert_eq!(seen.get(), 10);
    assert_eq!((spin.minimum(), spin.maximum()), (1, 10));

    let slider = RnclSlider::new(&window);
    assert!(!slider.is_vertical(), "Schieberegler startet waagerecht");
    slider.set_range(0, 255);
    slider.set_value(128);
    assert_eq!(slider.value(), 128);
    slider.set_vertical(true);
    assert!(slider.is_vertical());

    let bar = RnclProgressBar::new(&window);
    assert_eq!(bar.value(), 0);
    assert_eq!((bar.minimum(), bar.maximum()), (0, 100));
    bar.set_value(75);
    assert_eq!(bar.value(), 75);
    bar.set_busy(true);
    assert_eq!((bar.minimum(), bar.maximum()), (0, 0));

    // Eigenschaftsmodell über alle drei
    let mut spin = spin;
    spin.set_property("maximum", 50.into()).unwrap();
    spin.set_property("value", 33.into()).unwrap();
    assert_eq!(spin.property("value"), Some(33.into()));
    let mut slider = slider;
    slider.set_property("vertical", false.into()).unwrap();
    assert_eq!(slider.property("vertical"), Some(false.into()));
}

fn tab_view() {
    let window = RnclWindow::new("t");
    let tabs = RnclTabView::new(&window);
    let page1 = tabs.add_tab("Allgemein");
    let page2 = tabs.add_tab("Erweitert");
    let check = RnclCheckBox::new(&page2, "Experte");

    assert_eq!(tabs.tab_count(), 2);
    assert_eq!(tabs.tab_titles(), ["Allgemein", "Erweitert"]);
    assert!(page1.widget().is_alive());

    let changed = Rc::new(Cell::new(-1));
    let c = changed.clone();
    tabs.on_current_index_changed(move |i| c.set(i));
    tabs.set_current_index(1);
    assert_eq!(changed.get(), 1);

    tabs.set_tab_title(0, "Basis");
    assert_eq!(tabs.tab_title(0), "Basis");

    // Umbenennen behält den Inhalt, Entfernen löscht ihn mit.
    tabs.set_tab_titles(&["Basis", "Profi", "Neu"]);
    assert_eq!(tabs.tab_count(), 3);
    assert!(check.widget().is_alive());
    tabs.set_tab_titles(&["Basis"]);
    assert_eq!(tabs.tab_count(), 1);
    assert!(!check.widget().is_alive());
    assert!(!page2.widget().is_alive());

    // Sortieren: Seite samt Inhalt wandert, gemeldet nur beim Ziehen.
    tabs.set_tab_titles(&["Basis", "Profi", "Neu"]);
    let moved = Rc::new(Cell::new((-1, -1)));
    let m = moved.clone();
    tabs.on_tab_moved(move |from, to| m.set((from, to)));
    tabs.move_tab(0, 2);
    assert_eq!(tabs.tab_titles(), ["Profi", "Neu", "Basis"]);
    assert_eq!(moved.get(), (-1, -1));
    tabs.widget().simulate_tab_move(2, 0);
    assert_eq!(tabs.tab_titles(), ["Basis", "Profi", "Neu"]);
    assert_eq!(moved.get(), (2, 0));
    tabs.widget().simulate_tab_move(1, 1);
    assert_eq!(moved.get(), (2, 0), "no move, no signal");
    tabs.set_tab_titles(&["Basis"]);

    // add_tab auf einem Nicht-Tab-Widget liefert ein totes Widget statt einer Panik.
    assert!(!window.widget().add_tab("x").is_alive());
}

fn text_list_properties() {
    let window = RnclWindow::new("t");
    let mut combo = RnclComboBox::new(&window);
    combo.set_property("items", ["x", "y"].into()).unwrap();
    combo.set_property("current_index", 1.into()).unwrap();
    assert_eq!(combo.property("items"), Some(["x", "y"].into()));
    assert_eq!(combo.property("text"), Some("y".into()));
    assert!(matches!(
        combo.set_property("items", "x".into()),
        Err(PropertyError::TypeMismatch { .. })
    ));

    let mut tabs = RnclTabView::new(&window);
    tabs.set_property("tabs", ["Eins", "Zwei"].into()).unwrap();
    assert_eq!(tabs.tab_count(), 2);
}

fn kinds_and_classes() {
    let registry = rncl::registry();
    let window = RnclWindow::new("t");
    let expected = [
        ("RnclRadioButton", WidgetKind::RadioButton),
        ("RnclGroupBox", WidgetKind::GroupBox),
        ("RnclTextArea", WidgetKind::TextArea),
        ("RnclComboBox", WidgetKind::ComboBox),
        ("RnclListBox", WidgetKind::ListBox),
        ("RnclSpinBox", WidgetKind::SpinBox),
        ("RnclSlider", WidgetKind::Slider),
        ("RnclProgressBar", WidgetKind::ProgressBar),
        ("RnclTabView", WidgetKind::TabView),
        ("RnclScrollView", WidgetKind::ScrollArea),
        ("RnclImageBox", WidgetKind::Image),
        ("RnclImageScrollBox", WidgetKind::ImageGallery),
        ("RnclTable", WidgetKind::Table),
    ];
    for (type_name, kind) in expected {
        let c = registry.create(type_name, Some(window.widget())).unwrap();
        assert_eq!(c.widget().kind(), kind, "{type_name}");
        assert!(!c.widget().class_name().is_empty(), "{type_name}");
        // Jede Eigenschaft muss lesbar sein.
        for d in c.properties() {
            assert!(c.property(d.name).is_some(), "{type_name}.{}", d.name);
        }
    }
}

/// Arbeitet Events ab, bis `done()` gilt (höchstens zwei Sekunden).
fn wait_until(done: impl Fn() -> bool) -> bool {
    let start = std::time::Instant::now();
    while !done() {
        if start.elapsed() > std::time::Duration::from_secs(2) {
            return false;
        }
        Application::process_events();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    true
}

fn scroll_view() {
    let window = RnclWindow::new("t");
    let mut scroll = RnclScrollView::new(&window);
    scroll.set_geometry(0, 0, 200, 100);
    let check = RnclCheckBox::new(scroll.content(), "unten");
    check.set_position(4, 400);
    scroll.set_content_size(0, 430);
    window.show();
    Application::process_events();

    assert!(scroll.content().widget().is_alive());
    assert!(scroll.content_size().height >= 430);
    // Breite 0 = Inhalt folgt dem sichtbaren Bereich (abzüglich Bildlaufleiste).
    assert!(scroll.content_size().width > 100);
    scroll.set_property("content_height", 500.into()).unwrap();
    Application::process_events();
    assert_eq!(scroll.property("content_height"), Some(500.into()));
    // Auf anderen Widgets ist der Inhalt tot statt einer Panik.
    assert!(!window.widget().scroll_content().is_alive());
}

fn dynamic_children() {
    let window = RnclWindow::new("t");
    window.show();
    Application::process_events();
    // Nach dem Anzeigen erzeugte Kinder müssen sofort sichtbar sein.
    let late = RnclLabel::new(&window, "später");
    assert!(late.is_visible());

    late.widget().delete_later();
    assert!(!late.is_visible());
    assert!(wait_until(|| !late.widget().is_alive()));
}

fn resize_and_shortcut() {
    let window = RnclWindow::new("t");
    let size = Rc::new(Cell::new((0, 0)));
    let s = size.clone();
    window.on_resized(move |w, h| s.set((w, h)));
    window.show();
    window.set_size(333, 222);
    Application::process_events();
    assert_eq!(size.get(), (333, 222));

    // Größe vor dem Anzeigen, mit Menü: der Inhalt bekommt sie ganz, auch wenn
    // GTK die Titelleiste selbst zeichnet (Windows, GNOME; hier mit GTK_CSD=1).
    let framed = RnclWindow::new("framed");
    framed.set_menu_bar(vec![(
        "Datei".into(),
        ruf::Menu::new().item("x", "X", None),
    )]);
    let inner = Rc::new(Cell::new((0, 0)));
    let i = inner.clone();
    framed.on_resized(move |w, h| i.set((w, h)));
    framed.set_size(320, 180);
    framed.show();
    assert!(
        wait_until(|| inner.get() == (320, 180)),
        "{:?}",
        inner.get()
    );
    framed.close();

    let allow = Rc::new(Cell::new(false));
    let a = allow.clone();
    window.on_close_requested(move || a.get());
    window.close();
    Application::process_events();
    assert!(window.is_visible(), "abgelehntes Schließen");
    allow.set(true);
    window.close();
    Application::process_events();
    assert!(!window.is_visible());

    assert!(window.add_shortcut("Ctrl+S", || {}));
    assert!(!window.add_shortcut("", || {}));
}

fn timer() {
    let fired = Rc::new(Cell::new(0));
    let timer = ruf::Timer::new();
    timer.set_single_shot(true);
    let f = fired.clone();
    timer.on_timeout(move || f.set(f.get() + 1));
    timer.start(5);
    assert!(timer.is_active());
    assert_eq!(timer.interval(), 5);
    assert!(wait_until(|| fired.get() == 1));
    assert!(!timer.is_active());

    let once = Rc::new(Cell::new(false));
    let o = once.clone();
    ruf::Timer::single_shot(1, move || o.set(true));
    assert!(wait_until(|| once.get()));
}

fn gui_sender() {
    let window = RnclWindow::new("t");
    let label = RnclLabel::new(&window, "");
    let received = Rc::new(RefCell::new(Vec::new()));
    let (l, r) = (label.clone(), received.clone());
    let sender = GuiSender::new(move |n: u32| {
        // Läuft im GUI-Thread: Widgets dürfen angefasst werden.
        l.set_text(&n.to_string());
        r.borrow_mut().push(n);
    });

    let workers: Vec<_> = (0..3)
        .map(|_| {
            let tx = sender.clone();
            std::thread::spawn(move || {
                for n in 0..10 {
                    assert!(tx.send(n));
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
    drop(sender);
    assert!(wait_until(|| received.borrow().len() == 30));
    // Reihenfolge je Thread bleibt erhalten; der letzte Wert ist eine 9.
    assert_eq!(label.text(), "9");

    // Panik im Handler wird abgefangen, der Sender bleibt benutzbar.
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    let sender = GuiSender::new(move |fail: bool| {
        c.set(c.get() + 1);
        assert!(!fail, "Testpanik");
    });
    sender.send(true);
    sender.send(false);
    assert!(wait_until(|| count.get() == 2));
}

fn text_area_code_editor() {
    let window = RnclWindow::new("t");
    let mut code = RnclTextArea::new(&window);
    code.set_text("[package]\nname = \"x\"\n# Kommentar");
    code.set_monospace(true);
    assert!(code.is_monospace());
    assert_eq!(code.property("monospace"), Some(true.into()));
    code.set_property("monospace", false.into()).unwrap();

    assert!(code.add_highlight_rule(r"^\s*\[.*\]", "#2e86c1", true));
    assert!(code.add_highlight_rule("#.*$", "gray", false));
    assert!(!code.add_highlight_rule("(", "red", false)); // ungültiges Muster
    assert!(!code.add_highlight_rule("x", "keine-farbe", false));
    code.clear_highlight_rules();

    let mut label = RnclLabel::new(&window, "lang");
    assert!(!label.is_word_wrap());
    label.set_property("word_wrap", true.into()).unwrap();
    assert!(label.is_word_wrap());

    code.set_marked_line(Some(1), "#ffdddd");
    code.goto_line(2);
    code.set_marked_line(None, "");
    code.set_marked_line(Some(99), "red"); // außerhalb: kein Absturz
    assert_eq!(code.text().lines().count(), 3);
}

fn canvas_shapes_and_input() {
    let window = RnclWindow::new("Zeichenfläche");
    let canvas = RnclCanvas::new(&window);
    canvas.set_geometry(0, 0, 200, 100);
    let shapes = vec![
        Shape::Rect {
            rect: Rect::new(10, 10, 80, 30),
            fill: Some(Color::rgb(240, 240, 240)),
            stroke: Some(Color::rgb(0, 0, 0)),
            radius: 4,
            dashed: false,
        },
        Shape::Text {
            x: 20,
            y: 16,
            text: "OK".into(),
            color: Color::rgb(0, 0, 0),
            size: 13,
            bold: false,
            italic: false,
            family: None,
        },
    ];
    canvas.set_shapes(shapes.clone());
    assert_eq!(canvas.shapes(), shapes);
    assert_eq!(canvas.widget().kind(), WidgetKind::Canvas);

    let seen: Rc<RefCell<Vec<MouseEvent>>> = Rc::default();
    let s = seen.clone();
    canvas.on_mouse(move |e| s.borrow_mut().push(e));
    let keys: Rc<RefCell<Vec<KeyEvent>>> = Rc::default();
    let k = keys.clone();
    canvas.on_key(move |e| k.borrow_mut().push(e));
    let click = MouseEvent {
        action: MouseAction::Pressed,
        x: 30,
        y: 20,
        button: 1,
        modifiers: ruf::Modifiers::default(),
    };
    canvas.widget().simulate_mouse(click);
    canvas.widget().simulate_key(KeyEvent {
        key: ruf::Key::Delete,
        modifiers: ruf::Modifiers::default(),
        text: None,
    });
    assert_eq!(seen.borrow().as_slice(), &[click]);
    assert_eq!(keys.borrow()[0].key, ruf::Key::Delete);

    // Texteingabe über die Eingabemethode (z. B. ^ + e = ê) – nur auf der
    // Zeichenfläche, nicht auf anderen Widgets.
    let typed: Rc<RefCell<String>> = Rc::default();
    let t = typed.clone();
    canvas.on_text_input(move |text| t.borrow_mut().push_str(&text));
    canvas.widget().simulate_text_input("ê");
    canvas.widget().simulate_text_input("@");
    assert_eq!(typed.borrow().as_str(), "ê@");
    canvas
        .widget()
        .set_input_cursor(ruf::Rect::new(10, 10, 8, 16));
    assert!(!RnclButton::new(&window, "x").widget().on_text_input(|_| {}));

    // Gemalt wird wirklich (Screenshot ist nicht leer).
    window.show();
    Application::process_events();
    let shot = std::env::temp_dir().join(format!("ruf-canvas-{}.png", std::process::id()));
    if canvas.widget().save_screenshot(&shot) {
        assert!(std::fs::metadata(&shot).unwrap().len() > 0);
        let _ = std::fs::remove_file(&shot);
    }
}

fn splitter() {
    let window = RnclWindow::new("Teiler");
    let splitter = RnclSplitter::new(&window, true);
    assert!(splitter.is_horizontal());
    let moves: Rc<RefCell<Vec<i32>>> = Rc::default();
    let m = moves.clone();
    splitter.on_dragged(move |delta| m.borrow_mut().push(delta));
    let event = |action, y, button| MouseEvent {
        action,
        x: 50,
        y,
        button,
        modifiers: ruf::Modifiers::default(),
    };
    let w = splitter.widget();
    // Bewegen ohne Drücken meldet nichts; gezogen wird relativ zum Druckpunkt.
    w.simulate_mouse(event(MouseAction::Moved, 10, 0));
    w.simulate_mouse(event(MouseAction::Pressed, 3, 1));
    w.simulate_mouse(event(MouseAction::Moved, 23, 0));
    w.simulate_mouse(event(MouseAction::Moved, -2, 0));
    w.simulate_mouse(event(MouseAction::Released, -2, 1));
    w.simulate_mouse(event(MouseAction::Moved, 40, 0));
    assert_eq!(moves.borrow().as_slice(), [20, -5]);
}

fn tree_view() {
    let window = RnclWindow::new("Baum");
    let tree = RnclTreeView::new(&window);
    tree.set_items(vec![
        TreeItem::new("main", "main")
            .with_child(TreeItem::new("main.ok", "ok_button"))
            .with_child(TreeItem::new("main.name", "name_edit")),
        TreeItem::new("services", "services")
            .with_child(TreeItem::new("services.pool", "db_pool"))
            .collapsed(),
    ]);
    assert_eq!(
        tree.visible_items(),
        ["main", "main.ok", "main.name", "services"]
    );

    let selections: Rc<RefCell<Vec<String>>> = Rc::default();
    let s = selections.clone();
    tree.on_selection_changed(move |id| s.borrow_mut().push(id));
    let activated: Rc<RefCell<Vec<String>>> = Rc::default();
    let a = activated.clone();
    tree.on_item_activated(move |id| a.borrow_mut().push(id));

    tree.select(Some("main.name"));
    assert_eq!(tree.selected().as_deref(), Some("main.name"));
    assert_eq!(selections.borrow().as_slice(), ["main.name"]);
    tree.widget().activate_tree_item();
    assert_eq!(activated.borrow().as_slice(), ["main.name"]);

    // Aufklappen zeigt Kinder, die Auswahl bleibt; gemeldet wird es auch.
    let toggled: Rc<RefCell<Vec<(String, bool)>>> = Rc::default();
    let t = toggled.clone();
    tree.on_item_toggled(move |id, open| t.borrow_mut().push((id, open)));
    assert!(tree.toggle("services"));
    assert_eq!(toggled.borrow().as_slice(), [("services".to_owned(), true)]);
    assert_eq!(tree.visible_items().len(), 5);
    assert_eq!(tree.selected().as_deref(), Some("main.name"));
    // Zuklappen des Elternknotens verbirgt die Auswahl: keine Auswahl mehr.
    assert!(tree.toggle("main"));
    assert_eq!(tree.visible_items(), ["main", "services", "services.pool"]);
    assert_eq!(tree.selected(), None);

    // Rechtsklick (die Zeile ist dann gewählt) meldet Kennung und Position.
    let context: Rc<RefCell<Vec<(String, i32, i32)>>> = Rc::default();
    let c = context.clone();
    tree.on_context_menu(move |id, x, y| c.borrow_mut().push((id, x, y)));
    tree.select(Some("services.pool"));
    let click = |button| MouseEvent {
        action: MouseAction::Pressed,
        x: 20,
        y: 40,
        button,
        modifiers: ruf::Modifiers::default(),
    };
    tree.widget().simulate_mouse(click(1));
    tree.widget().simulate_mouse(click(3));
    assert_eq!(
        context.borrow().as_slice(),
        [("services.pool".to_owned(), 20, 40)]
    );
}

fn menus() {
    let window = RnclWindow::new("Menüs");
    window.set_menu_bar(vec![
        (
            "Datei".into(),
            Menu::new()
                .item("file.open", "Öffnen …", Some("Ctrl+O"))
                .separator()
                .item("file.quit", "Beenden", Some("Ctrl+Q")),
        ),
        (
            "Bearbeiten".into(),
            Menu::new()
                .disabled_item("edit.undo", "Rückgängig")
                .submenu("Ausrichten", Menu::new().item("align.left", "Links", None)),
        ),
    ]);
    assert_eq!(window.widget().menu_bar().len(), 2);
    let chosen: Rc<RefCell<Vec<String>>> = Rc::default();
    let c = chosen.clone();
    window.on_menu(move |id| c.borrow_mut().push(id));
    window.widget().activate_menu_item("file.open");

    // Kürzel eines anderen Fensters übernehmen – außer den eigenen.
    let main = RnclWindow::new("Haupt");
    main.set_menu_bar(vec![(
        "Projekt".into(),
        Menu::new()
            .item("project.generate", "Code erzeugen", Some("Ctrl+G"))
            .item("file.save", "Speichern", Some("Ctrl+S"))
            .item("plain", "Ohne Kürzel", None),
    )]);
    let code = RnclWindow::new("Code");
    code.set_menu_bar(vec![(
        "Datei".into(),
        Menu::new().item("code.save", "Speichern", Some("Ctrl+S")),
    )]);
    assert_eq!(code.inherit_menu_shortcuts(&main), 1);
    assert_eq!(chosen.borrow().as_slice(), ["file.open"]);

    // Menüleiste ersetzen; der Inhalt bekommt weiter seine Größe.
    window.set_menu_bar(vec![(
        "Hilfe".into(),
        Menu::new().item("help.about", "Über", None),
    )]);
    let label = RnclLabel::new(&window, "Inhalt");
    label.set_position(10, 10);
    window.show();
    Application::process_events();
    assert!(label.widget().is_alive());
    // Kontextmenü an einem Kind öffnen und wieder schließen lassen.
    assert!(
        label
            .widget()
            .popup_menu(&Menu::new().item("ctx.copy", "Kopieren", None), 5, 5)
    );
    Application::process_events();
}

fn window_position() {
    let window = RnclWindow::new("Position");
    window.set_size(200, 100);
    // Vor dem Anzeigen: vorgemerkt (unter Wayland nicht möglich).
    if !window.set_screen_position(120, 80) {
        return;
    }
    window.show();
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(2) {
        Application::process_events();
        if window.screen_position() == Some(Point::new(120, 80)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(window.screen_position(), Some(Point::new(120, 80)));
    assert!(window.set_screen_position(300, 200));
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(2)
        && window.screen_position() != Some(Point::new(300, 200))
    {
        Application::process_events();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(window.screen_position(), Some(Point::new(300, 200)));
}

/// Die bevorzugte Größe hängt nicht von der zuletzt gesetzten Größe ab –
/// sonst wachsen Knöpfe, die "bevorzugt + Rand" gesetzt werden, bei jeder
/// Neuanordnung weiter.
fn adjust_size_is_stable() {
    let window = RnclWindow::new("Größe");
    let button = RnclButton::new(&window, "Mit Cargo prüfen");
    button.widget().adjust_size();
    let natural = button.size();
    for _ in 0..5 {
        button.set_size(natural.width + 200, natural.height);
        button.widget().adjust_size();
        assert_eq!(button.size(), natural);
    }
}

fn code_editor() {
    let window = RnclWindow::new("Code");
    let editor = RnclCodeEditor::new(&window);
    assert_eq!(editor.language(), "rust");
    let changes = Rc::new(Cell::new(0));
    let c = changes.clone();
    editor.on_text_changed(move |_| c.set(c.get() + 1));
    editor.set_text("fn main() {\n    println!(\"hi\");\n}\n");
    assert_eq!(editor.text(), "fn main() {\n    println!(\"hi\");\n}\n");
    assert!(changes.get() >= 1);

    editor.set_line_marks(vec![
        LineMark::new(2, MarkKind::Error, "cannot find macro"),
        LineMark::new(1, MarkKind::Warning, "unused"),
    ]);
    assert_eq!(editor.line_marks().len(), 2);
    editor.set_line_marks(Vec::new());
    assert!(editor.line_marks().is_empty());

    // Cursor und Vervollständigung: "pri" wird zu "println".
    editor.set_text("fn main() {\n    pri\n}\n");
    editor.set_cursor(2, 7);
    assert_eq!(editor.cursor(), (2, 7));
    editor.apply_completion("println");
    assert_eq!(editor.text(), "fn main() {\n    println\n}\n");
    assert_eq!(editor.cursor(), (2, 11));
    editor.show_completions(&[Completion {
        label: "len".into(),
        detail: Some("fn(&self) -> usize".into()),
        insert: "len".into(),
    }]);
    editor.show_completions(&[]);

    // Faltung: Bereiche aus den Klammern, Zustand folgt Bearbeitungen.
    editor.set_text("fn main() {\n    let v = [\n        1,\n    ];\n}\n");
    let starts: Vec<(usize, usize)> = editor.folds().iter().map(|f| (f.start, f.end)).collect();
    assert_eq!(starts, [(1, 5), (2, 4)]);
    editor.set_cursor(3, 4);
    editor.set_folded(2, true);
    assert!(editor.folds()[1].folded);
    assert_eq!(
        editor.cursor().0,
        2,
        "Cursor verlässt den gefalteten Bereich"
    );
    editor.set_cursor(1, 0);
    editor.apply_completion("// oben\n");
    assert_eq!(
        editor
            .folds()
            .iter()
            .map(|f| (f.start, f.folded))
            .collect::<Vec<_>>(),
        [(2, false), (3, true)],
        "Faltung wandert mit"
    );
    editor.goto_line(4);
    assert!(
        editor.folds().iter().all(|f| !f.folded),
        "Sprung klappt auf"
    );
    editor.set_all_folded(true);
    assert!(editor.folds().iter().all(|f| f.folded));
    editor.set_all_folded(false);
    assert!(editor.folds().iter().all(|f| !f.folded));

    editor.set_read_only(true);
    assert!(editor.is_read_only());
    editor.goto_line(3);
    editor.set_language("toml");
    assert_eq!(editor.language(), "toml");
    assert_eq!(editor.widget().kind(), WidgetKind::CodeEditor);
}

fn code_editor_debugging() {
    let window = RnclWindow::new("Debug");
    let code = RnclCodeEditor::new(&window);
    code.set_language("rust");
    code.set_text("fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\n");
    let marks = vec![
        BreakpointMark {
            line: 2,
            kind: BreakpointKind::Normal,
        },
        BreakpointMark {
            line: 3,
            kind: BreakpointKind::Log,
        },
    ];
    code.set_breakpoint_marks(marks.clone());
    assert_eq!(code.breakpoint_marks(), marks);
    code.set_execution_line(Some(2));
    assert_eq!(code.execution_line(), Some(2));
    Application::process_events();
    code.set_execution_line(None);
    code.set_execution_line(Some(99)); // außerhalb: kein Absturz
    assert_eq!(code.execution_line(), Some(99));

    let clicks: Rc<RefCell<Vec<(usize, u8)>>> = Rc::default();
    let c = clicks.clone();
    code.on_gutter_clicked(move |click| c.borrow_mut().push((click.line, click.button)));
    let click = |line, button| GutterClick {
        line,
        button,
        x: 5,
        y: 20,
    };
    code.widget().simulate_gutter_click(click(3, 1));
    code.widget().simulate_gutter_click(click(2, 3));
    assert_eq!(clicks.borrow().as_slice(), [(3, 1), (2, 3)]);
}

fn image_icon_and_splash_window() {
    let png: &[u8] = include_bytes!("red-4x2.png");
    let image = ruf::Image::from_bytes(png);
    assert_eq!(image.size(), Some(Size::new(4, 2)));
    assert_eq!(ruf::Image::from_bytes(&b"kein Bild"[..]).size(), None);

    let window = RnclWindow::new("Start");
    window.widget().set_window_decorated(false);
    let canvas = RnclCanvas::new(&window);
    canvas.set_geometry(0, 0, 40, 20);
    let shapes = vec![Shape::Image {
        rect: Rect::new(0, 0, 40, 20),
        image: image.clone(),
        fit: ruf::ImageFit::Contain,
    }];
    canvas.set_shapes(shapes.clone());
    assert_eq!(canvas.shapes(), shapes);
    // Knopf mit Bild: Text lässt sich weiter setzen und lesen.
    let button = RnclButton::new(&window, "");
    let icon = image.clone().with_display_size(16, 16);
    assert_eq!(icon.display_size(), Some(Size::new(16, 16)));
    button.widget().set_image(Some(&icon));
    button.set_text("Rot");
    assert_eq!(button.text(), "Rot");
    assert_eq!(button.widget().image(), Some(icon));
    button.widget().set_image(None);
    assert_eq!(button.text(), "Rot");
    window.show();
    Application::process_events();

    // Programmsymbol: liegt danach als Thema im Cache-Ordner.
    assert!(Application::set_icon("ruf-test-icon", &[(4, png)]));
    assert!(!Application::set_icon("ruf-test-icon", &[]));
    assert!(Application::screen_rect().is_some_and(|r| r.width > 0 && r.height > 0));
}

fn anchors() {
    let window = RnclWindow::new("Anker");
    window.set_size(400, 300);
    let panel = RnclPanel::new(&window);
    panel.set_geometry(10, 10, 380, 240);
    panel.set_anchors(Anchors::ALL);
    let field = RnclTextField::new(&panel);
    field.set_geometry(0, 0, 380, 30);
    field.set_anchors(Anchors::TOP_STRETCH);
    let ok = RnclButton::new(&window, "OK");
    ok.set_geometry(290, 260, 100, 30);
    ok.set_anchors(Anchors::BOTTOM_RIGHT);
    let fixed = RnclLabel::new(&window, "fest");
    fixed.set_geometry(10, 260, 100, 30);

    window.set_size(600, 500);
    assert_eq!(panel.geometry(), Rect::new(10, 10, 580, 440));
    assert_eq!(
        field.geometry(),
        Rect::new(0, 0, 580, 30),
        "Kind des Panels folgt mit"
    );
    assert_eq!(ok.geometry(), Rect::new(490, 460, 100, 30));
    assert_eq!(fixed.geometry(), Rect::new(10, 260, 100, 30));
    // Zurück auf die Ausgangsgröße: alles wie entworfen.
    window.set_size(400, 300);
    assert_eq!(ok.geometry(), Rect::new(290, 260, 100, 30));
    assert_eq!(field.geometry(), Rect::new(0, 0, 380, 30));
    // Neue Geometrie per Code wird der neue Bezug.
    ok.set_geometry(250, 250, 140, 40);
    window.set_size(500, 300);
    assert_eq!(ok.geometry(), Rect::new(350, 250, 140, 40));
    assert_eq!(ok.widget().anchors(), Anchors::BOTTOM_RIGHT);
}

fn label_elide() {
    let window = RnclWindow::new("Kürzen");
    let label = RnclLabel::new(&window, &"sehr/langer/pfad/".repeat(20));
    assert_eq!(label.widget().elide(), Elide::None);
    label.set_elide(Elide::Middle);
    assert_eq!(label.widget().elide(), Elide::Middle);
    label.set_geometry(0, 0, 120, 24);
    assert_eq!(label.geometry().width, 120);
}

fn dialog_default_folder() {
    assert_eq!(ruf::dialog::default_folder(), None);
    let dir = std::env::temp_dir();
    ruf::dialog::set_default_folder(Some(&dir));
    assert_eq!(ruf::dialog::default_folder(), Some(dir));
    // Ein fehlender Ordner zählt nicht.
    ruf::dialog::set_default_folder(Some(std::path::Path::new("/gibt/es/nicht")));
    assert_eq!(ruf::dialog::default_folder(), None);
    ruf::dialog::set_default_folder(None);
    // Automatisch: keine Fenster, sofortige Antworten.
    ruf::dialog::set_automatic(Some(true));
    assert!(ruf::dialog::confirm(None, "Frage", "Ja?"));
    assert_eq!(ruf::dialog::input(None, "Eingabe", "Name", "x"), None);
    ruf::dialog::information(None, "Hinweis", "nur stderr");
    ruf::dialog::set_automatic(Some(false));
    assert!(!ruf::dialog::confirm(None, "Frage", "Ja?"));
    assert_eq!(ruf::dialog::choose_folder(None, "Ordner"), None);
    ruf::dialog::set_automatic(None);
}

fn context_menu_signal() {
    let window = RnclWindow::new("t");
    let button = RnclButton::new(&window, "Knopf");
    let seen = std::rc::Rc::new(std::cell::Cell::new(None));
    let s = seen.clone();
    assert!(
        button
            .widget()
            .on_context_menu(move |x, y| s.set(Some((x, y))))
    );
    button.widget().simulate_context_menu(5, 7);
    assert_eq!(seen.get(), Some((5, 7)));
    // Code-Editor: eigene Einträge, ohne Markierung kein Text.
    let editor = RnclCodeEditor::new(&window);
    editor.set_text("fn main() {}");
    assert!(editor.set_extra_menu(&Menu::new().item("x.snippet", "Als Snippet speichern", None)));
    assert_eq!(editor.selected_text(), None);
    // Ablegen auf einem Fenster, Ziehen ohne Ablageziel.
    let dropped = std::rc::Rc::new(std::cell::RefCell::new(None));
    let d = dropped.clone();
    assert!(window.widget().on_drop(move |e| *d.borrow_mut() = e.text));
    window.widget().simulate_drop(ruf::DropEvent {
        action: ruf::DropAction::Drop,
        x: 1,
        y: 2,
        text: Some("freya-view:x".into()),
    });
    assert_eq!(dropped.borrow().as_deref(), Some("freya-view:x"));
    let cancelled = std::rc::Rc::new(std::cell::Cell::new(false));
    let c = cancelled.clone();
    button.widget().set_drag_text("freya-view:x");
    assert!(button.widget().on_drag_cancelled(move || c.set(true)));
    button.widget().simulate_drag_cancelled();
    assert!(cancelled.get());
}

/// Die Test-PNG als Datei (für `set_file`).
fn png_file(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("rncl-{}-{name}", std::process::id()));
    std::fs::write(&path, include_bytes!("red-4x2.png")).unwrap();
    path
}

fn image_box() {
    let window = RnclWindow::new("t");
    let mut photo = RnclImageBox::new(&window);
    assert_eq!(photo.size(), Size::new(96, 96));
    assert_eq!(photo.fit(), ImageFit::Contain);

    let file = png_file("photo.png");
    photo.set_file(&file).unwrap();
    assert_eq!(photo.file(), file.display().to_string());
    assert_eq!(photo.image().and_then(|i| i.size()), Some(Size::new(4, 2)));
    // Gamma und Deckkraft gehen als getöntes Bild ans Widget.
    photo.set_gamma(1.5);
    photo.set_opacity(0.5);
    assert_eq!(
        photo.widget().image().and_then(|i| i.tone()),
        Some((1.5, 0.5))
    );
    assert!(photo.set_file("/gibt/es/nicht.png").is_err());
    assert!(photo.image().is_none());

    // Eigenschaften (Gamma in Hundertsteln, Deckkraft in Prozent).
    photo
        .set_property("file", file.display().to_string().into())
        .unwrap();
    photo
        .set_property("fit", "Cover".to_owned().into())
        .unwrap();
    photo.set_property("gamma", 200.into()).unwrap();
    photo.set_property("opacity", 80.into()).unwrap();
    assert_eq!(photo.fit(), ImageFit::Cover);
    assert_eq!(photo.property("gamma"), Some(200.into()));
    assert_eq!(photo.property("opacity"), Some(80.into()));
    assert!(matches!(
        photo.set_property("fit", "Zoom".to_owned().into()),
        Err(PropertyError::InvalidValue { .. })
    ));

    let clicks = Rc::new(Cell::new(0));
    let c = clicks.clone();
    photo.on_clicked(move || c.set(c.get() + 1));
    assert!(photo.widget().click());
    assert_eq!(clicks.get(), 1);
    window.show();
    Application::process_events();
    let _ = std::fs::remove_file(file);
}

fn image_scroll_box() {
    let window = RnclWindow::new("t");
    let mut gallery = RnclImageScrollBox::new(&window);
    assert_eq!(gallery.layout(), GalleryLayout::Grid);
    assert_eq!(gallery.thumb_size(), Size::new(96, 96));

    let a = png_file("a.png");
    let b = png_file("b.png");
    let failed = gallery.set_files(&[a.as_path(), std::path::Path::new("/fehlt.png"), b.as_path()]);
    assert_eq!(failed, ["/fehlt.png"]);
    assert_eq!(gallery.count(), 3);
    assert_eq!(gallery.current_index(), -1);

    let selected = Rc::new(Cell::new(-2));
    let s = selected.clone();
    gallery.on_current_index_changed(move |index| s.set(index));
    gallery.set_current_index(2);
    assert_eq!(selected.get(), 2);
    assert_eq!(gallery.current_file(), Some(b.display().to_string()));
    gallery.set_current_index(-1);
    assert_eq!(selected.get(), -1);

    gallery
        .set_property("layout", "Horizontal".to_owned().into())
        .unwrap();
    gallery.set_property("thumb_width", 48.into()).unwrap();
    gallery.set_property("spacing", 4.into()).unwrap();
    assert_eq!(gallery.layout(), GalleryLayout::Horizontal);
    assert_eq!(gallery.thumb_size(), Size::new(48, 96));
    assert_eq!(gallery.spacing(), 4);
    assert!(
        gallery
            .set_property("layout", "Kreis".to_owned().into())
            .is_err()
    );
    // Neue Bilder heben die Auswahl auf.
    gallery.set_current_index(0);
    gallery.set_files(&[a.as_path()]);
    assert_eq!(gallery.current_index(), -1);
    assert_eq!(
        gallery.property("images"),
        Some(vec![a.display().to_string()].into())
    );
    window.show();
    Application::process_events();
    for f in [a, b] {
        let _ = std::fs::remove_file(f);
    }
}

fn customers() -> Vec<Row> {
    let row = |id: &str, nr: &str, name: &str, open: &str| {
        Row::new(id, vec![nr.into(), name.into(), open.into()])
    };
    vec![
        row("u1", "10001", "Zander GmbH", "10,00 €"),
        row("u2", "10002", "Ärztehaus Süd", "9,00 €"),
        row("u3", "10003", "Bäckerei Schäfer", "1.234,56 €"),
        row("u4", "10004", "Albrecht", "").with_color(Color::rgb(0x99, 0x99, 0x99)),
    ]
}

fn table() {
    let window = RnclWindow::new("Tabelle");
    let table = RnclTable::new(&window);
    table.set_geometry(0, 0, 400, 200);
    assert_eq!(table.widget().class_name(), "GtkColumnView");
    table.set_columns(vec![
        Column::new("nr", "Kd.-Nr.").width(80).align(Align::Right),
        Column::new("name", "Name").width(220).stretch(),
        Column::new("offen", "Offen")
            .width(100)
            .align(Align::Right)
            .sort(SortKind::Number),
    ]);
    table.set_rows(customers());
    assert_eq!(table.row_count(), 4);
    assert_eq!(table.column_index("offen"), Some(2));
    assert_eq!(table.visible_rows(), ["u1", "u2", "u3", "u4"]);
    assert_eq!(table.row("u3").unwrap().cell(1), "Bäckerei Schäfer");

    let selections: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
    let s = selections.clone();
    table.on_selection_changed(move |id| s.borrow_mut().push(id));
    let activated: Rc<RefCell<Vec<String>>> = Rc::default();
    let a = activated.clone();
    table.on_row_activated(move |id| a.borrow_mut().push(id));

    // Beträge numerisch, leere Zellen am Ende – in beiden Richtungen.
    table.sort_by(2, SortOrder::Ascending);
    assert_eq!(table.visible_rows(), ["u2", "u1", "u3", "u4"]);
    table.widget().simulate_table_sort(2, SortOrder::Descending);
    assert_eq!(table.sort(), Some((2, SortOrder::Descending)));
    assert_eq!(table.visible_rows(), ["u3", "u1", "u2", "u4"]);
    // Text in deutscher Reihenfolge: Ä wie A.
    table.sort_by(1, SortOrder::Ascending);
    assert_eq!(table.visible_rows(), ["u4", "u2", "u3", "u1"]);

    // Die Auswahl hängt an der Kennung: sie bleibt beim Umsortieren und Neuladen.
    table.select(Some("u3"));
    assert_eq!(table.selected().as_deref(), Some("u3"));
    table.clear_sort();
    assert_eq!(table.visible_rows(), ["u1", "u2", "u3", "u4"]);
    assert_eq!(table.selected().as_deref(), Some("u3"));
    table.set_rows(customers().into_iter().rev().collect());
    assert_eq!(table.selected().as_deref(), Some("u3"));
    table.widget().activate_tree_item();
    assert_eq!(activated.borrow().as_slice(), ["u3"]);

    // Filtern entfernt die gewählte Zeile: keine Auswahl, gemeldet als None.
    table.set_rows(customers().into_iter().filter(|r| r.id != "u3").collect());
    assert_eq!(table.selected(), None);
    assert_eq!(
        selections.borrow().as_slice(),
        [Some("u3".to_owned()), None]
    );

    // Typeahead in der sortierten (sonst ersten) Spalte.
    table.sort_by(1, SortOrder::Ascending);
    table.widget().simulate_typeahead("är");
    assert_eq!(table.selected().as_deref(), Some("u2"));
    table.widget().simulate_typeahead("z");
    assert_eq!(table.selected().as_deref(), Some("u1"));

    // Rechtsklick meldet die gewählte Zeile und die Position.
    let context: Rc<RefCell<Vec<(String, i32, i32)>>> = Rc::default();
    let c = context.clone();
    table.on_context_menu(move |id, x, y| c.borrow_mut().push((id, x, y)));
    table.widget().simulate_mouse(MouseEvent {
        action: MouseAction::Pressed,
        x: 30,
        y: 50,
        button: 3,
        modifiers: ruf::Modifiers::default(),
    });
    assert_eq!(context.borrow().as_slice(), [("u1".to_owned(), 30, 50)]);

    // Weniger Spalten: die Sortierung nach der weggefallenen fällt weg.
    table.sort_by(2, SortOrder::Ascending);
    table.set_columns(vec![Column::new("nr", "Kd.-Nr.")]);
    assert_eq!(table.sort(), None);
    // Unbekannte Spalten und Kennungen ändern nichts.
    table.sort_by(5, SortOrder::Ascending);
    assert_eq!(table.sort(), None);
    table.select(Some("gibt es nicht"));
    assert_eq!(table.selected(), None);
}

/// Zehntausende Zeilen: Füllen, Sortieren und Auswählen bleiben schnell,
/// weil nur die sichtbaren Zeilen Widgets bekommen.
fn table_many_rows() {
    let window = RnclWindow::new("Viele Zeilen");
    window.set_size(500, 300);
    let table = RnclTable::new(&window);
    table.set_geometry(0, 0, 500, 300);
    table.set_columns(vec![
        Column::new("nr", "Nr.")
            .align(Align::Right)
            .sort(SortKind::Number),
        Column::new("datum", "Datum").sort(SortKind::Date),
        Column::new("betrag", "Betrag")
            .align(Align::Right)
            .sort(SortKind::Number),
    ]);
    let rows: Vec<Row> = (0..50_000u32)
        .map(|i| {
            let cents = (i * 7919) % 1_000_000;
            Row::new(
                format!("id-{i}"),
                vec![
                    i.to_string(),
                    format!("{:02}.{:02}.2026", i % 28 + 1, i % 12 + 1),
                    format!("{},{:02} €", cents / 100, cents % 100),
                ],
            )
            .sort_key(2, cents)
        })
        .collect();
    window.show();
    let start = std::time::Instant::now();
    table.set_rows(rows);
    table.sort_by(2, SortOrder::Descending);
    table.select(Some("id-25000"));
    let elapsed = start.elapsed();
    // Zeichnen lassen (die sichtbaren Zeilen entstehen erst jetzt).
    Application::process_events();
    assert_eq!(table.row_count(), 50_000);
    assert_eq!(table.selected().as_deref(), Some("id-25000"));
    // Absteigend nach dem Sortierschlüssel (Cent), nicht nach dem Text.
    let cents = |id: &str| -> u32 {
        table.row(id).unwrap().sort_keys[2]
            .as_deref()
            .unwrap()
            .parse()
            .unwrap()
    };
    let shown = table.visible_rows();
    assert!(
        shown
            .windows(2)
            .take(500)
            .all(|w| cents(&w[0]) >= cents(&w[1]))
    );
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "50.000 Zeilen brauchten {elapsed:?}"
    );
    println!("  50.000 Zeilen füllen, sortieren, wählen: {elapsed:?}");
    window.hide();
}

/// Zeilen per Ziehen umordnen: nur eingeschaltet und ohne Sortierung; die
/// Tabelle verschiebt selbst, wählt die Zeile und meldet Kennung und Stelle.
fn table_reorder() {
    let window = RnclWindow::new("Positionen");
    let table = RnclTable::new(&window);
    table.set_columns(vec![
        Column::new("pos", "Pos.").sort(SortKind::None),
        Column::new("text", "Artikel"),
    ]);
    let rows = ["a", "b", "c", "d"]
        .iter()
        .enumerate()
        .map(|(i, id)| Row::new(id, vec![(i + 1).to_string(), id.to_uppercase()]))
        .collect();
    table.set_rows(rows);
    let moved: Rc<RefCell<Vec<(String, usize)>>> = Rc::default();
    let m = moved.clone();
    table.on_row_moved(move |id, to| m.borrow_mut().push((id, to)));

    // Aus: nichts passiert.
    table.widget().simulate_table_row_move(0, 2);
    assert_eq!(table.visible_rows(), ["a", "b", "c", "d"]);

    table.set_reorderable(true);
    assert!(table.is_reorderable());
    table.widget().simulate_table_row_move(0, 2);
    assert_eq!(table.visible_rows(), ["b", "c", "a", "d"]);
    assert_eq!(table.selected().as_deref(), Some("a"));
    table.widget().simulate_table_row_move(3, 0);
    assert_eq!(table.visible_rows(), ["d", "b", "c", "a"]);
    assert_eq!(
        moved.borrow().as_slice(),
        [("a".to_owned(), 2), ("d".to_owned(), 0)]
    );

    // Sortiert: Ziehen wirkt nicht; ohne Sortierung wieder.
    table.sort_by(1, SortOrder::Ascending);
    table.widget().simulate_table_row_move(0, 1);
    assert_eq!(moved.borrow().len(), 2);
    table.clear_sort();
    table.widget().simulate_table_row_move(0, 1);
    assert_eq!(table.visible_rows(), ["b", "d", "c", "a"]);
    // Ungültige Stellen ändern nichts.
    table.widget().simulate_table_row_move(9, 0);
    table.widget().simulate_table_row_move(1, 1);
    assert_eq!(moved.borrow().len(), 3);
}
