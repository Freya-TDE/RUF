//! Backend für Linux/BSD: GTK 4 über `gtk4-rs`.
//!
//! Absolute Positionierung über einen eigenen Container `RufFixed`
//! (Unterklasse von `GtkFixed`), der seine zugeteilte Größe an den Kern
//! meldet – damit funktionieren `on_resized` und Layouts in Fenstern,
//! Registerkarten-Seiten und Scrollbereichen.
//!
//! Hinweis: GTK-Steuerelemente werden nie kleiner als ihre natürliche
//! Größe; `set_size` wirkt als Mindestgröße. Fensterpositionen kann GTK 4
//! nicht setzen – das Modul `position` erledigt es nativ (X11, Win32,
//! macOS); unter Wayland ist es nicht möglich.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, pango};
use gtk4 as gtk;
use sourceview5::prelude::*;

use super::{Backend, MessageKind};
use crate::app::ColorScheme;
use crate::canvas::{Image, ImageFit, KeyEvent, Modifiers, MouseAction, MouseEvent, Shape};
use crate::code::{
    BreakpointKind, BreakpointMark, Completion, DiffKind, DiffMark, Fold, GutterClick, LineMark,
    MarkKind, fold_regions, folds_language,
};
use crate::core::{self, Id, Notify, WidgetKind};
use crate::dialog::FileFilter;
use crate::geometry::Point;
use crate::geometry::{Rect, Size};
use crate::menu::{Menu, MenuBar, MenuEntry};
use crate::style::{Color, Style};
use crate::table::{Align, Column, Row, SortKind, SortOrder};
use crate::text::{Key, KeySpec, Span, looks_like_markup, markup_to_pango};
use crate::tree::TreeRow;

// --- RufFixed: Container mit absoluter Platzierung und Größenmeldung -----------------

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct RufFixed {
        pub id: Cell<Id>,
        pub last: Cell<(i32, i32)>,
        /// Kinder mit Position, in Zeichenreihenfolge.
        pub children: RefCell<Vec<(gtk::Widget, i32, i32)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RufFixed {
        const NAME: &'static str = "RufFixed";
        type Type = super::RufFixed;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for RufFixed {
        fn dispose(&self) {
            for (child, _, _) in self.children.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for RufFixed {
        // Der Inhalt bestimmt nicht die Mindestgröße – Fenster lassen sich
        // kleiner ziehen als ihr Inhalt (wie bei klassischen Toolkits).
        // Eine Mindestgröße per `set_size_request` gilt trotzdem.
        fn measure(&self, _orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            for (child, x, y) in self.children.borrow().iter() {
                if !child.should_layout() {
                    continue;
                }
                // Angeforderte Größe, aber nie kleiner als das Minimum des Toolkits.
                let (request_w, request_h) = child.size_request();
                let (min_w, nat_w, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
                let w = if request_w > 0 {
                    min_w.max(request_w)
                } else {
                    nat_w
                };
                let (min_h, nat_h, _, _) = child.measure(gtk::Orientation::Vertical, w);
                let h = if request_h > 0 {
                    min_h.max(request_h)
                } else {
                    nat_h
                };
                child.size_allocate(&gtk::Allocation::new(*x, *y, w, h), -1);
            }
            let id = self.id.get();
            // Windows: solange ein Menü der Menüleiste offen ist, bekommt die Leiste mehr
            // Höhe und der Inhalt weniger. Diese Größe nicht melden – sonst merkte sich das
            // Programm die kleinere Höhe (Beenden über das Menü speicherte sie) und ließe
            // das Fenster auf seine Mindesthöhe nachwachsen.
            if menu_open(&self.obj()) {
                return;
            }
            if let Some(requested) = REQUESTED_SIZES.with(|r| r.borrow_mut().remove(&id)) {
                learn_size_offset(&self.obj(), id, requested, (width, height));
            }
            if self.last.replace((width, height)) != (width, height) {
                // Nicht während der Größenverteilung umbauen: erst danach melden.
                glib::idle_add_local_once(move || {
                    core::notify(id, Notify::Resized(Size::new(width, height)));
                });
            }
        }
    }
}

glib::wrapper! {
    pub struct RufFixed(ObjectSubclass<imp::RufFixed>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl RufFixed {
    fn new(id: Id) -> Self {
        let fixed: Self = glib::Object::new();
        fixed.imp().id.set(id);
        fixed
    }

    fn put(&self, child: &impl IsA<gtk::Widget>, x: i32, y: i32) {
        child.set_parent(self);
        self.imp()
            .children
            .borrow_mut()
            .push((child.clone().upcast(), x, y));
        self.queue_allocate();
    }

    fn move_(&self, child: &impl IsA<gtk::Widget>, x: i32, y: i32) {
        let child = child.as_ref();
        if let Some(entry) = self
            .imp()
            .children
            .borrow_mut()
            .iter_mut()
            .find(|(c, _, _)| c == child)
        {
            entry.1 = x;
            entry.2 = y;
        }
        self.queue_allocate();
    }

    fn remove(&self, child: &impl IsA<gtk::Widget>) {
        let child = child.as_ref();
        self.imp()
            .children
            .borrow_mut()
            .retain(|(c, _, _)| c != child);
        child.unparent();
        self.queue_allocate();
    }

    fn child_position(&self, child: &impl IsA<gtk::Widget>) -> (i32, i32) {
        let child = child.as_ref();
        self.imp()
            .children
            .borrow()
            .iter()
            .find(|(c, _, _)| c == child)
            .map(|(_, x, y)| (*x, *y))
            .unwrap_or_default()
    }
}

/// Der `RufFixed`, in dem ein Widget liegt.
fn parent_fixed(widget: &gtk::Widget) -> Option<RufFixed> {
    widget.parent().and_then(|p| p.downcast::<RufFixed>().ok())
}

// --- Native Verweise --------------------------------------------------------------------

/// Typisierter Zugriff auf das eigentliche Steuerelement.
#[derive(Clone)]
pub enum Inner {
    Window(gtk::Window),
    Container,
    Group(gtk::Frame),
    Button(gtk::Button),
    Label(gtk::Label),
    Entry(gtk::Entry),
    Check(gtk::CheckButton),
    Text {
        view: gtk::TextView,
        placeholder: gtk::Label,
    },
    /// Auswahlliste mit freier Eingabe (Eingabefeld + Vorschlagsliste).
    Combo(Suggest),
    /// Auswahlliste ohne freie Eingabe. (`GtkComboBox` ist seit GTK 4.10
    /// veraltet und öffnet sich unter macOS nach der Auswahl erneut.)
    Drop {
        drop: gtk::DropDown,
        model: gtk::StringList,
        /// Hinweistexte der Einträge in der aufgeklappten Liste.
        tips: Rc<RefCell<Vec<String>>>,
    },
    List(gtk::ListBox),
    Spin(gtk::SpinButton),
    Scale(gtk::Scale),
    Progress {
        bar: gtk::ProgressBar,
        state: Rc<ProgressState>,
    },
    Tabs(gtk::Notebook),
    Scroll {
        content: RufFixed,
    },
    Canvas {
        area: gtk::DrawingArea,
        shapes: Rc<RefCell<Vec<Shape>>>,
        keys: gtk::EventControllerKey,
        input: gtk::IMMulticontext,
    },
    Tree(gtk::ListBox),
    Table(Rc<TableState>),
    Code(sourceview5::View),
    Picture(gtk::Picture),
    Gallery {
        flow: gtk::FlowBox,
        scroll: gtk::ScrolledWindow,
        state: Rc<RefCell<GalleryState>>,
    },
}

/// Was eine Galerie zeigt; bei jeder Änderung werden die Bilder neu gebaut.
#[derive(Default)]
pub struct GalleryState {
    images: Vec<Image>,
    fit: ImageFit,
    gallery: crate::Gallery,
}

/// Tabelle: `GtkColumnView` über einer Liste der Zeilen. Die Ansicht ist
/// virtualisiert (nur sichtbare Zeilen haben Widgets); sortiert wird im Kern,
/// die Spalten tragen nur eine Sortierung, die nichts tut, damit GTK den Pfeil
/// im Kopf zeigt und Klicks meldet.
pub struct TableState {
    view: gtk::ColumnView,
    store: gio::ListStore,
    selection: gtk::SingleSelection,
    scroll: gtk::ScrolledWindow,
    /// Getippte Zeichen (Typeahead) und der Zeitgeber, der sie wieder leert.
    typed: RefCell<(String, Option<glib::SourceId>)>,
    /// Ausstehendes Wiederherstellen der Scrollposition nach neuen Zeilen.
    restore: RefCell<Option<glib::SourceId>>,
}

/// Pause, nach der Tippen in der Tabelle eine neue Suche beginnt.
const TYPEAHEAD_PAUSE: Duration = Duration::from_millis(1000);

#[derive(Default)]
pub struct ProgressState {
    range: Cell<(i32, i32)>,
    value: Cell<i32>,
    pulse: RefCell<Option<glib::SourceId>>,
}

/// Ein GTK-Steuerelement samt Container für Kinder.
#[derive(Clone)]
pub struct GtkNative {
    id: Id,
    /// Das, was im Elternteil platziert wird (bzw. das Fenster).
    outer: gtk::Widget,
    /// Hier kommen Kinder hinein (Fenster, Panel, Gruppe, Seite, Scroll-Inhalt).
    fixed: Option<RufFixed>,
    inner: Inner,
}

// --- Globaler Zustand des Backends -----------------------------------------------------

thread_local! {
    /// Zähler für eindeutige Aktionsgruppen der Zusatz-Kontextmenüs.
    static EXTRA_MENUS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static LOOPS: RefCell<Vec<glib::MainLoop>> = const { RefCell::new(Vec::new()) };
    static TIMERS: RefCell<HashMap<u64, glib::SourceId>> = RefCell::new(HashMap::new());
    static STYLES: RefCell<(Option<gtk::CssProvider>, HashMap<Id, String>)> = RefCell::new((None, HashMap::new()));
    /// Erstes Optionsfeld je Container – GTK gruppiert Optionsfelder ausdrücklich.
    /// Tastenkürzel der Menüleiste je Fenster (werden beim Ersetzen entfernt).
    static MENU_SHORTCUTS: RefCell<HashMap<Id, gtk::ShortcutController>> = RefCell::new(HashMap::new());
    /// Offene Kontextmenüs – sie hängen an einem Widget und müssen vor ihm gehen.
    /// Kontextmenüs, eines je Anker-Widget. Sie werden wiederverwendet statt
    /// nach dem Schließen freigegeben: Unter macOS hält GDK nach dem Schließen
    /// noch den Mauszeiger „über“ dem Popover; ein freigegebenes Popover führt
    /// dann zum Absturz in `gtk_synthesize_crossing_events` (vgl. GTK #5190).
    static CONTEXT_MENUS: RefCell<Vec<(glib::WeakRef<gtk::Widget>, gtk::PopoverMenu)>> = const { RefCell::new(Vec::new()) };
    /// Vorschlagslisten, eine je Code-Editor (aus demselben Grund wiederverwendet).
    static COMPLETIONS: RefCell<Vec<(glib::WeakRef<sourceview5::View>, gtk::Popover)>> = const { RefCell::new(Vec::new()) };
    /// Hell/Dunkel folgt dem System, bis das Programm es festlegt.
    static FOLLOW_SYSTEM: Cell<bool> = const { Cell::new(true) };
    /// Vorgemerkte Fensterpositionen (angewendet, sobald das Fenster erscheint).
    static PENDING_POSITIONS: RefCell<HashMap<Id, (i32, i32)>> = RefCell::new(HashMap::new());
    /// Fenster, die nicht maximiert werden dürfen.
    static NOT_MAXIMIZABLE: RefCell<std::collections::HashSet<Id>> =
        RefCell::new(std::collections::HashSet::new());
    /// Fenster, die RUF gerade selbst maximiert (kein erneutes Nachfragen).
    static MAXIMIZE_PASSED: RefCell<std::collections::HashSet<Id>> =
        RefCell::new(std::collections::HashSet::new());
    /// Lage sichtbarer Fenster vor einer Größenänderung, bis sie geprüft ist.
    static KEEP_POSITIONS: RefCell<HashMap<Id, Point>> = RefCell::new(HashMap::new());
    /// Angeforderte Inhaltsgröße eines noch nicht sichtbaren Fensters, bis die
    /// erste Zuteilung danach geprüft ist (siehe [`size_offset`]).
    static REQUESTED_SIZES: RefCell<HashMap<Id, (i32, i32)>> = RefCell::new(HashMap::new());
    /// Gelernter Versatz je Fenster: so viel mehr fordert RUF an, damit der
    /// Inhalt die gewünschte Größe bekommt.
    static SIZE_OFFSETS: RefCell<HashMap<Id, (i32, i32)>> = RefCell::new(HashMap::new());
    static RADIO_GROUPS: RefCell<Vec<(glib::WeakRef<gtk::Widget>, glib::WeakRef<gtk::CheckButton>)>> = const { RefCell::new(Vec::new()) };
}

pub struct Gtk;

fn notify(id: Id, event: Notify) {
    core::notify(id, event);
}

fn place(child: &gtk::Widget, parent: Option<&GtkNative>) {
    if let Some(fixed) = parent.and_then(|p| p.fixed.as_ref()) {
        fixed.put(child, 0, 0);
    }
}

fn window_of(native: &GtkNative) -> Option<gtk::Window> {
    match &native.inner {
        Inner::Window(w) => Some(w.clone()),
        _ => native
            .outer
            .root()
            .and_then(|r| r.downcast::<gtk::Window>().ok()),
    }
}

/// Lässt GTK arbeiten, bis `done()` gilt (höchstens `limit`).
fn pump_until(limit: Duration, done: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    let context = glib::MainContext::default();
    while !done() && start.elapsed() < limit {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn radio_group_for(parent: &gtk::Widget, radio: &gtk::CheckButton) {
    RADIO_GROUPS.with(|groups| {
        let mut groups = groups.borrow_mut();
        groups.retain(|(k, v)| k.upgrade().is_some() && v.upgrade().is_some());
        let first = groups
            .iter()
            .find(|(k, _)| k.upgrade().as_ref() == Some(parent))
            .and_then(|(_, v)| v.upgrade());
        match first {
            Some(first) => radio.set_group(Some(&first)),
            None => groups.push((parent.downgrade(), radio.downgrade())),
        }
    });
}

fn accelerator(key: &KeySpec) -> String {
    let mut accel = String::new();
    // `Ctrl+…` gilt auf dem Mac als `Cmd+…`. Ausdrücklich `<Meta>` (Befehlstaste):
    // `<Primary>` ist in GTK 4.24 auch unter macOS Control (⌘Q beendete nicht,
    // Control+Q schon). Control bleibt so für Terminal und Code frei (^C).
    if key.ctrl {
        accel.push_str(if cfg!(target_os = "macos") {
            "<Meta>"
        } else {
            "<Primary>"
        });
    }
    if key.shift {
        accel.push_str("<Shift>");
    }
    if key.alt {
        accel.push_str("<Alt>");
    }
    if key.meta {
        // Befehlstaste (macOS) bzw. Super-/Windows-Taste.
        accel.push_str(if cfg!(target_os = "macos") {
            "<Meta>"
        } else {
            "<Super>"
        });
    }
    accel.push_str(&match &key.key {
        // Satzzeichen brauchen ihren Keysym-Namen (`,` → `comma`).
        // SAFETY: jeder Wert von `unicode_to_keyval` ist ein gültiger Keyval.
        Key::Char(c) => unsafe {
            <gdk::Key as glib::translate::FromGlib<u32>>::from_glib(gdk::unicode_to_keyval(
                u32::from(*c),
            ))
        }
        .name()
        .map_or_else(|| c.to_string(), |n| n.to_string()),
        Key::F(n) => format!("F{n}"),
        Key::Enter => "Return".into(),
        Key::Escape => "Escape".into(),
        Key::Tab => "Tab".into(),
        Key::Delete => "Delete".into(),
        Key::Insert => "Insert".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "Page_Up".into(),
        Key::PageDown => "Page_Down".into(),
        Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Backspace => "BackSpace".into(),
        Key::Space => "space".into(),
    });
    accel
}

fn update_progress(bar: &gtk::ProgressBar, state: &ProgressState) {
    let (min, max) = state.range.get();
    let busy = min == 0 && max == 0;
    let mut pulse = state.pulse.borrow_mut();
    if busy {
        if pulse.is_none() {
            let weak = bar.downgrade();
            *pulse = Some(glib::timeout_add_local(
                Duration::from_millis(100),
                move || match weak.upgrade() {
                    Some(bar) => {
                        bar.pulse();
                        glib::ControlFlow::Continue
                    }
                    None => glib::ControlFlow::Break,
                },
            ));
        }
    } else {
        if let Some(id) = pulse.take() {
            id.remove();
        }
        let span = f64::from(max - min).max(1.0);
        bar.set_fraction(f64::from(state.value.get() - min) / span);
    }
}

fn text_buffer(native: &GtkNative) -> Option<(gtk::TextView, gtk::TextBuffer)> {
    match &native.inner {
        Inner::Text { view, .. } => Some((view.clone(), view.buffer())),
        Inner::Code(view) => Some((view.clone().upcast(), view.buffer())),
        _ => None,
    }
}

/// Eingabefeld mit Vorschlagsliste – Ersatz für das veraltete
/// `GtkComboBoxText` mit Eingabe (nach dem Vorbild aus `gtk4-demo`,
/// „Lists → Selections“). Wie dort: Tippen setzt die Auswahl auf -1, die
/// Wahl aus der Liste übernimmt Text und Index.
#[derive(Clone)]
pub struct Suggest {
    root: gtk::Box,
    entry: gtk::Entry,
    list: gtk::ListBox,
    popover: gtk::Popover,
    items: Rc<RefCell<Vec<String>>>,
    current: Rc<Cell<i32>>,
    /// Während der Text aus der Liste übernommen wird: Index nicht zurücksetzen.
    choosing: Rc<Cell<bool>>,
}

impl Suggest {
    fn new(id: Id) -> Self {
        let entry = gtk::Entry::new();
        entry.set_hexpand(true);
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.set_activate_on_single_click(true);
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_child(Some(&list));
        scroll.set_propagate_natural_height(true);
        scroll.set_max_content_height(260);
        scroll.set_min_content_width(160);
        let popover = gtk::Popover::new();
        popover.set_child(Some(&scroll));
        popover.set_has_arrow(false);
        let button = gtk::MenuButton::new();
        button.set_popover(Some(&popover));
        button.set_icon_name("pan-down-symbolic");
        button.set_focusable(false);
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.add_css_class("linked");
        root.append(&entry);
        root.append(&button);

        let suggest = Self {
            root,
            entry,
            list,
            popover,
            items: Rc::default(),
            current: Rc::new(Cell::new(-1)),
            choosing: Rc::new(Cell::new(false)),
        };
        let s = suggest.clone();
        suggest.list.connect_row_activated(move |_, row| {
            s.select(row.index());
            s.popover.popdown();
        });
        let s = suggest.clone();
        suggest.entry.connect_changed(move |_| {
            if !s.choosing.get() {
                s.current.set(-1);
            }
            glib::idle_add_local_once(move || notify(id, Notify::Changed));
        });
        suggest
    }

    fn set_items(&self, items: &[String]) {
        self.list.remove_all();
        for item in items {
            let label = gtk::Label::new(Some(item));
            label.set_xalign(0.0);
            label.set_margin_start(6);
            label.set_margin_end(6);
            label.set_margin_top(3);
            label.set_margin_bottom(3);
            self.list.append(&label);
        }
        *self.items.borrow_mut() = items.to_vec();
        self.current.set(-1);
    }

    /// Übernimmt Eintrag `index` (−1 = keine Auswahl, Text bleibt).
    fn select(&self, index: i32) {
        let item = usize::try_from(index)
            .ok()
            .and_then(|i| self.items.borrow().get(i).cloned());
        match item {
            Some(text) => {
                self.choosing.set(true);
                self.entry.set_text(&text);
                self.choosing.set(false);
                self.current.set(index);
            }
            None => self.current.set(-1),
        }
    }
}

/// Eine Auswahlliste: mit freier Eingabe [`Suggest`], sonst `GtkDropDown`.
fn new_choice(id: Id, editable: bool) -> (gtk::Widget, Inner) {
    if editable {
        let suggest = Suggest::new(id);
        (suggest.root.clone().upcast(), Inner::Combo(suggest))
    } else {
        let model = gtk::StringList::new(&[]);
        let drop = gtk::DropDown::new(Some(model.clone()), None::<gtk::Expression>);
        // Erst melden, wenn GTK die Liste geschlossen hat; Änderungen per Code
        // gleicht der Kern ohnehin selbst ab.
        drop.connect_selected_notify(move |_| {
            glib::idle_add_local_once(move || notify(id, Notify::Changed));
        });
        // Eigene Liste beim Aufklappen: mit Hinweistext je Eintrag.
        let tips: Rc<RefCell<Vec<String>>> = Rc::default();
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
                let label = gtk::Label::new(None);
                label.set_xalign(0.0);
                item.set_child(Some(&label));
            }
        });
        let shown = tips.clone();
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            if let (Some(label), Some(text)) = (
                item.child().and_downcast::<gtk::Label>(),
                item.item().and_downcast::<gtk::StringObject>(),
            ) {
                label.set_text(&text.string());
                let tip = shown
                    .borrow()
                    .get(item.position() as usize)
                    .cloned()
                    .unwrap_or_default();
                label.set_tooltip_text((!tip.is_empty()).then_some(tip.as_str()));
            }
        });
        drop.set_list_factory(Some(&factory));
        (drop.clone().upcast(), Inner::Drop { drop, model, tips })
    }
}

fn color_css(color: Color) -> String {
    color.to_string()
}

fn set_tag(
    buffer: &gtk::TextBuffer,
    name: &str,
    setup: impl FnOnce(&gtk::TextTag),
) -> gtk::TextTag {
    let table = buffer.tag_table();
    if let Some(tag) = table.lookup(name) {
        return tag;
    }
    let tag = gtk::TextTag::new(Some(name));
    setup(&tag);
    table.add(&tag);
    tag
}

impl Backend for Gtk {
    type Native = GtkNative;
    const NAME: &'static str = "GTK";

    fn version() -> String {
        format!(
            "{}.{}.{}",
            gtk::major_version(),
            gtk::minor_version(),
            gtk::micro_version()
        )
    }

    fn init() {
        // Ohne `GtkApplication` setzt niemand den Programmnamen: das Fenster
        // hätte kein WM_CLASS (X11) bzw. keine App-ID (Wayland), Taskleiste
        // und Startmenü fänden die `.desktop`-Datei nicht. RUF nimmt den Namen
        // der ausführbaren Datei (`ct-editor` → `ct-editor.desktop`).
        if glib::prgname().is_none()
            && let Some(name) = std::env::current_exe()
                .ok()
                .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        {
            glib::set_prgname(Some(name.as_str()));
        }
        if let Err(e) = gtk::init() {
            panic!(
                "ruf: GTK could not be initialised ({e}). Is a graphical session running? \
                 Without a screen, start e.g. with `xvfb-run`."
            );
        }
        quiet_frame_timing_warnings();
        #[cfg(target_os = "macos")]
        position::activate_app();
        // Reines GTK folgt dem Hell/Dunkel des Systems unter macOS und Windows
        // nicht (und unter Linux nicht überall) – RUF übernimmt das.
        system_scheme::watch(apply_system_scheme);
        apply_system_scheme();
    }

    fn run() {
        let main_loop = glib::MainLoop::new(None, false);
        LOOPS.with(|l| l.borrow_mut().push(main_loop.clone()));
        main_loop.run();
        LOOPS.with(|l| l.borrow_mut().pop());
    }

    fn quit() {
        LOOPS.with(|l| {
            if let Some(main_loop) = l.borrow().last() {
                main_loop.quit();
            }
        });
    }

    fn process_events() {
        // GTK verteilt Größen über seine Frame-Clock (~16 ms) – asynchron.
        // Deshalb so lange abarbeiten, bis eine Weile nichts mehr ansteht,
        // damit Layout und Größenmeldungen danach aktuell sind.
        let context = glib::MainContext::default();
        let start = std::time::Instant::now();
        let mut quiet = 0;
        while quiet < 3 && start.elapsed() < Duration::from_millis(250) {
            let mut busy = false;
            while context.iteration(false) {
                busy = true;
            }
            quiet = if busy { 0 } else { quiet + 1 };
            if quiet > 0 {
                std::thread::sleep(Duration::from_millis(8));
            }
        }
    }

    fn post(f: Box<dyn FnOnce() + Send>) -> bool {
        // Nicht `MainContext::invoke`: das führt `f` unter Umständen direkt im
        // aufrufenden Thread aus. Eine Idle-Quelle im Standardkontext läuft
        // garantiert im GUI-Thread.
        glib::idle_add_once(f);
        true
    }

    fn timer_start(id: u64, msec: u32) {
        let source =
            glib::timeout_add_local(Duration::from_millis(u64::from(msec.max(1))), move || {
                core::timer_fired(id);
                // Wurde der Timer im Callback gestoppt oder neu gestartet, gehört
                // diese Quelle nicht mehr dazu.
                glib::ControlFlow::Continue
            });
        TIMERS.with(|t| {
            if let Some(old) = t.borrow_mut().insert(id, source) {
                old.remove();
            }
        });
    }

    fn timer_stop(id: u64) {
        if let Some(source) = TIMERS.with(|t| t.borrow_mut().remove(&id)) {
            source.remove();
        }
    }

    fn color_scheme() -> ColorScheme {
        if FOLLOW_SYSTEM.get()
            && let Some(dark) = system_scheme::dark()
        {
            return if dark {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            };
        }
        if let Some(dark) = APPLIED.get() {
            return if dark {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            };
        }
        let Some(settings) = gtk::Settings::default() else {
            return ColorScheme::Unknown;
        };
        let theme = settings
            .gtk_theme_name()
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if settings.is_gtk_application_prefer_dark_theme() || theme.contains("dark") {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        }
    }

    fn set_color_scheme(scheme: ColorScheme) -> bool {
        let Some(settings) = gtk::Settings::default() else {
            return false;
        };
        if scheme == ColorScheme::Unknown {
            // Wieder dem System folgen, auch mit dem Thema des Systems.
            FOLLOW_SYSTEM.set(true);
            settings.reset_property("gtk-theme-name");
            match system_scheme::dark() {
                Some(_) => apply_system_scheme(),
                None => set_dark(&settings, None),
            }
        } else {
            FOLLOW_SYSTEM.set(false);
            // Fest gewählt: das eingebaute Adwaita, das Hell und Dunkel
            // umschaltet. Themen wie Breeze (KDE) nehmen ihre Farben fest aus
            // den Systemfarben (`~/.config/gtk-4.0/colors.css`) und blieben so,
            // wie das System gerade ist.
            if settings.gtk_theme_name().as_deref() != Some("Adwaita") {
                settings.set_gtk_theme_name(Some("Adwaita"));
            }
            set_dark(&settings, Some(scheme == ColorScheme::Dark));
        }
        notify_scheme_watchers();
        true
    }

    fn watch_color_scheme(f: Box<dyn Fn()>) {
        SCHEME_WATCHERS.with(|w| w.borrow_mut().push(f));
    }

    fn message(parent: Option<&GtkNative>, kind: MessageKind, title: &str, text: &str) {
        let _ = kind; // GTK-Dialoge kennen keine Symbolarten.
        let dialog = gtk::AlertDialog::builder()
            .modal(true)
            .message(title)
            .detail(text)
            .buttons(["OK"])
            .build();
        let main_loop = glib::MainLoop::new(None, false);
        let l = main_loop.clone();
        let window = parent.and_then(window_of);
        dialog.choose(window.as_ref(), None::<&gtk::gio::Cancellable>, move |_| {
            l.quit()
        });
        main_loop.run();
    }

    fn confirm(parent: Option<&GtkNative>, title: &str, text: &str) -> bool {
        let (no, yes) = if crate::dialog::german() {
            ("Nein", "Ja")
        } else {
            ("No", "Yes")
        };
        let dialog = gtk::AlertDialog::builder()
            .modal(true)
            .message(title)
            .detail(text)
            .buttons([no, yes])
            .cancel_button(0)
            .default_button(1)
            .build();
        let main_loop = glib::MainLoop::new(None, false);
        let answer = Rc::new(Cell::new(false));
        let (l, a) = (main_loop.clone(), answer.clone());
        let window = parent.and_then(window_of);
        dialog.choose(
            window.as_ref(),
            None::<&gtk::gio::Cancellable>,
            move |result| {
                a.set(result == Ok(1));
                l.quit();
            },
        );
        main_loop.run();
        answer.get()
    }

    fn input(
        parent: Option<&GtkNative>,
        title: &str,
        label: &str,
        text: &str,
        secret: bool,
    ) -> Option<String> {
        let (cancel, ok) = if crate::dialog::german() {
            ("Abbrechen", "OK")
        } else {
            ("Cancel", "OK")
        };
        let dialog = gtk::Window::builder()
            .title(title)
            .modal(true)
            .resizable(false)
            .default_width(360)
            .build();
        if let Some(window) = parent.and_then(window_of) {
            dialog.set_transient_for(Some(&window));
        }
        let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
        column.set_margin_top(12);
        column.set_margin_bottom(12);
        column.set_margin_start(12);
        column.set_margin_end(12);
        let caption = gtk::Label::new(Some(label));
        caption.set_xalign(0.0);
        let entry = gtk::Entry::new();
        entry.set_text(text);
        entry.set_activates_default(true);
        if secret {
            entry.set_visibility(false);
            entry.set_input_purpose(gtk::InputPurpose::Password);
        }
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label(cancel);
        let ok = gtk::Button::with_label(ok);
        ok.add_css_class("suggested-action");
        buttons.append(&cancel);
        buttons.append(&ok);
        column.append(&caption);
        column.append(&entry);
        column.append(&buttons);
        dialog.set_child(Some(&column));
        dialog.set_default_widget(Some(&ok));

        let main_loop = glib::MainLoop::new(None, false);
        let answer: Rc<RefCell<Option<String>>> = Rc::default();
        let finish = {
            let (l, d) = (main_loop.clone(), dialog.downgrade());
            move || {
                if let Some(d) = d.upgrade() {
                    d.destroy();
                }
                l.quit();
            }
        };
        {
            let (a, e, f) = (answer.clone(), entry.clone(), finish.clone());
            ok.connect_clicked(move |_| {
                *a.borrow_mut() = Some(e.text().to_string());
                f();
            });
        }
        {
            let f = finish.clone();
            cancel.connect_clicked(move |_| f());
        }
        {
            let f = finish.clone();
            dialog.connect_close_request(move |_| {
                f();
                glib::Propagation::Proceed
            });
        }
        let keys = gtk::EventControllerKey::new();
        {
            let f = finish;
            keys.connect_key_pressed(move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    f();
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            });
        }
        dialog.add_controller(keys);
        dialog.present();
        entry.grab_focus();
        // Dateinamen: nur den Namen ohne Endung auswählen.
        let end = text
            .rfind('.')
            .filter(|&i| i > 0)
            .map_or(-1, |i| text[..i].chars().count() as i32);
        entry.select_region(0, end);
        main_loop.run();
        answer.take()
    }

    fn create(id: Id, kind: WidgetKind, parent: Option<&GtkNative>) -> GtkNative {
        let (outer, fixed, inner): (gtk::Widget, Option<RufFixed>, Inner) = match kind {
            WidgetKind::Window => {
                let window = gtk::Window::new();
                let content = RufFixed::new(id);
                window.set_child(Some(&content));
                window.connect_close_request(move |_| {
                    core::close_requested(id);
                    // Der Kern blendet das Fenster selbst aus (statt es zu zerstören).
                    glib::Propagation::Stop
                });
                // Vor dem Erscheinen: Position samt Hinweis setzen, damit der
                // Fenstermanager das Fenster gleich dort platziert …
                window.connect_realize(move |w| {
                    if let Some((x, y)) = PENDING_POSITIONS.with(|p| p.borrow().get(&id).copied()) {
                        position::set(w, x, y);
                    }
                });
                // Maximieren: der Knopf und der Doppelklick auf die Titelleiste,
                // die GTK selbst zeichnet, laufen über diese Aktion (kein
                // Flackern); ein Maximieren durch das System (Aero Snap,
                // Fenstermanager) über die Eigenschaft `maximized`.
                let actions = gio::SimpleActionGroup::new();
                let toggle = gio::SimpleAction::new("toggle-maximized", None);
                let w = window.downgrade();
                toggle.connect_activate(move |_, _| {
                    if let Some(w) = w.upgrade() {
                        toggle_maximized(id, &w);
                    }
                });
                actions.add_action(&toggle);
                window.insert_action_group("window", Some(&actions));
                window.connect_maximized_notify(move |w| maximized_changed(id, w));
                window.connect_realize(move |w| {
                    if NOT_MAXIMIZABLE.with(|n| n.borrow().contains(&id)) {
                        apply_maximizable(w, false);
                    }
                    // macOS: der grüne Knopf zoomt (= maximieren) statt in den
                    // Vollbildmodus zu wechseln – sonst käme „Maximieren“ dort nie an.
                    #[cfg(target_os = "macos")]
                    position::prefer_zoom(w);
                });
                // … und danach noch einmal, falls er den Hinweis übergeht.
                window.connect_map(move |w| {
                    if let Some((x, y)) = PENDING_POSITIONS.with(|p| p.borrow_mut().remove(&id)) {
                        let w = w.clone();
                        glib::idle_add_local_once(move || {
                            position::set(&w, x, y);
                        });
                    }
                });
                (
                    window.clone().upcast(),
                    Some(content),
                    Inner::Window(window),
                )
            }
            WidgetKind::Container => {
                let fixed = RufFixed::new(id);
                (fixed.clone().upcast(), Some(fixed), Inner::Container)
            }
            WidgetKind::GroupBox => {
                let fixed = RufFixed::new(id);
                let frame = gtk::Frame::new(None);
                frame.set_can_target(false);
                fixed.put(&frame, 0, 0);
                (fixed.clone().upcast(), Some(fixed), Inner::Group(frame))
            }
            WidgetKind::PushButton => {
                let button = gtk::Button::new();
                button.connect_clicked(move |_| notify(id, Notify::Clicked));
                (button.clone().upcast(), None, Inner::Button(button))
            }
            WidgetKind::Label => {
                let label = gtk::Label::new(None);
                label.set_xalign(0.0);
                (label.clone().upcast(), None, Inner::Label(label))
            }
            WidgetKind::LineEdit => {
                let entry = gtk::Entry::new();
                entry.connect_changed(move |_| notify(id, Notify::Changed));
                entry.connect_activate(move |_| notify(id, Notify::Activated));
                (entry.clone().upcast(), None, Inner::Entry(entry))
            }
            WidgetKind::CheckBox | WidgetKind::RadioButton => {
                let check = gtk::CheckButton::new();
                if kind == WidgetKind::RadioButton
                    && let Some(f) = parent.and_then(|p| p.fixed.as_ref())
                {
                    radio_group_for(f.upcast_ref(), &check);
                }
                check.connect_toggled(move |_| notify(id, Notify::Clicked));
                (check.clone().upcast(), None, Inner::Check(check))
            }
            WidgetKind::CodeEditor => {
                let view = new_code_view();
                setup_breakpoints(&view, id);
                view.buffer()
                    .connect_changed(move |_| notify(id, Notify::Changed));
                // Maus melden (z. B. Strg+Klick = Gehe zu Definition). Beim
                // Loslassen hat GTK den Cursor schon gesetzt.
                let click = gtk::GestureClick::new();
                click.set_button(0);
                click.connect_released(move |g, _, x, y| {
                    notify(
                        id,
                        Notify::Mouse(MouseEvent {
                            action: MouseAction::Released,
                            x: x as i32,
                            y: y as i32,
                            button: g.current_button() as u8,
                            modifiers: modifiers(g.current_event_state()),
                        }),
                    );
                });
                view.add_controller(click);
                let scroll = gtk::ScrolledWindow::new();
                scroll.set_child(Some(&view));
                scroll.set_has_frame(true);
                (scroll.upcast(), None, Inner::Code(view))
            }
            WidgetKind::TextArea => {
                let view = gtk::TextView::new();
                view.set_wrap_mode(gtk::WrapMode::None);
                let scroll = gtk::ScrolledWindow::new();
                scroll.set_child(Some(&view));
                scroll.set_has_frame(true);
                let placeholder = gtk::Label::new(None);
                placeholder.set_halign(gtk::Align::Start);
                placeholder.set_valign(gtk::Align::Start);
                placeholder.set_margin_start(6);
                placeholder.set_margin_top(4);
                placeholder.set_can_target(false);
                placeholder.add_css_class("dim-label");
                let overlay = gtk::Overlay::new();
                overlay.set_child(Some(&scroll));
                overlay.add_overlay(&placeholder);
                let p = placeholder.clone();
                view.buffer().connect_changed(move |buffer| {
                    p.set_visible(buffer.char_count() == 0);
                    notify(id, Notify::Changed);
                });
                (overlay.upcast(), None, Inner::Text { view, placeholder })
            }
            WidgetKind::ComboBox => {
                let (widget, inner) = new_choice(id, false);
                (widget, None, inner)
            }
            WidgetKind::Canvas => {
                let area = gtk::DrawingArea::new();
                let shapes: Rc<RefCell<Vec<Shape>>> = Rc::default();
                let s = shapes.clone();
                area.set_draw_func(move |area, cr, _, _| draw_shapes(area, cr, &s.borrow()));
                area.set_focusable(true);
                area.set_can_focus(true);
                let (keys, input) = connect_canvas_input(&area, id);
                (
                    area.clone().upcast(),
                    None,
                    Inner::Canvas {
                        area,
                        shapes,
                        keys,
                        input,
                    },
                )
            }
            WidgetKind::TreeView => {
                let list = gtk::ListBox::new();
                list.set_selection_mode(gtk::SelectionMode::Single);
                list.connect_row_selected(move |_, _| notify(id, Notify::Changed));
                list.connect_row_activated(move |_, _| notify(id, Notify::Activated));
                let scroll = gtk::ScrolledWindow::new();
                scroll.set_child(Some(&list));
                scroll.set_has_frame(true);
                // Rechtsklick wählt die Zeile und meldet sich als Mausereignis
                // (Koordinaten relativ zur Baumansicht) – z. B. für ein Kontextmenü.
                let click = gtk::GestureClick::new();
                click.set_button(gdk::BUTTON_SECONDARY);
                let outer = scroll.downgrade();
                click.connect_pressed(move |g, _, x, y| {
                    let Some(list) = g.widget().and_downcast::<gtk::ListBox>() else {
                        return;
                    };
                    if let Some(row) = list.row_at_y(y as i32) {
                        list.select_row(Some(&row));
                    }
                    let at = outer.upgrade().and_then(|outer| {
                        list.compute_point(&outer, &gtk::graphene::Point::new(x as f32, y as f32))
                    });
                    let (x, y) = at.map_or((x, y), |p| (f64::from(p.x()), f64::from(p.y())));
                    notify(
                        id,
                        Notify::Mouse(MouseEvent {
                            action: MouseAction::Pressed,
                            x: x as i32,
                            y: y as i32,
                            button: 3,
                            modifiers: modifiers(g.current_event_state()),
                        }),
                    );
                });
                list.add_controller(click);
                (scroll.upcast(), None, Inner::Tree(list))
            }
            WidgetKind::Table => {
                let store = gio::ListStore::new::<glib::BoxedAnyObject>();
                let selection = gtk::SingleSelection::new(Some(store.clone()));
                selection.set_autoselect(false);
                selection.set_can_unselect(true);
                selection.set_selected(gtk::INVALID_LIST_POSITION);
                let view = gtk::ColumnView::new(Some(selection.clone()));
                view.set_show_column_separators(true);
                view.set_reorderable(false);
                view.add_css_class("ruf-table");
                install_table_css();
                selection.connect_selected_notify(move |_| notify(id, Notify::Changed));
                // Doppelklick und Enter.
                view.connect_activate(move |_, _| notify(id, Notify::Activated));
                if let Some(sorter) = view.sorter().and_downcast::<gtk::ColumnViewSorter>() {
                    sorter.connect_changed(move |sorter, _| {
                        let Some(index) = sorter
                            .primary_sort_column()
                            .and_then(|c| c.id())
                            .and_then(|i| i.parse::<usize>().ok())
                        else {
                            return;
                        };
                        let order = match sorter.primary_sort_order() {
                            gtk::SortType::Descending => SortOrder::Descending,
                            _ => SortOrder::Ascending,
                        };
                        notify(id, Notify::TableSort(index, order));
                    });
                }
                let scroll = gtk::ScrolledWindow::new();
                scroll.set_child(Some(&view));
                scroll.set_has_frame(true);
                let state = Rc::new(TableState {
                    view: view.clone(),
                    store,
                    selection,
                    scroll: scroll.clone(),
                    typed: RefCell::default(),
                    restore: RefCell::default(),
                });
                view.add_controller(typeahead(id, &state));
                (scroll.upcast(), None, Inner::Table(state))
            }
            WidgetKind::Image => {
                let picture = gtk::Picture::new();
                picture.set_can_shrink(true);
                picture.set_content_fit(gtk::ContentFit::Contain);
                let click = gtk::GestureClick::new();
                click.connect_released(move |_, _, _, _| notify(id, Notify::Clicked));
                picture.add_controller(click);
                (picture.clone().upcast(), None, Inner::Picture(picture))
            }
            WidgetKind::ImageGallery => {
                let flow = gtk::FlowBox::new();
                flow.set_selection_mode(gtk::SelectionMode::Single);
                flow.set_homogeneous(true);
                flow.set_valign(gtk::Align::Start);
                flow.set_halign(gtk::Align::Start);
                flow.connect_selected_children_changed(move |_| notify(id, Notify::Changed));
                let scroll = gtk::ScrolledWindow::new();
                scroll.set_child(Some(&flow));
                scroll.set_has_frame(true);
                let state = Rc::new(RefCell::new(GalleryState::default()));
                fill_gallery(&flow, &scroll, &state.borrow());
                (
                    scroll.clone().upcast(),
                    None,
                    Inner::Gallery {
                        flow,
                        scroll,
                        state,
                    },
                )
            }
            WidgetKind::ListBox => {
                let list = gtk::ListBox::new();
                list.set_selection_mode(gtk::SelectionMode::Single);
                list.connect_row_selected(move |_, _| notify(id, Notify::Changed));
                let scroll = gtk::ScrolledWindow::new();
                scroll.set_child(Some(&list));
                scroll.set_has_frame(true);
                (scroll.upcast(), None, Inner::List(list))
            }
            WidgetKind::SpinBox => {
                let spin = gtk::SpinButton::with_range(0.0, 99.0, 1.0);
                spin.set_digits(0);
                spin.connect_value_changed(move |_| notify(id, Notify::Changed));
                (spin.clone().upcast(), None, Inner::Spin(spin))
            }
            WidgetKind::Slider => {
                let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 99.0, 1.0);
                scale.set_draw_value(false);
                scale.set_round_digits(0);
                scale.connect_value_changed(move |_| notify(id, Notify::Changed));
                (scale.clone().upcast(), None, Inner::Scale(scale))
            }
            WidgetKind::ProgressBar => {
                let bar = gtk::ProgressBar::new();
                let state = Rc::new(ProgressState::default());
                state.range.set((0, 100));
                (bar.clone().upcast(), None, Inner::Progress { bar, state })
            }
            WidgetKind::TabView => {
                let notebook = gtk::Notebook::new();
                notebook.set_scrollable(true);
                notebook
                    .connect_notify_local(Some("page"), move |_, _| notify(id, Notify::Changed));
                // Ein Reiter, der auf der Registerkarte selbst (nicht auf
                // einem Reiter) landet, wird nicht herausgelöst. In der
                // Reiterleiste hinter den Reitern rückt er ans Ende, auf dem
                // Inhalt der Seite bleibt er, wo er ist.
                let stay = gtk::DropTarget::new(TabDrag::static_type(), gdk::DragAction::MOVE);
                stay.connect_drop(move |target, _, _, y| {
                    DROPPED_HERE.set(true);
                    let dragged = DRAGGED_TAB.take();
                    let Some(notebook) = target.widget().and_downcast::<gtk::Notebook>() else {
                        return true;
                    };
                    if !notebook.has_css_class(TABS_REORDERABLE) {
                        return true;
                    }
                    let page = dragged
                        .filter(|(nb, _)| nb.upgrade().as_ref() == Some(&notebook))
                        .and_then(|(_, page)| page.upgrade());
                    // Oberkante des Seiteninhalts = Unterkante der Reiterleiste.
                    let in_bar = notebook
                        .nth_page(notebook.current_page())
                        .and_then(|p| {
                            p.compute_point(&notebook, &gtk::graphene::Point::new(0.0, 0.0))
                        })
                        .is_none_or(|top| (y as f32) < top.y());
                    if in_bar && let Some(from) = page.and_then(|p| notebook.page_num(&p)) {
                        let (from, last) = (from as i32, notebook.n_pages() as i32 - 1);
                        if from != last {
                            notify(id, Notify::TabMove(from, last));
                        }
                    }
                    true
                });
                notebook.add_controller(stay);
                (notebook.clone().upcast(), None, Inner::Tabs(notebook))
            }
            WidgetKind::ScrollArea => {
                let window = gtk::ScrolledWindow::new();
                window.set_has_frame(true);
                // Die Nummer des Inhalts setzt `scroll_content`.
                let content = RufFixed::new(0);
                window.set_child(Some(&content));
                (window.upcast(), None, Inner::Scroll { content })
            }
        };
        if kind != WidgetKind::Window {
            place(&outer, parent);
        }
        GtkNative {
            id,
            outer,
            fixed,
            inner,
        }
    }

    fn destroy(native: &GtkNative, kind: WidgetKind) {
        STYLES.with(|s| s.borrow_mut().1.remove(&native.id));
        // Kontextmenüs und Vorschlagslisten an diesem Widget oder seinen
        // Kindern zuerst lösen.
        let inside = |anchor: Option<gtk::Widget>| {
            anchor.is_none_or(|a| a == native.outer || a.is_ancestor(&native.outer))
        };
        CONTEXT_MENUS.with(|m| {
            m.borrow_mut().retain(|(anchor, popover)| {
                let gone = inside(anchor.upgrade());
                if gone && popover.parent().is_some() {
                    popover.unparent();
                }
                !gone
            });
        });
        COMPLETIONS.with(|c| {
            c.borrow_mut().retain(|(view, popover)| {
                let gone = inside(view.upgrade().map(|v| v.upcast()));
                if gone && popover.parent().is_some() {
                    popover.unparent();
                }
                !gone
            });
        });
        if let Inner::Progress { state, .. } = &native.inner
            && let Some(pulse) = state.pulse.borrow_mut().take()
        {
            pulse.remove();
        }
        match &native.inner {
            Inner::Window(window) => window.destroy(),
            _ => {
                let _ = kind;
                match parent_fixed(&native.outer) {
                    Some(fixed) => fixed.remove(&native.outer),
                    None if native.outer.parent().is_some() => native.outer.unparent(),
                    None => {}
                }
            }
        }
    }

    fn set_parent(native: &GtkNative, kind: WidgetKind, parent: &GtkNative) {
        if kind == WidgetKind::Window {
            if let (Inner::Window(w), Some(p)) = (&native.inner, window_of(parent)) {
                w.set_transient_for(Some(&p));
            }
            return;
        }
        if let Some(fixed) = parent_fixed(&native.outer) {
            fixed.remove(&native.outer);
        }
        place(&native.outer, Some(parent));
    }

    fn class_name(native: &GtkNative, _kind: WidgetKind) -> String {
        let widget: gtk::Widget = match &native.inner {
            Inner::Window(w) => w.clone().upcast(),
            Inner::Group(f) => f.clone().upcast(),
            Inner::Text { view, .. } => view.clone().upcast(),
            Inner::Code(view) => view.clone().upcast(),
            Inner::List(l) | Inner::Tree(l) => l.clone().upcast(),
            Inner::Table(t) => t.view.clone().upcast(),
            _ => native.outer.clone(),
        };
        widget.type_().name().to_owned()
    }

    fn set_geometry(native: &GtkNative, kind: WidgetKind, rect: Rect) {
        let (w, h) = (rect.width.max(0), rect.height.max(0));
        match &native.inner {
            Inner::Window(window) => {
                // X11: GTK schickt beim Vergrößern eines sichtbaren Fensters die
                // Lage des Inhalts mit, der Fenstermanager legt dort den Rahmen
                // hin – jedes Mal rutschte das Fenster um Titelleiste und Rand.
                // Die Lage vorher merken und, falls verrutscht, wieder setzen.
                // Folgen mehrere Größenänderungen dicht aufeinander, gilt die
                // Lage vor der ersten (die spätere wäre schon verrutscht).
                let id = native.id;
                let pending = KEEP_POSITIONS.with(|k| k.borrow().get(&id).copied());
                let keep = (cfg!(all(unix, not(target_os = "macos"))) && window.is_mapped())
                    .then(|| pending.or_else(|| position::get(window)))
                    .flatten();
                // Größen meint RUF ohne Menüleiste (so meldet es sie auch): das
                // Fenster ist um die Leiste höher. Sonst schrumpften Fenster mit
                // Menü bei jedem Neustart um deren Höhe.
                // Windows: die Titelleiste, die GTK dort selbst zeichnet, zählt
                // zur Standardgröße (siehe `csd_titlebar_height`). Was danach
                // noch abweicht, lernt die erste Zuteilung (siehe `size_offset`).
                let (w, h) = (w.max(1), h.max(1));
                if LEARN_SIZE_OFFSETS && !window.is_mapped() {
                    REQUESTED_SIZES.with(|r| r.borrow_mut().insert(id, (w, h)));
                }
                let (dw, dh) =
                    SIZE_OFFSETS.with(|o| o.borrow().get(&id).copied().unwrap_or_default());
                window.set_default_size(w + dw, h + dh + frame_height(window));
                if let Some(p) = keep
                    && pending.is_none()
                {
                    KEEP_POSITIONS.with(|k| k.borrow_mut().insert(id, p));
                    let window = window.clone();
                    glib::timeout_add_local_once(Duration::from_millis(150), move || {
                        KEEP_POSITIONS.with(|k| k.borrow_mut().remove(&id));
                        if window.is_mapped() && position::get(&window) != Some(p) {
                            position::set(&window, p.x, p.y);
                        }
                    });
                }
            }
            _ => {
                native.outer.set_size_request(w, h);
                if let Some(fixed) = parent_fixed(&native.outer) {
                    fixed.move_(&native.outer, rect.x, rect.y);
                }
                if let Inner::Group(frame) = &native.inner {
                    frame.set_size_request(w, h);
                }
            }
        }
        let _ = kind;
    }

    fn preferred_size(native: &GtkNative, _kind: WidgetKind) -> Size {
        let widget = &native.outer;
        // GTK rechnet eine gesetzte Größe (`set_size_request`) in die Messung
        // ein. Sonst wüchse ein Widget, das nach seiner bevorzugten Größe
        // plus Rand gesetzt wird, bei jeder Neuanordnung weiter.
        let request = widget.size_request();
        widget.set_size_request(-1, -1);
        let (_, width, _, _) = widget.measure(gtk::Orientation::Horizontal, -1);
        let (_, height, _, _) = widget.measure(gtk::Orientation::Vertical, width);
        widget.set_size_request(request.0, request.1);
        Size::new(width, height)
    }

    fn set_visible(native: &GtkNative, _kind: WidgetKind, visible: bool) {
        match &native.inner {
            Inner::Window(window) if visible => window.present(),
            _ => native.outer.set_visible(visible),
        }
    }

    fn set_enabled(native: &GtkNative, _kind: WidgetKind, enabled: bool) {
        native.outer.set_sensitive(enabled);
    }

    fn set_tool_tip(native: &GtkNative, _kind: WidgetKind, text: &str) {
        native
            .outer
            .set_tooltip_text((!text.is_empty()).then_some(text));
    }

    fn measure_text(text: &str, size: i32, bold: bool, monospace: bool) -> Size {
        let context = pangocairo::FontMap::default().create_context();
        let layout = pango::Layout::new(&context);
        layout.set_font_description(Some(&text_font(None, size, bold, false, monospace)));
        layout.set_text(text);
        let (width, height) = layout.pixel_size();
        Size::new(width, height)
    }

    fn clipboard_set(text: &str) {
        if let Some(display) = gdk::Display::default() {
            display.clipboard().set_text(text);
        }
    }

    fn clipboard_read(f: Box<dyn FnOnce(Option<String>)>) {
        let Some(display) = gdk::Display::default() else {
            f(None);
            return;
        };
        display
            .clipboard()
            .read_text_async(None::<&gio::Cancellable>, move |result| {
                f(result.ok().flatten().map(|t| t.to_string()));
            });
    }

    fn enable_text_input(native: &GtkNative) {
        if let Inner::Canvas { keys, input, .. } = &native.inner {
            keys.set_im_context(Some(input));
        }
    }

    fn set_input_cursor(native: &GtkNative, rect: Rect) {
        if let Inner::Canvas { input, .. } = &native.inner {
            input.set_cursor_location(&gdk::Rectangle::new(
                rect.x,
                rect.y,
                rect.width,
                rect.height,
            ));
        }
    }

    fn focus(native: &GtkNative) {
        match &native.inner {
            Inner::Canvas { area, .. } => {
                area.grab_focus();
            }
            Inner::Text { view, .. } => {
                view.grab_focus();
            }
            Inner::Code(view) => {
                view.grab_focus();
            }
            _ => {
                native.outer.grab_focus();
            }
        }
    }

    fn set_drag_text(native: &GtkNative, _kind: WidgetKind, text: &str) {
        let widget = native.outer.clone();
        let id = native.id;
        // Eine vorhandene Quelle ersetzen.
        let controllers = widget.observe_controllers();
        let old: Vec<gtk::DragSource> = (0..controllers.n_items())
            .filter_map(|i| controllers.item(i).and_downcast::<gtk::DragSource>())
            .collect();
        for source in old {
            widget.remove_controller(&source);
        }
        if text.is_empty() {
            return;
        }
        let source = gtk::DragSource::new();
        source.set_actions(gdk::DragAction::COPY);
        let text = text.to_owned();
        // Eigener Typ statt Text: andere Programme (Desktop, Explorer, Chat)
        // kennen ihn nicht und lehnen das Ablegen ab. Sonst macht z. B. der
        // Plasma-Desktop aus dem Text eine Notiz, und „ins Leere gezogen“
        // (eigenes Fenster) greift nicht.
        source.connect_prepare(move |_, _, _| {
            Some(gdk::ContentProvider::for_value(
                &DragText(text.clone()).to_value(),
            ))
        });
        // Ins Leere abgelegt (neben jedes Fenster): melden.
        watch_drag_end(&source, move || notify(id, Notify::DragCancelled));
        // Ein Standbild des Widgets unter der Maus. Kein lebendes
        // `WidgetPaintable`: unter Windows 11 blieben dessen Bilder nach dem
        // Ziehen als Fenster stehen.
        source.connect_drag_begin(|source, _| {
            if let Some(w) = source.widget() {
                let image = gtk::WidgetPaintable::new(Some(&w)).current_image();
                source.set_icon(Some(&image), w.width() / 2, w.height() / 2);
            }
        });
        widget.add_controller(source);
    }

    fn set_mouse_cursor(native: &GtkNative, name: &str) {
        let target = match &native.inner {
            Inner::Canvas { area, .. } => area.clone().upcast(),
            _ => native.outer.clone(),
        };
        target.set_cursor_from_name((!name.is_empty()).then_some(name));
    }

    fn text_height(native: &GtkNative, width: i32) -> Option<(i32, i32)> {
        let view: gtk::TextView = match &native.inner {
            Inner::Text { view, .. } => view.clone(),
            Inner::Code(view) => view.clone().upcast(),
            _ => return None,
        };
        let buffer = view.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        // Rand des Rahmens und Innenabstände der Textansicht abziehen.
        let inner = width - view.left_margin() - view.right_margin() - 4;
        let measure = |text: &str| {
            let layout = view.create_pango_layout(Some(text));
            if view.wrap_mode() != gtk::WrapMode::None {
                layout.set_width(inner.max(1) * pango::SCALE);
                layout.set_wrap(pango::WrapMode::WordChar);
            }
            layout.pixel_size().1
        };
        Some((measure(&text), measure("X")))
    }

    fn set_style(native: &GtkNative, _kind: WidgetKind, style: &Style) {
        let class = format!("ruf-{}", native.id);
        let mut css = String::new();
        if let Some(c) = style.color {
            css.push_str(&format!("color: {};", color_css(c)));
        }
        if let Some(c) = style.background {
            css.push_str(&format!(
                "background-color: {}; background-image: none;",
                color_css(c)
            ));
        }
        if style.bold {
            css.push_str("font-weight: bold;");
        }
        let target: gtk::Widget = match &native.inner {
            Inner::Window(_) | Inner::Group(_) => native
                .fixed
                .clone()
                .map(|f| f.upcast())
                .unwrap_or(native.outer.clone()),
            Inner::Text { view, .. } => view.clone().upcast(),
            Inner::Code(view) => view.clone().upcast(),
            _ => native.outer.clone(),
        };
        target.add_css_class(&class);
        STYLES.with(|s| {
            let mut s = s.borrow_mut();
            if css.is_empty() {
                s.1.remove(&native.id);
            } else {
                s.1.insert(native.id, css);
            }
            let all: String =
                s.1.iter()
                    .map(|(id, css)| format!(".ruf-{id}, .ruf-{id} text {{ {css} }}\n"))
                    .collect();
            let provider = s.0.get_or_insert_with(|| {
                let provider = gtk::CssProvider::new();
                if let Some(display) = gtk::gdk::Display::default() {
                    gtk::style_context_add_provider_for_display(
                        &display,
                        &provider,
                        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                    );
                }
                provider
            });
            provider.load_from_string(&all);
        });
    }

    fn screenshot(native: &GtkNative, _kind: WidgetKind, path: &Path) -> bool {
        // Unsichtbare Fenster kurz anzeigen – GTK zeichnet nur, was abgebildet ist.
        let window = window_of(native);
        let temporarily = window.as_ref().is_some_and(|w| !w.is_visible());
        if let Some(w) = &window {
            if temporarily {
                w.present();
            }
            pump_until(Duration::from_secs(3), || {
                w.is_mapped() && native.outer.width() > 0
            });
            Gtk::process_events();
        }
        let widget = &native.outer;
        let (width, height) = (widget.width(), widget.height());
        let ok = (|| {
            if width <= 0 || height <= 0 {
                return false;
            }
            let paintable = gtk::WidgetPaintable::new(Some(widget));
            let snapshot = gtk::Snapshot::new();
            paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
            let Some(node) = snapshot.to_node() else {
                return false;
            };
            let Some(renderer) = widget.native().and_then(|n| n.renderer()) else {
                return false;
            };
            let texture = renderer.render_texture(&node, None);
            texture.save_to_png(path).is_ok()
        })();
        if temporarily && let Some(w) = &window {
            w.set_visible(false);
        }
        ok
    }

    fn add_shortcut(window: &GtkNative, key: &KeySpec, shortcut: u64) -> bool {
        let Inner::Window(w) = &window.inner else {
            return false;
        };
        let Some(trigger) = gtk::ShortcutTrigger::parse_string(&accelerator(key)) else {
            return false;
        };
        let action = gtk::CallbackAction::new(move |_, _| {
            core::shortcut_fired(shortcut);
            glib::Propagation::Stop
        });
        let controller = gtk::ShortcutController::new();
        controller.set_scope(gtk::ShortcutScope::Global);
        controller.add_shortcut(gtk::Shortcut::new(Some(trigger), Some(action)));
        w.add_controller(controller);
        true
    }

    fn set_text(native: &GtkNative, _kind: WidgetKind, text: &str) {
        match &native.inner {
            Inner::Window(w) => w.set_title(Some(text)),
            Inner::Group(f) => f.set_label((!text.is_empty()).then_some(text)),
            Inner::Button(b) => match button_parts(b) {
                Some((_, label)) => {
                    label.set_text(text);
                    label.set_visible(!text.is_empty());
                }
                None => b.set_label(text),
            },
            Inner::Check(c) => c.set_label(Some(text)),
            Inner::Label(l) => {
                if looks_like_markup(text) {
                    l.set_markup(&markup_to_pango(text));
                } else {
                    l.set_text(text);
                }
            }
            Inner::Entry(e) => e.set_text(text),
            Inner::Text { view, .. } => view.buffer().set_text(text),
            Inner::Code(view) => view.buffer().set_text(text),
            Inner::Combo(c) => c.entry.set_text(text),
            _ => {}
        }
    }

    fn text(native: &GtkNative, _kind: WidgetKind) -> String {
        match &native.inner {
            Inner::Entry(e) => e.text().to_string(),
            Inner::Code(view) => {
                let buffer = view.buffer();
                buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), false)
                    .to_string()
            }
            Inner::Text { view, .. } => {
                let buffer = view.buffer();
                buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), false)
                    .to_string()
            }
            Inner::Combo(c) => c.entry.text().to_string(),
            Inner::Drop { drop, model, .. } => model
                .string(drop.selected())
                .map(|t| t.to_string())
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn set_placeholder(native: &GtkNative, _kind: WidgetKind, text: &str) {
        match &native.inner {
            Inner::Entry(e) => e.set_placeholder_text(Some(text)),
            Inner::Text { placeholder, view } => {
                placeholder.set_text(text);
                placeholder.set_visible(view.buffer().char_count() == 0);
            }
            Inner::Combo(c) => c.entry.set_placeholder_text(Some(text)),
            _ => {}
        }
    }

    fn set_password(native: &GtkNative, enabled: bool) {
        if let Inner::Entry(e) = &native.inner {
            e.set_visibility(!enabled);
        }
    }

    fn set_read_only(native: &GtkNative, _kind: WidgetKind, read_only: bool) {
        match &native.inner {
            Inner::Entry(e) => e.set_editable(!read_only),
            Inner::Text { view, .. } => view.set_editable(!read_only),
            Inner::Code(view) => view.set_editable(!read_only),
            Inner::Spin(s) => s.set_editable(!read_only),
            _ => {}
        }
    }

    fn set_word_wrap(native: &GtkNative, wrap: bool) {
        if let Inner::Label(l) = &native.inner {
            l.set_wrap(wrap);
            l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            l.set_yalign(if wrap { 0.0 } else { 0.5 });
        }
        if let Inner::Text { view, .. } = &native.inner {
            view.set_wrap_mode(if wrap {
                gtk::WrapMode::WordChar
            } else {
                gtk::WrapMode::None
            });
        }
    }

    fn set_elide(native: &GtkNative, elide: crate::Elide) {
        if let Inner::Label(l) = &native.inner {
            l.set_ellipsize(match elide {
                crate::Elide::None => gtk::pango::EllipsizeMode::None,
                crate::Elide::Start => gtk::pango::EllipsizeMode::Start,
                crate::Elide::Middle => gtk::pango::EllipsizeMode::Middle,
                crate::Elide::End => gtk::pango::EllipsizeMode::End,
            });
            // Sonst ist die natürliche Breite der ganze Text, und die feste
            // Anordnung gibt sie dem Label; die gesetzte Breite bleibt Minimum.
            l.set_max_width_chars(if elide == crate::Elide::None { -1 } else { 1 });
        }
    }

    fn set_checked(native: &GtkNative, _kind: WidgetKind, checked: bool) {
        if let Inner::Check(c) = &native.inner {
            c.set_active(checked);
        }
    }

    fn is_checked(native: &GtkNative, _kind: WidgetKind) -> bool {
        match &native.inner {
            Inner::Check(c) => c.is_active(),
            _ => false,
        }
    }

    fn set_item_tooltips(native: &GtkNative, _kind: WidgetKind, tips: &[String]) {
        if let Inner::Drop { tips: shown, .. } = &native.inner {
            *shown.borrow_mut() = tips.to_vec();
        }
    }

    fn set_items(native: &GtkNative, _kind: WidgetKind, items: &[String]) {
        match &native.inner {
            Inner::Combo(c) => c.set_items(items),
            Inner::Drop { model, .. } => {
                let items: Vec<&str> = items.iter().map(String::as_str).collect();
                model.splice(0, model.n_items(), &items);
            }
            Inner::List(list) => {
                list.remove_all();
                for item in items {
                    let label = gtk::Label::new(Some(item));
                    label.set_xalign(0.0);
                    label.set_margin_start(4);
                    label.set_margin_end(4);
                    list.append(&label);
                }
            }
            _ => {}
        }
    }

    fn set_current_index(native: &GtkNative, _kind: WidgetKind, index: i32) {
        match &native.inner {
            Inner::Combo(c) => c.select(index),
            Inner::Drop { drop, .. } => {
                drop.set_selected(u32::try_from(index).unwrap_or(gtk::INVALID_LIST_POSITION))
            }
            Inner::List(list) | Inner::Tree(list) => match list.row_at_index(index) {
                Some(row) if index >= 0 => list.select_row(Some(&row)),
                _ => list.unselect_all(),
            },
            Inner::Tabs(n) => n.set_current_page(u32::try_from(index).ok()),
            Inner::Gallery { flow, .. } => match flow.child_at_index(index) {
                Some(child) if index >= 0 => flow.select_child(&child),
                _ => flow.unselect_all(),
            },
            Inner::Table(t) => t
                .selection
                .set_selected(u32::try_from(index).unwrap_or(gtk::INVALID_LIST_POSITION)),
            _ => {}
        }
    }

    fn current_index(native: &GtkNative, _kind: WidgetKind) -> i32 {
        match &native.inner {
            Inner::Combo(c) => c.current.get(),
            Inner::Drop { drop, .. } => match drop.selected() {
                gtk::INVALID_LIST_POSITION => -1,
                i => i as i32,
            },
            Inner::List(list) | Inner::Tree(list) => {
                list.selected_row().map(|r| r.index()).unwrap_or(-1)
            }
            Inner::Tabs(n) => n.current_page().map(|i| i as i32).unwrap_or(-1),
            Inner::Gallery { flow, .. } => flow
                .selected_children()
                .first()
                .map(|c| c.index())
                .unwrap_or(-1),
            Inner::Table(t) => match t.selection.selected() {
                gtk::INVALID_LIST_POSITION => -1,
                i => i as i32,
            },
            _ => -1,
        }
    }

    fn set_editable(native: &GtkNative, editable: bool) -> Option<GtkNative> {
        let is_editable = match &native.inner {
            Inner::Combo(_) => true,
            Inner::Drop { .. } => false,
            _ => return None,
        };
        if is_editable == editable {
            return None;
        }
        // Eine Liste mit und eine ohne freie Eingabe sind verschiedene
        // GTK-Steuerelemente: ersetzen (Einträge und Auswahl setzt der Kern).
        let old = &native.outer;
        let (widget, inner) = new_choice(native.id, editable);
        if let Some(fixed) = parent_fixed(old) {
            let (x, y) = fixed.child_position(old);
            fixed.remove(old);
            fixed.put(&widget, x, y);
        }
        widget.set_tooltip_text(old.tooltip_text().as_deref());
        widget.set_sensitive(old.is_sensitive());
        widget.set_visible(old.is_visible());
        for class in old.css_classes() {
            widget.add_css_class(&class);
        }
        Some(GtkNative {
            id: native.id,
            outer: widget,
            fixed: None,
            inner,
        })
    }

    fn tab_add(native: &GtkNative, page_id: Id, title: &str) -> GtkNative {
        let page = RufFixed::new(page_id);
        if let Inner::Tabs(n) = &native.inner {
            let tab = tab_label(n, native.id, page.upcast_ref(), title);
            n.append_page(&page, Some(&tab));
        }
        GtkNative {
            id: page_id,
            outer: page.clone().upcast(),
            fixed: Some(page),
            inner: Inner::Container,
        }
    }

    fn tab_remove(native: &GtkNative, index: i32) {
        if let Inner::Tabs(n) = &native.inner {
            n.remove_page(u32::try_from(index).ok());
        }
    }

    fn tab_set_title(native: &GtkNative, index: i32, title: &str) {
        let Inner::Tabs(n) = &native.inner else {
            return;
        };
        let Some(page) = n.nth_page(u32::try_from(index).ok()) else {
            return;
        };
        // Den Text des vorhandenen Labels ändern: `set_tab_label_text` ersetzt
        // das Label-Widget. Liegt der Mauszeiger gerade darauf, verschickt GTK
        // danach Ereignisse an das freigegebene Label (Absturz unter macOS in
        // `gtk_synthesize_crossing_events`), und der Reiter springt beim Klicken.
        let label = n.tab_label(&page).and_then(|tab| {
            tab.clone()
                .downcast::<gtk::Label>()
                .ok()
                .or_else(|| tab.first_child().and_downcast::<gtk::Label>())
        });
        match label {
            Some(label) => {
                if label.text() != title {
                    label.set_text(title);
                }
            }
            None => n.set_tab_label_text(&page, title),
        }
    }

    fn tabs_set_closable(native: &GtkNative, closable: bool) {
        let Inner::Tabs(n) = &native.inner else {
            return;
        };
        set_class(n.upcast_ref(), TABS_CLOSABLE, closable);
        for i in 0..n.n_pages() {
            if let Some(button) = n
                .nth_page(Some(i))
                .and_then(|p| n.tab_label(&p))
                .and_then(|tab| tab.last_child())
                .and_downcast::<gtk::Button>()
            {
                button.set_visible(closable);
            }
        }
    }

    fn tabs_set_detachable(native: &GtkNative, detachable: bool) {
        if let Inner::Tabs(n) = &native.inner {
            set_class(n.upcast_ref(), TABS_DETACHABLE, detachable);
        }
    }

    fn tabs_set_reorderable(native: &GtkNative, reorderable: bool) {
        if let Inner::Tabs(n) = &native.inner {
            set_class(n.upcast_ref(), TABS_REORDERABLE, reorderable);
        }
    }

    fn tab_move(native: &GtkNative, from: i32, to: i32) {
        if let Inner::Tabs(n) = &native.inner
            && let Some(page) = n.nth_page(u32::try_from(from).ok())
        {
            n.reorder_child(&page, u32::try_from(to).ok());
        }
    }

    fn set_range(native: &GtkNative, _kind: WidgetKind, minimum: i32, maximum: i32) {
        match &native.inner {
            Inner::Spin(s) => s.set_range(f64::from(minimum), f64::from(maximum)),
            Inner::Scale(s) => s.set_range(f64::from(minimum), f64::from(maximum.max(minimum + 1))),
            Inner::Progress { bar, state } => {
                state.range.set((minimum, maximum));
                update_progress(bar, state);
            }
            _ => {}
        }
    }

    fn set_value(native: &GtkNative, _kind: WidgetKind, value: i32) {
        match &native.inner {
            Inner::Spin(s) => s.set_value(f64::from(value)),
            Inner::Scale(s) => s.set_value(f64::from(value)),
            Inner::Progress { bar, state } => {
                state.value.set(value);
                update_progress(bar, state);
            }
            _ => {}
        }
    }

    fn value(native: &GtkNative, _kind: WidgetKind) -> i32 {
        match &native.inner {
            Inner::Spin(s) => s.value_as_int(),
            Inner::Scale(s) => s.value().round() as i32,
            Inner::Progress { state, .. } => state.value.get(),
            _ => 0,
        }
    }

    fn set_vertical(native: &GtkNative, _kind: WidgetKind, vertical: bool) {
        let orientation = if vertical {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        };
        match &native.inner {
            Inner::Scale(s) => {
                s.set_orientation(orientation);
                s.set_inverted(vertical);
            }
            Inner::Progress { bar, .. } => {
                bar.set_orientation(orientation);
                bar.set_inverted(vertical);
            }
            _ => {}
        }
    }

    fn scroll_to(native: &GtkNative, x: i32, y: i32) {
        if let Some(window) = native.outer.downcast_ref::<gtk::ScrolledWindow>() {
            window.hadjustment().set_value(f64::from(x));
            window.vadjustment().set_value(f64::from(y));
        }
    }

    fn scroll_content(native: &GtkNative, content_id: Id) -> GtkNative {
        let Inner::Scroll { content, .. } = &native.inner else {
            let fixed = RufFixed::new(content_id);
            return GtkNative {
                id: content_id,
                outer: fixed.clone().upcast(),
                fixed: Some(fixed),
                inner: Inner::Container,
            };
        };
        content.imp().id.set(content_id);
        GtkNative {
            id: content_id,
            outer: content.clone().upcast(),
            fixed: Some(content.clone()),
            inner: Inner::Container,
        }
    }

    fn set_content_min_size(native: &GtkNative, size: Size) {
        if let Inner::Scroll { content, .. } = &native.inner {
            let w = if size.width > 0 { size.width } else { -1 };
            let h = if size.height > 0 { size.height } else { -1 };
            content.set_size_request(w, h);
        }
    }

    fn set_monospace(native: &GtkNative, _kind: WidgetKind, monospace: bool) {
        match &native.inner {
            Inner::Text { view, .. } => view.set_monospace(monospace),
            Inner::Code(view) => view.set_monospace(monospace),
            Inner::Entry(e) => {
                if monospace {
                    e.add_css_class("monospace");
                } else {
                    e.remove_css_class("monospace");
                }
            }
            _ => {}
        }
    }

    fn set_highlights(native: &GtkNative, spans: &[Span]) {
        let Some((_, buffer)) = text_buffer(native) else {
            return;
        };
        let (start, end) = (buffer.start_iter(), buffer.end_iter());
        let mut old = Vec::new();
        buffer.tag_table().foreach(|tag| {
            if tag.name().is_some_and(|n| n.starts_with("ruf-hl-")) {
                old.push(tag.clone());
            }
        });
        for tag in old {
            buffer.remove_tag(&tag, &start, &end);
        }
        for span in spans {
            let name = format!("ruf-hl-{}-{}", span.color, span.bold);
            let tag = set_tag(&buffer, &name, |tag| {
                tag.set_foreground(Some(&span.color.to_string()));
                if span.bold {
                    tag.set_weight(700);
                }
            });
            let from = buffer.iter_at_offset(span.start as i32);
            let to = buffer.iter_at_offset((span.start + span.len) as i32);
            buffer.apply_tag(&tag, &from, &to);
        }
    }

    fn set_marked_line(native: &GtkNative, line: Option<(usize, Color)>) {
        let Some((_, buffer)) = text_buffer(native) else {
            return;
        };
        let tag = set_tag(&buffer, "ruf-mark", |_| {});
        buffer.remove_tag(&tag, &buffer.start_iter(), &buffer.end_iter());
        if let Some((line, color)) = line
            && let Some(from) = buffer.iter_at_line(line as i32)
        {
            tag.set_paragraph_background(Some(&color.to_string()));
            let mut to = from;
            to.forward_line();
            buffer.apply_tag(&tag, &from, &to);
        }
    }

    fn goto_line(native: &GtkNative, line: usize) {
        if let Some((view, buffer)) = text_buffer(native)
            && let Some(iter) = buffer.iter_at_line(line as i32)
        {
            buffer.place_cursor(&iter);
            view.scroll_to_mark(&buffer.get_insert(), 0.1, false, 0.0, 0.0);
        }
    }

    fn set_language(native: &GtkNative, language: &str) {
        let Inner::Code(view) = &native.inner else {
            return;
        };
        let Ok(buffer) = view.buffer().downcast::<sourceview5::Buffer>() else {
            return;
        };
        let language = (!language.is_empty())
            .then(|| sourceview5::LanguageManager::default().language(language))
            .flatten();
        buffer.set_language(language.as_ref());
        buffer.set_highlight_syntax(language.is_some());
    }

    fn set_diff_marks(native: &GtkNative, marks: &[DiffMark]) {
        let Inner::Code(view) = &native.inner else {
            return;
        };
        let Ok(buffer) = view.buffer().downcast::<sourceview5::Buffer>() else {
            return;
        };
        if let Some(state) = fold_state(&buffer) {
            let mut lines = HashMap::new();
            for mark in marks {
                match mark.kind {
                    // Gelöschte Zeilen: Dreieck an der Zeile danach (VS Code
                    // zeigt es an der Grenze); andere Marken gehen vor.
                    DiffKind::Deleted => {
                        lines
                            .entry((mark.line + 1).max(1))
                            .or_insert(DiffKind::Deleted);
                    }
                    kind => {
                        for line in mark.line..mark.line + mark.count.max(1) {
                            lines.insert(line, kind);
                        }
                    }
                }
            }
            state.borrow_mut().diff = lines;
        }
        redraw_gutter(view);
    }

    fn set_breakpoint_marks(native: &GtkNative, marks: &[BreakpointMark]) {
        let Inner::Code(view) = &native.inner else {
            return;
        };
        let Ok(buffer) = view.buffer().downcast::<sourceview5::Buffer>() else {
            return;
        };
        if let Some(state) = fold_state(&buffer) {
            state.borrow_mut().breakpoints = marks.iter().map(|m| (m.line, m.kind)).collect();
        }
        redraw_gutter(view);
    }

    fn set_button_image(native: &GtkNative, image: Option<&Image>) {
        let Inner::Button(button) = &native.inner else {
            return;
        };
        let text = match button_parts(button) {
            Some((_, label)) => label.text().to_string(),
            None => button.label().map(|l| l.to_string()).unwrap_or_default(),
        };
        let Some(texture) = image.and_then(image_texture) else {
            button.set_child(None::<&gtk::Widget>);
            button.set_label(&text);
            return;
        };
        let picture = gtk::Image::from_paintable(Some(&texture));
        if let Some(size) = image.and_then(Image::display_size) {
            picture.set_pixel_size(size.width.max(size.height));
        }
        let label = gtk::Label::new(Some(&text));
        label.set_visible(!text.is_empty());
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.set_halign(gtk::Align::Center);
        row.append(&picture);
        row.append(&label);
        button.set_child(Some(&row));
    }

    fn set_pictures(native: &GtkNative, _kind: WidgetKind, images: &[Image]) {
        match &native.inner {
            Inner::Picture(picture) => {
                let texture = images.first().and_then(image_texture);
                picture.set_paintable(texture.as_ref());
            }
            Inner::Gallery {
                flow,
                scroll,
                state,
            } => {
                state.borrow_mut().images = images.to_vec();
                fill_gallery(flow, scroll, &state.borrow());
            }
            _ => {}
        }
    }

    fn set_image_fit(native: &GtkNative, _kind: WidgetKind, fit: ImageFit) {
        match &native.inner {
            Inner::Picture(picture) => picture.set_content_fit(content_fit(fit)),
            Inner::Gallery {
                flow,
                scroll,
                state,
            } => {
                state.borrow_mut().fit = fit;
                fill_gallery(flow, scroll, &state.borrow());
            }
            _ => {}
        }
    }

    fn set_gallery(native: &GtkNative, gallery: crate::Gallery) {
        if let Inner::Gallery {
            flow,
            scroll,
            state,
        } = &native.inner
        {
            state.borrow_mut().gallery = gallery;
            fill_gallery(flow, scroll, &state.borrow());
        }
    }

    fn set_execution_line(native: &GtkNative, line: Option<usize>) {
        let Inner::Code(view) = &native.inner else {
            return;
        };
        let Ok(buffer) = view.buffer().downcast::<sourceview5::Buffer>() else {
            return;
        };
        if let Some(state) = fold_state(&buffer) {
            state.borrow_mut().execution = line;
        }
        let tag = set_tag(buffer.upcast_ref(), EXECUTION_TAG, |tag| {
            tag.set_paragraph_background(Some("rgba(255, 200, 0, 0.28)"));
        });
        buffer.remove_tag(&tag, &buffer.start_iter(), &buffer.end_iter());
        if let Some(line) = line
            && let Some(from) = buffer.iter_at_line(line.saturating_sub(1) as i32)
        {
            let mut to = from;
            to.forward_line();
            buffer.apply_tag(&tag, &from, &to);
        }
        redraw_gutter(view);
    }

    fn set_line_marks(native: &GtkNative, marks: &[LineMark]) {
        let Inner::Code(view) = &native.inner else {
            return;
        };
        let Ok(buffer) = view.buffer().downcast::<sourceview5::Buffer>() else {
            return;
        };
        if let Some(state) = fold_state(&buffer) {
            let mut state = state.borrow_mut();
            state.line_marks = marks.to_vec();
            place_line_marks(&buffer, &state);
        }
    }

    fn folds(native: &GtkNative) -> Vec<Fold> {
        let Inner::Code(view) = &native.inner else {
            return Vec::new();
        };
        view.buffer()
            .downcast::<sourceview5::Buffer>()
            .ok()
            .and_then(|buffer| fold_state(&buffer))
            .map(|state| state.borrow().regions.clone())
            .unwrap_or_default()
    }

    fn set_folded(native: &GtkNative, line: usize, folded: bool) {
        if let Inner::Code(view) = &native.inner
            && let Ok(buffer) = view.buffer().downcast::<sourceview5::Buffer>()
        {
            set_folded(&buffer, line, folded);
        }
    }

    fn cursor(native: &GtkNative) -> (usize, usize) {
        let Inner::Code(view) = &native.inner else {
            return (1, 0);
        };
        let buffer = view.buffer();
        let iter = buffer.iter_at_mark(&buffer.get_insert());
        (iter.line() as usize + 1, iter.line_offset() as usize)
    }

    fn set_cursor(native: &GtkNative, line: usize, column: usize) {
        let Inner::Code(view) = &native.inner else {
            return;
        };
        let buffer = view.buffer();
        let line = line.saturating_sub(1) as i32;
        if let Some(mut iter) = buffer.iter_at_line(line) {
            let length = iter.chars_in_line();
            iter.set_line_offset((column as i32).min((length - 1).max(0)));
            buffer.place_cursor(&iter);
            view.scroll_to_mark(&buffer.get_insert(), 0.1, false, 0.0, 0.0);
        }
    }

    fn apply_completion(native: &GtkNative, text: &str) {
        if let Inner::Code(view) = &native.inner {
            replace_word_before_cursor(view, text);
        }
    }

    fn show_completions(native: &GtkNative, items: &[Completion]) {
        let Inner::Code(view) = &native.inner else {
            return;
        };
        close_completions();
        if items.is_empty() {
            return;
        }
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Browse);
        for item in items {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            row.set_margin_start(6);
            row.set_margin_end(6);
            let label = gtk::Label::new(Some(&item.label));
            label.set_xalign(0.0);
            label.set_hexpand(true);
            row.append(&label);
            if let Some(detail) = &item.detail {
                let detail = gtk::Label::new(Some(detail));
                detail.add_css_class("dim-label");
                detail.set_ellipsize(pango::EllipsizeMode::End);
                detail.set_max_width_chars(40);
                row.append(&detail);
            }
            list.append(&row);
        }
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_child(Some(&list));
        scroll.set_propagate_natural_height(true);
        scroll.set_propagate_natural_width(true);
        scroll.set_max_content_height(260);
        scroll.set_min_content_width(260);
        let popover = completion_popover(view);
        popover.set_child(Some(&scroll));
        // Am Cursor öffnen.
        let buffer = view.buffer();
        let cursor = buffer.iter_at_mark(&buffer.get_insert());
        let location = view.iter_location(&cursor);
        let (x, y) =
            view.buffer_to_window_coords(gtk::TextWindowType::Widget, location.x(), location.y());
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, location.height())));

        let inserts: Vec<String> = items.iter().map(|i| i.insert.clone()).collect();
        let (v, p) = (view.clone(), popover.clone());
        list.connect_row_activated(move |_, row| {
            if let Some(text) = usize::try_from(row.index())
                .ok()
                .and_then(|i| inserts.get(i))
            {
                replace_word_before_cursor(&v, text);
            }
            p.popdown();
            v.grab_focus();
        });
        if let Some(first) = list.row_at_index(0) {
            list.select_row(Some(&first));
        }
        COMPLETION.with(|c| *c.borrow_mut() = Some(popover.downgrade()));
        popover.popup();
        list.grab_focus();
    }

    fn set_shapes(native: &GtkNative, shapes: &[Shape]) {
        if let Inner::Canvas {
            area,
            shapes: store,
            ..
        } = &native.inner
        {
            *store.borrow_mut() = shapes.to_vec();
            area.queue_draw();
        }
    }

    fn set_tree_rows(native: &GtkNative, rows: &[TreeRow]) {
        let Inner::Tree(list) = &native.inner else {
            return;
        };
        let id = native.id;
        list.remove_all();
        for (index, row) in rows.iter().enumerate() {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            line.set_margin_start(4 + row.depth as i32 * 16);
            line.set_margin_top(2);
            line.set_margin_bottom(2);
            // Symbol und Platzhalter gleich breit: Kinder sind sauber eingerückt.
            let toggle = gtk::Label::new(Some(match (row.has_children, row.expanded) {
                (false, _) => "",
                (true, true) => "▾",
                (true, false) => "▸",
            }));
            toggle.set_size_request(14, -1);
            if row.has_children {
                let click = gtk::GestureClick::new();
                click.connect_pressed(move |g, _, _, _| {
                    g.set_state(gtk::EventSequenceState::Claimed);
                    notify(id, Notify::TreeToggled(index));
                });
                toggle.add_controller(click);
            }
            line.append(&toggle);
            let label = gtk::Label::new(Some(&row.text));
            label.set_xalign(0.0);
            label.set_hexpand(true);
            label.set_ellipsize(pango::EllipsizeMode::Middle);
            let colored = |label: &gtk::Label, text: &str| {
                if let Some(c) = row.color {
                    label.set_markup(&format!(
                        "<span foreground=\"#{:02x}{:02x}{:02x}\">{}</span>",
                        c.r,
                        c.g,
                        c.b,
                        glib::markup_escape_text(text)
                    ));
                }
            };
            colored(&label, &row.text);
            line.append(&label);
            if let Some(badge) = &row.badge {
                let badge_label = gtk::Label::new(Some(badge));
                badge_label.set_margin_end(6);
                colored(&badge_label, badge);
                line.append(&badge_label);
            }
            list.append(&line);
        }
    }

    fn set_table_columns(native: &GtkNative, columns: &[Column]) {
        let Inner::Table(t) = &native.inner else {
            return;
        };
        let id = native.id;
        while let Some(column) = t
            .view
            .columns()
            .item(0)
            .and_downcast::<gtk::ColumnViewColumn>()
        {
            t.view.remove_column(&column);
        }
        for (index, spec) in columns.iter().enumerate() {
            let factory = gtk::SignalListItemFactory::new();
            let xalign = match spec.align {
                Align::Left => 0.0,
                Align::Center => 0.5,
                Align::Right => 1.0,
            };
            let selection = t.selection.downgrade();
            let outer = t.scroll.downgrade();
            let view = t.view.downgrade();
            factory.connect_setup(move |_, item| {
                let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let label = gtk::Label::new(None);
                label.set_xalign(xalign);
                label.set_hexpand(true);
                label.set_ellipsize(pango::EllipsizeMode::End);
                label.set_margin_start(4);
                label.set_margin_end(4);
                // Rechtsklick wählt die Zeile und meldet sich als Mausereignis
                // (Koordinaten relativ zur Tabelle) – wie bei der Baumansicht.
                let click = gtk::GestureClick::new();
                click.set_button(gdk::BUTTON_SECONDARY);
                let row = item.downgrade();
                let (selection, outer) = (selection.clone(), outer.clone());
                click.connect_pressed(move |g, _, x, y| {
                    let (Some(row), Some(selection)) = (row.upgrade(), selection.upgrade()) else {
                        return;
                    };
                    selection.set_selected(row.position());
                    let at = outer.upgrade().zip(g.widget()).and_then(|(outer, cell)| {
                        cell.compute_point(&outer, &gtk::graphene::Point::new(x as f32, y as f32))
                    });
                    let (x, y) = at.map_or((x, y), |p| (f64::from(p.x()), f64::from(p.y())));
                    notify(
                        id,
                        Notify::Mouse(MouseEvent {
                            action: MouseAction::Pressed,
                            x: x as i32,
                            y: y as i32,
                            button: 3,
                            modifiers: modifiers(g.current_event_state()),
                        }),
                    );
                });
                label.add_controller(click);
                table_row_drag(id, &label, item, &view);
                item.set_child(Some(&label));
            });
            factory.connect_bind(move |_, item| {
                let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let (Some(label), Some(row)) = (
                    item.child().and_downcast::<gtk::Label>(),
                    item.item().and_downcast::<glib::BoxedAnyObject>(),
                ) else {
                    return;
                };
                let row = row.borrow::<Rc<Row>>();
                label.set_text(row.cell(index));
                let attributes = row.color.map(|c| {
                    let list = pango::AttrList::new();
                    list.insert(pango::AttrColor::new_foreground(
                        u16::from(c.r) * 257,
                        u16::from(c.g) * 257,
                        u16::from(c.b) * 257,
                    ));
                    list
                });
                label.set_attributes(attributes.as_ref());
            });
            let column = gtk::ColumnViewColumn::new(Some(&spec.title), Some(factory));
            column.set_id(Some(&index.to_string()));
            column.set_resizable(spec.resizable);
            column.set_expand(spec.stretch);
            if spec.width > 0 {
                column.set_fixed_width(spec.width.max(spec.min_width));
            }
            let min = spec.min_width;
            column.connect_fixed_width_notify(move |c| {
                let width = c.fixed_width();
                if width >= 0 && width < min {
                    c.set_fixed_width(min);
                }
            });
            if spec.sort != SortKind::None {
                // Sortiert wird im Kern; diese Sortierung lässt alles, wie es ist.
                column.set_sorter(Some(&gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal)));
            }
            t.view.append_column(&column);
        }
    }

    fn set_table_rows(native: &GtkNative, rows: &[Rc<Row>]) {
        let Inner::Table(t) = &native.inner else {
            return;
        };
        let adjustment = t.scroll.vadjustment();
        let value = adjustment.value();
        let objects: Vec<glib::BoxedAnyObject> = rows
            .iter()
            .map(|r| glib::BoxedAnyObject::new(r.clone()))
            .collect();
        t.store.splice(0, t.store.n_items(), &objects);
        // Die Scrollposition bleibt; GTK misst die neuen Zeilen erst später,
        // darum noch einmal, sobald die Ansicht wieder ruht.
        adjustment.set_value(value);
        if let Some(old) = t.restore.borrow_mut().take() {
            old.remove();
        }
        let state = Rc::downgrade(t);
        let source = glib::idle_add_local_once(move || {
            if let Some(state) = state.upgrade() {
                state.restore.borrow_mut().take();
                state.scroll.vadjustment().set_value(value);
            }
        });
        *t.restore.borrow_mut() = Some(source);
    }

    fn set_table_sort(native: &GtkNative, sort: Option<(usize, SortOrder)>) {
        let Inner::Table(t) = &native.inner else {
            return;
        };
        let column = sort.and_then(|(index, _)| {
            t.view
                .columns()
                .item(index as u32)
                .and_downcast::<gtk::ColumnViewColumn>()
        });
        let order = match sort {
            Some((_, SortOrder::Descending)) => gtk::SortType::Descending,
            _ => gtk::SortType::Ascending,
        };
        // GTK merkt sich frühere Spalten als zweite Ebene und zeigt auch für
        // sie einen Pfeil; sortiert wird aber nur nach einer.
        t.view.sort_by_column(None, gtk::SortType::Ascending);
        if column.is_some() {
            t.view.sort_by_column(column.as_ref(), order);
        }
    }

    fn set_table_reorderable(native: &GtkNative, reorderable: bool) {
        if let Inner::Table(t) = &native.inner {
            if reorderable {
                t.view.add_css_class(TABLE_REORDERABLE);
            } else {
                t.view.remove_css_class(TABLE_REORDERABLE);
            }
        }
    }

    fn table_scroll_to(native: &GtkNative, index: usize) {
        let Inner::Table(t) = &native.inner else {
            return;
        };
        // Ein ausstehendes Wiederherstellen der alten Lage würde das überschreiben.
        if let Some(old) = t.restore.borrow_mut().take() {
            old.remove();
        }
        // Den Tastaturfokus nur mitnehmen, wenn er schon in der Tabelle ist
        // (Typeahead, Pfeiltasten gehen dann von der Zeile aus weiter); sonst
        // bliebe er z. B. einem Eingabefeld nicht erhalten.
        let focused = t
            .view
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|f| f == *t.view.upcast_ref::<gtk::Widget>() || f.is_ancestor(&t.view));
        let flags = if focused {
            gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT
        } else {
            gtk::ListScrollFlags::NONE
        };
        if (index as u32) < t.store.n_items() {
            t.view
                .scroll_to(index as u32, None::<&gtk::ColumnViewColumn>, flags, None);
        }
    }

    fn set_menu_bar(window: &GtkNative, bar: &MenuBar) {
        let (Inner::Window(w), Some(fixed)) = (&window.inner, &window.fixed) else {
            return;
        };
        let group = gio::SimpleActionGroup::new();
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_scope(gtk::ShortcutScope::Global);
        // Menükürzel vor dem fokussierten Widget: Strg+Enter in einem
        // Textfeld löst den Menüeintrag aus statt einen Zeilenumbruch.
        shortcuts.set_propagation_phase(gtk::PropagationPhase::Capture);
        let model = gio::Menu::new();
        let mut counter = 0;
        for (title, menu) in bar {
            let sub = build_menu(
                menu,
                "rufbar",
                &group,
                &mut counter,
                window.id,
                Some(&shortcuts),
            );
            model.append_submenu(Some(title), &sub);
        }
        w.insert_action_group("rufbar", Some(&group));
        let old = MENU_SHORTCUTS.with(|m| m.borrow_mut().insert(window.id, shortcuts.clone()));
        if let Some(old) = old {
            w.remove_controller(&old);
        }
        w.add_controller(shortcuts);

        // Fensterinhalt: Menüleiste über dem Container der Kinder.
        let column = match w.child().and_then(|c| c.downcast::<gtk::Box>().ok()) {
            Some(column) => column,
            None => {
                w.set_child(None::<&gtk::Widget>);
                let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
                fixed.set_vexpand(true);
                fixed.set_hexpand(true);
                column.append(fixed);
                w.set_child(Some(&column));
                column
            }
        };
        if let Some(old) = column
            .first_child()
            .filter(|c| c.is::<gtk::PopoverMenuBar>())
        {
            column.remove(&old);
        }
        if !bar.is_empty() {
            column.prepend(&gtk::PopoverMenuBar::from_model(Some(&model)));
        }
    }

    fn watch_drop(native: &GtkNative, _kind: WidgetKind) {
        let target: gtk::Widget = match &native.inner {
            Inner::Window(_) => native
                .fixed
                .clone()
                .map(|f| f.upcast())
                .unwrap_or(native.outer.clone()),
            _ => native.outer.clone(),
        };
        target.add_controller(drop_target(native.id));
    }

    fn watch_context_menu(native: &GtkNative, _kind: WidgetKind) {
        let id = native.id;
        let target: gtk::Widget = match &native.inner {
            Inner::Window(_) => native
                .fixed
                .clone()
                .map(|f| f.upcast())
                .unwrap_or(native.outer.clone()),
            _ => native.outer.clone(),
        };
        let gesture = gtk::GestureClick::new();
        gesture.set_button(gdk::BUTTON_SECONDARY);
        gesture.connect_pressed(move |gesture, _, x, y| {
            // Beanspruchen: das Elternteil bekommt denselben Klick nicht auch noch.
            gesture.set_state(gtk::EventSequenceState::Claimed);
            notify(id, Notify::ContextMenu(x as i32, y as i32));
        });
        target.add_controller(gesture);
    }

    fn set_extra_menu(native: &GtkNative, _kind: WidgetKind, window: &GtkNative, menu: &Menu) {
        let (Inner::Code(view), Inner::Window(w)) = (&native.inner, &window.inner) else {
            return;
        };
        let group = gio::SimpleActionGroup::new();
        let mut counter = 0;
        let prefix = format!("rufextra{}", EXTRA_MENUS.with(|n| n.replace(n.get() + 1)));
        let model = build_menu(menu, &prefix, &group, &mut counter, window.id, None);
        w.insert_action_group(&prefix, Some(&group));
        view.set_extra_menu(Some(&model));
    }

    fn selected_text(native: &GtkNative, _kind: WidgetKind) -> Option<String> {
        let buffer = match &native.inner {
            Inner::Code(view) => view.buffer(),
            _ => return None,
        };
        let (start, end) = buffer.selection_bounds()?;
        Some(buffer.text(&start, &end, false).to_string())
    }

    fn popup_menu(
        native: &GtkNative,
        _kind: WidgetKind,
        window: &GtkNative,
        menu: &Menu,
        x: i32,
        y: i32,
    ) {
        let Inner::Window(w) = &window.inner else {
            return;
        };
        let group = gio::SimpleActionGroup::new();
        let mut counter = 0;
        let model = build_menu(menu, "rufpop", &group, &mut counter, window.id, None);
        w.insert_action_group("rufpop", Some(&group));
        let anchor = match &native.inner {
            Inner::Window(_) => native
                .fixed
                .clone()
                .map(|f| f.upcast())
                .unwrap_or(native.outer.clone()),
            _ => native.outer.clone(),
        };
        let popover = CONTEXT_MENUS.with(|m| {
            let mut menus = m.borrow_mut();
            if let Some((_, popover)) = menus
                .iter()
                .find(|(a, _)| a.upgrade().as_ref() == Some(&anchor))
            {
                return popover.clone();
            }
            let popover = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
            popover.set_parent(&anchor);
            popover.set_has_arrow(false);
            menus.push((anchor.downgrade(), popover.clone()));
            popover
        });
        popover.set_menu_model(Some(&model));
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, 1)));
        // Erst nach dem laufenden Ereignis öffnen: Aus einem Mausdruck heraus
        // (Rechtsklick) misst GTK das Popover sonst zu klein – der letzte
        // Eintrag ist abgeschnitten.
        glib::idle_add_local_once(move || popover.popup());
    }

    fn open_file(
        parent: Option<&GtkNative>,
        title: &str,
        filters: &[FileFilter],
    ) -> Option<PathBuf> {
        let dialog = file_dialog(title, filters);
        run_file_dialog(|done| {
            dialog.open(
                parent.and_then(window_of).as_ref(),
                None::<&gio::Cancellable>,
                move |r| done(r.ok().and_then(|f| f.path())),
            )
        })
    }

    fn save_file(
        parent: Option<&GtkNative>,
        title: &str,
        name: &str,
        filters: &[FileFilter],
    ) -> Option<PathBuf> {
        let dialog = file_dialog(title, filters);
        dialog.set_initial_name(Some(name));
        run_file_dialog(|done| {
            dialog.save(
                parent.and_then(window_of).as_ref(),
                None::<&gio::Cancellable>,
                move |r| done(r.ok().and_then(|f| f.path())),
            )
        })
    }

    fn choose_folder(parent: Option<&GtkNative>, title: &str) -> Option<PathBuf> {
        let dialog = file_dialog(title, &[]);
        run_file_dialog(|done| {
            dialog.select_folder(
                parent.and_then(window_of).as_ref(),
                None::<&gio::Cancellable>,
                move |r| done(r.ok().and_then(|f| f.path())),
            )
        })
    }

    fn set_window_position(window: &GtkNative, x: i32, y: i32) -> bool {
        let Inner::Window(w) = &window.inner else {
            return false;
        };
        if !position::supported(&WidgetExt::display(w)) {
            return false;
        }
        if w.is_mapped() {
            position::set(w, x, y)
        } else {
            PENDING_POSITIONS.with(|p| p.borrow_mut().insert(window.id, (x, y)));
            true
        }
    }

    fn window_position(window: &GtkNative) -> Option<Point> {
        match &window.inner {
            Inner::Window(w) if w.is_mapped() => position::get(w),
            _ => None,
        }
    }

    fn set_window_decorated(window: &GtkNative, decorated: bool) {
        if let Inner::Window(w) = &window.inner {
            w.set_decorated(decorated);
        }
    }

    fn window_frame(window: &GtkNative) -> Option<Rect> {
        match &window.inner {
            Inner::Window(w) if w.is_mapped() && position::supported(&WidgetExt::display(w)) => {
                position::frame(w)
            }
            _ => None,
        }
    }

    fn set_window_frame(window: &GtkNative, frame: Rect) -> bool {
        match &window.inner {
            Inner::Window(w) if w.is_mapped() && position::supported(&WidgetExt::display(w)) => {
                if w.is_maximized() {
                    w.unmaximize();
                }
                position::set_frame(w, frame)
            }
            _ => false,
        }
    }

    fn window_work_area(window: &GtkNative) -> Option<Rect> {
        let Inner::Window(w) = &window.inner else {
            return None;
        };
        if position::supported(&WidgetExt::display(w))
            && let Some(area) = position::work_area(w)
        {
            return Some(area);
        }
        // Sonst wenigstens der ganze Bildschirm des Fensters.
        let display = WidgetExt::display(w);
        let monitor = w
            .surface()
            .and_then(|s| display.monitor_at_surface(&s))
            .or_else(|| primary_monitor(&display))?;
        let g = monitor.geometry();
        Some(Rect::new(g.x(), g.y(), g.width(), g.height()))
    }

    fn set_window_shadow(window: &GtkNative, shadow: bool) {
        let Inner::Window(w) = &window.inner else {
            return;
        };
        thread_local! {
            static LOADED: Cell<bool> = const { Cell::new(false) };
        }
        if !LOADED.replace(true)
            && let Some(display) = gtk::gdk::Display::default()
        {
            // GTK berechnet die Schattenbreite aus box-shadow und margin von
            // `decoration`; beide null → kein unsichtbarer Rand.
            let provider = gtk::CssProvider::new();
            provider.load_from_string(
                "window.ruf-no-shadow decoration { box-shadow: none; margin: 0; }",
            );
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
        set_class(w.upcast_ref(), "ruf-no-shadow", !shadow);
    }

    fn set_window_maximizable(window: &GtkNative, maximizable: bool) {
        let Inner::Window(w) = &window.inner else {
            return;
        };
        NOT_MAXIMIZABLE.with(|n| {
            let mut n = n.borrow_mut();
            if maximizable {
                n.remove(&window.id);
            } else {
                n.insert(window.id);
            }
        });
        if w.is_realized() {
            apply_maximizable(w, maximizable);
        }
        if !maximizable && w.is_maximized() {
            w.unmaximize();
        }
    }

    fn screen_rect() -> Option<Rect> {
        let display = gdk::Display::default()?;
        let monitor = primary_monitor(&display)?;
        let g = monitor.geometry();
        Some(Rect::new(g.x(), g.y(), g.width(), g.height()))
    }

    fn image_size(image: &Image) -> Option<Size> {
        let surface = image_surface(image)?;
        Some(Size::new(surface.width(), surface.height()))
    }

    fn set_app_icon(name: &str, icons: &[(u32, &[u8])]) -> bool {
        set_app_icon(name, icons).is_some()
    }
}

/// Der Hauptbildschirm (unter X11 der primäre, sonst der erste).
fn primary_monitor(display: &gdk::Display) -> Option<gdk::Monitor> {
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(x11) = display.downcast_ref::<gdk4_x11::X11Display>()
        && let Some(monitor) = x11.primary_monitor().downcast::<gdk::Monitor>().ok()
    {
        return Some(monitor);
    }
    display.monitors().item(0)?.downcast::<gdk::Monitor>().ok()
}

/// Legt die Symbole als `hicolor`-Thema in den Cache-Ordner, nimmt ihn in
/// den Suchpfad des Symbolthemas auf und setzt `name` als Symbol aller
/// Fenster (GTK reicht es unter X11 und Windows an das System weiter).
fn set_app_icon(name: &str, icons: &[(u32, &[u8])]) -> Option<()> {
    if icons.is_empty() || name.contains(['/', '\\']) {
        return None;
    }
    let root = glib::user_cache_dir().join("ruf-icons").join(name);
    let theme_dir = root.join("hicolor");
    let mut dirs = Vec::new();
    for (size, data) in icons {
        let dir = format!("{size}x{size}/apps");
        let path = theme_dir.join(&dir);
        std::fs::create_dir_all(&path).ok()?;
        let file = path.join(format!("{name}.png"));
        if std::fs::read(&file).ok().as_deref() != Some(*data) {
            std::fs::write(&file, data).ok()?;
        }
        dirs.push((dir, *size));
    }
    // Ohne index.theme findet GTK die Größenordner nicht.
    let mut index = String::from("[Icon Theme]\nName=Hicolor\nComment=RUF\nDirectories=");
    index.push_str(
        &dirs
            .iter()
            .map(|(d, _)| d.as_str())
            .collect::<Vec<_>>()
            .join(","),
    );
    index.push('\n');
    for (dir, size) in &dirs {
        index.push_str(&format!(
            "\n[{dir}]\nSize={size}\nContext=Applications\nType=Fixed\n"
        ));
    }
    let index_file = theme_dir.join("index.theme");
    if std::fs::read_to_string(&index_file).ok().as_deref() != Some(index.as_str()) {
        std::fs::write(&index_file, index).ok()?;
    }
    let display = gdk::Display::default()?;
    let theme = gtk::IconTheme::for_display(&display);
    let root = root.to_string_lossy().into_owned();
    if !theme
        .search_path()
        .iter()
        .any(|p| p.to_string_lossy() == root)
    {
        theme.add_search_path(&root);
    }
    gtk::Window::set_default_icon_name(name);
    Some(())
}

/// Bild und Text eines Knopfs mit Bild (`None` = schlichter Knopf).
fn button_parts(button: &gtk::Button) -> Option<(gtk::Image, gtk::Label)> {
    let row = button.child()?.downcast::<gtk::Box>().ok()?;
    let picture = row.first_child()?.downcast::<gtk::Image>().ok()?;
    let label = row.last_child()?.downcast::<gtk::Label>().ok()?;
    Some((picture, label))
}

thread_local! {
    /// Bilder als GDK-Texturen (für Knöpfe) nach [`Image`]-Kennung.
    static TEXTURES: RefCell<HashMap<u64, Option<gdk::Texture>>> = RefCell::new(HashMap::new());
}

fn image_texture(image: &Image) -> Option<gdk::Texture> {
    TEXTURES.with(|cache| {
        cache
            .borrow_mut()
            .entry(image.id())
            .or_insert_with(|| match image.tone() {
                None => gdk::Texture::from_bytes(&glib::Bytes::from(image.bytes())).ok(),
                // Gamma und Deckkraft: aus der getönten Cairo-Fläche.
                Some(_) => toned_texture(&image_surface(image)?),
            })
            .clone()
    })
}

/// Eine Cairo-Fläche (ARGB32, vormultipliziert) als GDK-Textur.
fn toned_texture(surface: &gtk::cairo::ImageSurface) -> Option<gdk::Texture> {
    let (w, h, stride) = (surface.width(), surface.height(), surface.stride());
    let mut copy = None;
    surface
        .with_data(|data| copy = Some(glib::Bytes::from(data)))
        .ok()?;
    let bytes = copy?;
    let format = if cfg!(target_endian = "little") {
        gdk::MemoryFormat::B8g8r8a8Premultiplied
    } else {
        gdk::MemoryFormat::A8r8g8b8Premultiplied
    };
    Some(gdk::MemoryTexture::new(w, h, format, &bytes, usize::try_from(stride).ok()?).upcast())
}

fn content_fit(fit: ImageFit) -> gtk::ContentFit {
    match fit {
        ImageFit::Contain => gtk::ContentFit::Contain,
        ImageFit::Cover => gtk::ContentFit::Cover,
        ImageFit::Stretch => gtk::ContentFit::Fill,
        ImageFit::Center => gtk::ContentFit::ScaleDown,
    }
}

/// Baut die Bilder einer Galerie nach `state` neu (Auswahl aufgehoben).
fn fill_gallery(flow: &gtk::FlowBox, scroll: &gtk::ScrolledWindow, state: &GalleryState) {
    use crate::GalleryLayout;
    let g = state.gallery;
    let (orientation, per_line, policy) = match g.layout {
        // Eine Zeile: senkrecht ausgerichtete Box mit einem Bild je „Zeile“.
        GalleryLayout::Horizontal => (
            gtk::Orientation::Vertical,
            1,
            (gtk::PolicyType::Automatic, gtk::PolicyType::Never),
        ),
        GalleryLayout::Vertical => (
            gtk::Orientation::Horizontal,
            1,
            (gtk::PolicyType::Never, gtk::PolicyType::Automatic),
        ),
        GalleryLayout::Grid => (
            gtk::Orientation::Horizontal,
            1000,
            (gtk::PolicyType::Never, gtk::PolicyType::Automatic),
        ),
    };
    flow.set_orientation(orientation);
    flow.set_min_children_per_line(1);
    flow.set_max_children_per_line(per_line);
    let spacing = u32::try_from(g.spacing).unwrap_or(0);
    flow.set_row_spacing(spacing);
    flow.set_column_spacing(spacing);
    scroll.set_policy(policy.0, policy.1);
    flow.remove_all();
    for image in &state.images {
        let picture = gtk::Picture::new();
        picture.set_paintable(image_texture(image).as_ref());
        picture.set_content_fit(content_fit(state.fit));
        picture.set_can_shrink(true);
        picture.set_size_request(g.thumb.width.max(1), g.thumb.height.max(1));
        let child = gtk::FlowBoxChild::new();
        child.set_child(Some(&picture));
        flow.append(&child);
    }
}

thread_local! {
    /// Dekodierte Bilder nach [`Image`]-Kennung.
    static IMAGES: RefCell<HashMap<u64, Option<gtk::cairo::ImageSurface>>> =
        RefCell::new(HashMap::new());
}

/// Das Bild als Cairo-Fläche (einmal dekodiert, dann aus dem Speicher).
fn image_surface(image: &Image) -> Option<gtk::cairo::ImageSurface> {
    IMAGES.with(|cache| {
        cache
            .borrow_mut()
            .entry(image.id())
            .or_insert_with(|| decode_image(image.bytes(), image.tone()))
            .clone()
    })
}

fn decode_image(bytes: &[u8], tone: Option<(f32, f32)>) -> Option<gtk::cairo::ImageSurface> {
    let texture = gdk::Texture::from_bytes(&glib::Bytes::from(bytes)).ok()?;
    let (w, h) = (texture.width(), texture.height());
    let mut surface = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, w, h).ok()?;
    let stride = surface.stride() as usize;
    {
        let mut data = surface.data().ok()?;
        // Cairo ARGB32 = vormultipliziert, in Speicherreihenfolge BGRA auf
        // Little-Endian – genau das liefert `download`.
        texture.download(&mut data, stride);
        if let Some((gamma, opacity)) = tone {
            apply_tone(&mut data, gamma, opacity);
        }
    }
    surface.mark_dirty();
    Some(surface)
}

/// Gamma und Deckkraft auf vormultiplizierte BGRA-Pixel (Cairo ARGB32).
fn apply_tone(data: &mut [u8], gamma: f32, opacity: f32) {
    let table: Vec<f32> = (0..=255u32)
        .map(|c| (c as f32 / 255.0).powf(1.0 / gamma))
        .collect();
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha = pixel[3];
        if alpha == 0 {
            continue;
        }
        let a = f32::from(alpha) / 255.0;
        let new_alpha = a * opacity;
        for channel in &mut pixel[..3] {
            // Entmultiplizieren, Kurve, mit der neuen Deckkraft multiplizieren.
            let straight = ((f32::from(*channel) / a).round() as usize).min(255);
            *channel = (table[straight] * new_alpha * 255.0).round() as u8;
        }
        pixel[3] = (new_alpha * 255.0).round() as u8;
    }
}

fn draw_image(cr: &gtk::cairo::Context, rect: Rect, image: &Image, fit: ImageFit) {
    let Some(surface) = image_surface(image) else {
        return;
    };
    let (iw, ih) = (f64::from(surface.width()), f64::from(surface.height()));
    if iw <= 0.0 || ih <= 0.0 || rect.width <= 0 || rect.height <= 0 {
        return;
    }
    let (rw, rh) = (f64::from(rect.width), f64::from(rect.height));
    let (sx, sy) = match fit {
        ImageFit::Contain => {
            let s = (rw / iw).min(rh / ih);
            (s, s)
        }
        ImageFit::Cover => {
            let s = (rw / iw).max(rh / ih);
            (s, s)
        }
        ImageFit::Stretch => (rw / iw, rh / ih),
        ImageFit::Center => (1.0, 1.0),
    };
    let x = f64::from(rect.x) + (rw - iw * sx) / 2.0;
    let y = f64::from(rect.y) + (rh - ih * sy) / 2.0;
    let _ = cr.save();
    // Überstand (Cover, Center) abschneiden.
    cr.rectangle(f64::from(rect.x), f64::from(rect.y), rw, rh);
    cr.clip();
    cr.translate(x, y);
    cr.scale(sx, sy);
    if cr.set_source_surface(&surface, 0.0, 0.0).is_ok() {
        cr.source().set_filter(gtk::cairo::Filter::Best);
        let _ = cr.paint();
    }
    let _ = cr.restore();
}

// --- Zeichenfläche ---------------------------------------------------------------------

fn set_color(cr: &gtk::cairo::Context, color: Color) {
    let (r, g, b) = color.to_f32();
    cr.set_source_rgb(f64::from(r), f64::from(g), f64::from(b));
}

fn rounded_rect(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, radius: f64) {
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    if r <= 0.0 {
        cr.rectangle(x, y, w, h);
        return;
    }
    use std::f64::consts::{FRAC_PI_2, PI};
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

/// Schrift für Text auf der Zeichenfläche (`base` = Schrift des Widgets).
fn text_font(
    base: Option<&pango::FontDescription>,
    size: i32,
    bold: bool,
    italic: bool,
    monospace: bool,
) -> pango::FontDescription {
    let mut font = base.cloned().unwrap_or_default();
    if monospace {
        font.set_family("Monospace");
    }
    font.set_absolute_size(f64::from(size) * f64::from(pango::SCALE));
    font.set_weight(if bold {
        pango::Weight::Bold
    } else {
        pango::Weight::Normal
    });
    if italic {
        font.set_style(pango::Style::Italic);
    }
    font
}

fn draw_shapes(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, shapes: &[Shape]) {
    let base = area.pango_context().font_description().unwrap_or_default();
    cr.set_line_width(1.0);
    for shape in shapes {
        match shape {
            Shape::Rect {
                rect,
                fill,
                stroke,
                radius,
                dashed,
            } => {
                // Halbe Pixel: scharfe 1-px-Linien.
                let (x, y) = (f64::from(rect.x) + 0.5, f64::from(rect.y) + 0.5);
                let (w, h) = (
                    f64::from(rect.width - 1).max(0.0),
                    f64::from(rect.height - 1).max(0.0),
                );
                rounded_rect(cr, x, y, w, h, f64::from(*radius));
                if let Some(color) = fill {
                    set_color(cr, *color);
                    let _ = cr.fill_preserve();
                }
                if let Some(color) = stroke {
                    set_color(cr, *color);
                    if *dashed {
                        cr.set_dash(&[4.0, 3.0], 0.0);
                    }
                    let _ = cr.stroke_preserve();
                    cr.set_dash(&[], 0.0);
                }
                cr.new_path();
            }
            Shape::Line { from, to, color } => {
                set_color(cr, *color);
                cr.move_to(f64::from(from.x) + 0.5, f64::from(from.y) + 0.5);
                cr.line_to(f64::from(to.x) + 0.5, f64::from(to.y) + 0.5);
                let _ = cr.stroke();
            }
            Shape::Text {
                x,
                y,
                text,
                color,
                size,
                bold,
                italic,
                family,
            } => {
                let layout = pangocairo::functions::create_layout(cr);
                let mut font = base.clone();
                font.set_absolute_size(f64::from(*size) * f64::from(pango::SCALE));
                font.set_weight(if *bold {
                    pango::Weight::Bold
                } else {
                    pango::Weight::Normal
                });
                if *italic {
                    font.set_style(pango::Style::Italic);
                }
                if let Some(family) = family {
                    font.set_family(family);
                }
                layout.set_font_description(Some(&font));
                layout.set_text(text);
                set_color(cr, *color);
                cr.move_to(f64::from(*x), f64::from(*y));
                pangocairo::functions::show_layout(cr, &layout);
            }
            Shape::MonoText {
                x,
                y,
                text,
                color,
                background,
                size,
                bold,
                italic,
                underline,
            } => {
                let layout = pangocairo::functions::create_layout(cr);
                layout.set_font_description(Some(&text_font(
                    Some(&base),
                    *size,
                    *bold,
                    *italic,
                    true,
                )));
                layout.set_text(text);
                if *underline {
                    let attrs = pango::AttrList::new();
                    attrs.insert(pango::AttrInt::new_underline(pango::Underline::Single));
                    layout.set_attributes(Some(&attrs));
                }
                if let Some(bg) = background {
                    let (w, h) = layout.pixel_size();
                    set_color(cr, *bg);
                    cr.rectangle(f64::from(*x), f64::from(*y), f64::from(w), f64::from(h));
                    let _ = cr.fill();
                }
                set_color(cr, *color);
                cr.move_to(f64::from(*x), f64::from(*y));
                pangocairo::functions::show_layout(cr, &layout);
            }
            Shape::Image { rect, image, fit } => draw_image(cr, *rect, image, *fit),
        }
    }
}

/// Markiert eine Tabelle, deren Zeilen sich per Ziehen umordnen lassen.
const TABLE_REORDERABLE: &str = "ruf-reorderable";

/// Inhalt beim Ziehen einer Tabellenzeile: Tabelle und Stelle der Zeile (nur
/// innerhalb des Programms bekannt, damit andere Programme nichts annehmen).
#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "RufTableRowDrag")]
struct TableRowDrag(Id, u32);

/// Die Zeile, zu der eine Zelle gehört (`GtkColumnViewRowWidget`).
fn table_row_widget(cell: &gtk::Widget) -> Option<gtk::Widget> {
    cell.parent().and_then(|c| c.parent())
}

/// Ziehen und Ablegen von Zeilen über jede Zelle: Quelle (nur, wenn die
/// Tabelle umordnen darf) und Ziel mit Einfügelinie über bzw. unter der Zeile.
fn table_row_drag(
    id: Id,
    label: &gtk::Label,
    item: &gtk::ListItem,
    view: &glib::WeakRef<gtk::ColumnView>,
) {
    let source = gtk::DragSource::new();
    source.set_actions(gdk::DragAction::MOVE);
    let (row, v) = (item.downgrade(), view.clone());
    source.connect_prepare(move |_, _, _| {
        v.upgrade().filter(|v| v.has_css_class(TABLE_REORDERABLE))?;
        let position = row.upgrade()?.position();
        Some(gdk::ContentProvider::for_value(
            &TableRowDrag(id, position).to_value(),
        ))
    });
    source.connect_drag_begin(|source, _| {
        if let Some(row) = source.widget().as_ref().and_then(table_row_widget) {
            let image = gtk::WidgetPaintable::new(Some(&row)).current_image();
            source.set_icon(Some(&image), 16, row.height() / 2);
        }
    });
    // Ohne Rückfahr-Animation (siehe `watch_drag_end`, Windows 11).
    source.connect_drag_cancel(|_, _, _| true);
    source.connect_drag_end(|_, drag, _| gtk::DragIcon::for_drag(drag).set_visible(false));
    label.add_controller(source);

    let target = gtk::DropTarget::new(TableRowDrag::static_type(), gdk::DragAction::MOVE);
    let mark = |target: &gtk::DropTarget, y: Option<f64>| {
        let Some(cell) = target.widget() else {
            return;
        };
        let Some(row) = table_row_widget(&cell) else {
            return;
        };
        row.remove_css_class("ruf-drop-before");
        row.remove_css_class("ruf-drop-after");
        if let Some(y) = y {
            row.add_css_class(if y < f64::from(cell.height()) / 2.0 {
                "ruf-drop-before"
            } else {
                "ruf-drop-after"
            });
        }
    };
    target.connect_motion(move |t, _, y| {
        mark(t, Some(y));
        gdk::DragAction::MOVE
    });
    target.connect_leave(move |t| mark(t, None));
    let row = item.downgrade();
    target.connect_drop(move |t, value, _, y| {
        mark(t, None);
        let (Ok(TableRowDrag(from_id, from)), Some(row)) =
            (value.get::<TableRowDrag>(), row.upgrade())
        else {
            return false;
        };
        if from_id != id {
            return false;
        }
        let height = t.widget().map_or(0, |w| w.height());
        let after = y >= f64::from(height) / 2.0;
        // Einfügestelle vor dem Entfernen → Stelle nach dem Verschieben.
        let insert = row.position() + u32::from(after);
        let to = if insert > from { insert - 1 } else { insert };
        if to != from {
            notify(id, Notify::TableRowMoved(from as usize, to as usize));
        }
        true
    });
    label.add_controller(target);
}

/// Sortierpfeil im Spaltenkopf der Tabelle. Nicht jedes Thema zeichnet ihn
/// (z. B. GTK mit den Farben von KDE): darum gibt RUF das Symbol selbst vor.
fn install_table_css() {
    thread_local! {
        static INSTALLED: Cell<bool> = const { Cell::new(false) };
    }
    if INSTALLED.replace(true) {
        return;
    }
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(
        "columnview.ruf-table header button sort-indicator { min-width: 16px; min-height: 16px; }\n\
         columnview.ruf-table header button sort-indicator.ascending { -gtk-icon-source: -gtk-icontheme('pan-up-symbolic'); }\n\
         columnview.ruf-table header button sort-indicator.descending { -gtk-icon-source: -gtk-icontheme('pan-down-symbolic'); }\n\
         columnview.ruf-table row label:drop(active) { box-shadow: none; }\n\
         columnview.ruf-table row.ruf-drop-before { box-shadow: inset 0 2px @theme_selected_bg_color; }\n\
         columnview.ruf-table row.ruf-drop-after { box-shadow: inset 0 -2px @theme_selected_bg_color; }\n",
    );
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// Typeahead der Tabelle: getippte Zeichen sammeln und als `Notify::Text`
/// melden; nach einer Pause beginnt die Suche neu. Leertaste allein bleibt
/// bei GTK (Auswahl), Tasten mit Strg/Alt ebenso.
fn typeahead(id: Id, state: &Rc<TableState>) -> gtk::EventControllerKey {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let state = Rc::downgrade(state);
    keys.connect_key_pressed(move |_, key, _, mods| {
        let blocked = gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SUPER_MASK
            | gdk::ModifierType::META_MASK;
        let (Some(c), Some(table)) = (key.to_unicode(), state.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        if mods.intersects(blocked) || c.is_control() {
            return glib::Propagation::Proceed;
        }
        let prefix = {
            let mut typed = table.typed.borrow_mut();
            if c == ' ' && typed.0.is_empty() {
                return glib::Propagation::Proceed;
            }
            typed.0.push(c);
            if let Some(old) = typed.1.take() {
                old.remove();
            }
            let later = Rc::downgrade(&table);
            typed.1 = Some(glib::timeout_add_local_once(TYPEAHEAD_PAUSE, move || {
                if let Some(table) = later.upgrade() {
                    *table.typed.borrow_mut() = (String::new(), None);
                }
            }));
            typed.0.clone()
        };
        notify(id, Notify::Text(prefix));
        glib::Propagation::Stop
    });
    keys
}

fn modifiers(state: gdk::ModifierType) -> Modifiers {
    Modifiers {
        ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        alt: state.contains(gdk::ModifierType::ALT_MASK),
        meta: state.intersects(gdk::ModifierType::META_MASK | gdk::ModifierType::SUPER_MASK),
    }
}

fn key_from(keyval: gdk::Key) -> Option<Key> {
    use gdk::Key as K;
    Some(match keyval {
        K::Return | K::KP_Enter => Key::Enter,
        K::Escape => Key::Escape,
        K::Tab | K::ISO_Left_Tab => Key::Tab,
        K::Delete | K::KP_Delete => Key::Delete,
        K::Insert => Key::Insert,
        K::Home => Key::Home,
        K::End => Key::End,
        K::Page_Up => Key::PageUp,
        K::Page_Down => Key::PageDown,
        K::Left => Key::Left,
        K::Right => Key::Right,
        K::Up => Key::Up,
        K::Down => Key::Down,
        K::BackSpace => Key::Backspace,
        K::space => Key::Space,
        other => {
            let name = other.name().map(|n| n.to_string()).unwrap_or_default();
            if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
                Key::F(n)
            } else {
                let c = other.to_unicode()?;
                if c.is_control() {
                    return None;
                }
                Key::Char(c.to_ascii_lowercase())
            }
        }
    })
}

/// Nur Windows und macOS lernen einen Versatz: kommt der Inhalt eines Fensters
/// niedriger heraus, als RUF per `set_default_size` anforderte, wird die Größe
/// mit dem Unterschied noch einmal angefordert. Die bekannte Ursache unter
/// Windows – die Titelleiste – rechnet `csd_titlebar_height` schon vorher ein.
/// Unter Linux stimmt die Größe; dort würde ein Kachel-Fenstermanager einen
/// falschen Versatz lehren.
const LEARN_SIZE_OFFSETS: bool = cfg!(any(target_os = "windows", target_os = "macos"));

/// Größter Versatz, der als Abweichung des Toolkits gilt (größere Unterschiede
/// hat der Fenstermanager entschieden, z. B. ein zu kleiner Bildschirm).
const MAX_SIZE_OFFSET: i32 = 100;

/// Versatz zwischen angeforderter und erster zugeteilter Inhaltsgröße: je
/// Achse, nur wenn der Inhalt kleiner ausfiel, höchstens [`MAX_SIZE_OFFSET`].
fn size_offset(requested: (i32, i32), got: (i32, i32)) -> (i32, i32) {
    let axis = |want: i32, have: i32| {
        let d = want - have;
        if (1..=MAX_SIZE_OFFSET).contains(&d) {
            d
        } else {
            0
        }
    };
    (axis(requested.0, got.0), axis(requested.1, got.1))
}

/// Erste Zuteilung eines Fensters nach einer Größenanforderung vor dem
/// Erscheinen: fiel der Inhalt kleiner aus, den Versatz merken und die Größe
/// mit ihm noch einmal anfordern.
fn learn_size_offset(content: &RufFixed, id: Id, requested: (i32, i32), got: (i32, i32)) {
    let offset = size_offset(requested, got);
    if offset == (0, 0) {
        return;
    }
    let Some(window) = content.root().and_downcast::<gtk::Window>() else {
        return;
    };
    if window.is_maximized() || window.is_fullscreen() {
        return;
    }
    SIZE_OFFSETS.with(|o| o.borrow_mut().insert(id, offset));
    // Nicht während der Größenverteilung ändern.
    glib::idle_add_local_once(move || {
        window.set_default_size(
            requested.0 + offset.0,
            requested.1 + offset.1 + frame_height(&window),
        );
    });
}

/// Is a menu of the window's menu bar open? `content` is the window's own
/// container (below the menu bar in the same column).
fn menu_open(content: &RufFixed) -> bool {
    fn visible_popover(widget: &gtk::Widget) -> bool {
        let mut child = widget.first_child();
        while let Some(c) = child {
            if (c.is::<gtk::Popover>() && c.is_visible()) || visible_popover(&c) {
                return true;
            }
            child = c.next_sibling();
        }
        false
    }
    content
        .parent()
        .and_downcast::<gtk::Box>()
        .and_then(|column| column.first_child())
        .filter(|bar| bar.is::<gtk::PopoverMenuBar>())
        .is_some_and(|bar| visible_popover(&bar))
}

/// Knopf oder Doppelklick in der Titelleiste: maximieren, wiederherstellen
/// oder – wenn ein Handler es selbst erledigt bzw. das Fenster nicht
/// maximiert werden darf – nichts.
fn toggle_maximized(id: Id, w: &gtk::Window) {
    if w.is_maximized() {
        w.unmaximize();
        return;
    }
    if NOT_MAXIMIZABLE.with(|n| n.borrow().contains(&id)) || core::maximize_requested(id) {
        return;
    }
    MAXIMIZE_PASSED.with(|p| p.borrow_mut().insert(id));
    w.maximize();
}

/// Das Fenster wurde maximiert, ohne dass RUF es veranlasst hat (System,
/// Fenstermanager). Nicht erlaubt → wieder aufheben. Mit Handler: erst
/// aufheben, dann fragen – so sieht der Handler die normalen Maße, nicht die
/// maximierten; erledigt er es nicht, wieder maximieren.
fn maximized_changed(id: Id, w: &gtk::Window) {
    if !w.is_maximized() || MAXIMIZE_PASSED.with(|p| p.borrow_mut().remove(&id)) {
        return;
    }
    let refuse = NOT_MAXIMIZABLE.with(|n| n.borrow().contains(&id));
    if !refuse && !core::has_maximize_handler(id) {
        return;
    }
    let w = w.clone();
    glib::idle_add_local_once(move || {
        w.unmaximize();
        if refuse {
            return;
        }
        // Dem Fenstermanager Zeit lassen, die alte Größe wiederherzustellen.
        glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
            if !core::maximize_requested(id) {
                MAXIMIZE_PASSED.with(|p| p.borrow_mut().insert(id));
                w.maximize();
            }
        });
    });
}

/// Maximieren-Knopf an oder aus: in der Titelleiste, die GTK selbst zeichnet
/// (Windows, X11 mit Compositor), über ihre Knopf-Anordnung; beim Fenster-
/// manager bzw. unter macOS nativ.
fn apply_maximizable(w: &gtk::Window, maximizable: bool) {
    let content = w.child();
    let mut child = w.first_child();
    while let Some(c) = child {
        if Some(&c) != content.as_ref()
            && let Some(bar) = c.downcast_ref::<gtk::HeaderBar>()
        {
            if maximizable {
                bar.set_decoration_layout(None);
            } else {
                let layout = gtk::Settings::default()
                    .and_then(|s| s.gtk_decoration_layout())
                    .map(|l| l.to_string())
                    .unwrap_or_else(|| "menu:minimize,maximize,close".into());
                bar.set_decoration_layout(Some(&without_maximize(&layout)));
            }
        }
        child = c.next_sibling();
    }
    if position::supported(&WidgetExt::display(w)) {
        position::set_maximizable(w, maximizable);
    }
}

/// Knopf-Anordnung (`"icon:minimize,maximize,close"`) ohne „maximize“.
fn without_maximize(layout: &str) -> String {
    layout
        .split(':')
        .map(|side| {
            side.split(',')
                .filter(|b| b.trim() != "maximize")
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect::<Vec<_>>()
        .join(":")
}

/// Höhe der Menüleiste eines Fensters (0 ohne Menü).
fn menu_bar_height(window: &gtk::Window) -> i32 {
    window
        .child()
        .and_then(|c| c.downcast::<gtk::Box>().ok())
        .and_then(|column| column.first_child())
        .filter(|c| c.is::<gtk::PopoverMenuBar>())
        .map_or(0, |bar| bar.measure(gtk::Orientation::Vertical, -1).1)
}

/// Was die Standardgröße eines Fensters über die RUF-Größe (den Inhalt)
/// hinaus enthält: Menüleiste und unter Windows die Titelleiste.
fn frame_height(window: &gtk::Window) -> i32 {
    menu_bar_height(window) + csd_titlebar_height(window)
}

/// Windows: Höhe der Titelleiste, die GTK dort selbst zeichnet (client-side
/// decorations, ein `GtkHeaderBar` mit der Klasse `titlebar`). Unter Windows
/// zählt sie zur Standardgröße – ohne sie kam der Inhalt jedes Fensters um sie
/// (39 px) niedriger heraus und Fenster schrumpften bei jedem Neustart. Den
/// Versatz erst nach dem Erscheinen zu lernen genügte nicht: ein sichtbares
/// Fenster übernimmt eine neue Standardgröße unter Windows nicht. Die Leiste
/// entsteht beim Realisieren, deshalb wird das Fenster bei Bedarf vorher
/// realisiert. Unter Linux und macOS 0 (dort stimmt die Größe).
fn csd_titlebar_height(window: &gtk::Window) -> i32 {
    if !cfg!(target_os = "windows") || !window.is_decorated() {
        return 0;
    }
    let find = || {
        let content = window.child();
        let mut child = window.first_child();
        while let Some(c) = child {
            if Some(&c) != content.as_ref() && c.has_css_class("titlebar") {
                return Some(c.measure(gtk::Orientation::Vertical, -1).1);
            }
            child = c.next_sibling();
        }
        None
    };
    find()
        .or_else(|| {
            if window.is_realized() {
                return None;
            }
            WidgetExt::realize(window);
            find()
        })
        .unwrap_or(0)
}

/// CSS-Klassen der Registerkarte als Merker: Reiter mit „x“ bzw. ziehbar.
const TABS_CLOSABLE: &str = "ruf-tabs-closable";
const TABS_DETACHABLE: &str = "ruf-tabs-detachable";
const TABS_REORDERABLE: &str = "ruf-tabs-reorderable";

fn set_class(widget: &gtk::Widget, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

/// Reiter einer Seite: Titel und (je nach Registerkarte sichtbar) ein „x“.
/// Mittelklick schließt wie das „x“; ins Leere gezogen meldet `TabDetach`,
/// auf einen anderen Reiter gezogen `TabMove`.
/// Der Index wird erst beim Ereignis bestimmt (Seiten können wandern).
fn tab_label(notebook: &gtk::Notebook, id: Id, page: &gtk::Widget, title: &str) -> gtk::Box {
    let tab = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    tab.append(&gtk::Label::new(Some(title)));
    let close = gtk::Button::from_icon_name("window-close-symbolic");
    close.add_css_class("flat");
    close.add_css_class("circular");
    close.set_focus_on_click(false);
    close.set_tooltip_text(Some(if crate::dialog::german() {
        "Schließen"
    } else {
        "Close"
    }));
    close.set_visible(notebook.has_css_class(TABS_CLOSABLE));
    tab.append(&close);
    let index_of = {
        let notebook = notebook.downgrade();
        let page = page.downgrade();
        move || -> Option<i32> {
            let (n, p) = (notebook.upgrade()?, page.upgrade()?);
            n.page_num(&p).map(|i| i as i32)
        }
    };
    let i = index_of.clone();
    close.connect_clicked(move |_| {
        if let Some(index) = i() {
            notify(id, Notify::TabClose(index));
        }
    });
    let middle = gtk::GestureClick::new();
    middle.set_button(2);
    let i = index_of.clone();
    let n = notebook.downgrade();
    middle.connect_released(move |_, _, _, _| {
        let closable = n.upgrade().is_some_and(|n| n.has_css_class(TABS_CLOSABLE));
        if closable && let Some(index) = i() {
            notify(id, Notify::TabClose(index));
        }
    });
    tab.add_controller(middle);
    // Ziehen: nur, wenn die Registerkarte Herauslösen oder Sortieren erlaubt.
    // Eigener Typ (`TabDrag`), damit Ablageziele für Text (z. B. der Griff
    // eines herausgelösten Fensters) den Reiter nicht abfangen und umgekehrt.
    let source = gtk::DragSource::new();
    source.set_actions(gdk::DragAction::MOVE);
    let (n, p) = (notebook.downgrade(), page.downgrade());
    source.connect_prepare(move |_, _, _| {
        let notebook = n
            .upgrade()
            .filter(|n| n.has_css_class(TABS_DETACHABLE) || n.has_css_class(TABS_REORDERABLE))?;
        DRAGGED_TAB.set(Some((notebook.downgrade(), p.clone())));
        Some(gdk::ContentProvider::for_value(&TabDrag.to_value()))
    });
    source.connect_drag_begin(|source, _| {
        if let Some(w) = source.widget() {
            let image = gtk::WidgetPaintable::new(Some(&w)).current_image();
            source.set_icon(Some(&image), w.width() / 2, w.height() / 2);
        }
    });
    let i = index_of.clone();
    let n = notebook.downgrade();
    watch_drag_end(&source, move || {
        let detachable = n
            .upgrade()
            .is_some_and(|n| n.has_css_class(TABS_DETACHABLE));
        if detachable && let Some(index) = i() {
            notify(id, Notify::TabDetach(index));
        }
    });
    tab.add_controller(source);
    // Auf diesen Reiter abgelegt: der gezogene Reiter nimmt seinen Platz ein.
    let target = gtk::DropTarget::new(TabDrag::static_type(), gdk::DragAction::MOVE);
    let n = notebook.downgrade();
    target.connect_drop(move |_, _, _, _| {
        DROPPED_HERE.set(true);
        let dragged = DRAGGED_TAB.take();
        let Some(notebook) = n.upgrade() else {
            return true;
        };
        if !notebook.has_css_class(TABS_REORDERABLE) {
            return true;
        }
        let from = dragged
            .filter(|(nb, _)| nb.upgrade().as_ref() == Some(&notebook))
            .and_then(|(_, page)| page.upgrade())
            .and_then(|page| notebook.page_num(&page));
        if let (Some(from), Some(to)) = (from, index_of()) {
            let from = from as i32;
            if from != to {
                notify(id, Notify::TabMove(from, to));
            }
        }
        true
    });
    tab.add_controller(target);
    tab
}

/// Inhalt beim Ziehen eines Reiters (nur innerhalb des Programms bekannt).
#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "RufTabDrag")]
struct TabDrag;

/// Inhalt eines Ziehens aus einem Widget mit `set_drag_text` (nur innerhalb
/// des Programms bekannt, siehe dort).
#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "RufDragText")]
struct DragText(String);

thread_local! {
    /// Das laufende Ziehen wurde in einem Ablageziel dieses Programms abgelegt.
    static DROPPED_HERE: Cell<bool> = const { Cell::new(false) };
    /// Mit Esc abgebrochen (dann gilt es nicht als „ins Leere gezogen“).
    static DRAG_ABORTED: Cell<bool> = const { Cell::new(false) };
    /// Der gerade gezogene Reiter: Registerkarte und Seite.
    static DRAGGED_TAB: std::cell::RefCell<Option<(glib::WeakRef<gtk::Notebook>, glib::WeakRef<gtk::Widget>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Ruft `outside`, wenn ein Ziehen aus `source` endet, ohne in einem eigenen
/// Ablageziel zu landen, und nicht mit Esc abgebrochen wurde. Der Grund des
/// Abbruchs allein taugt nicht: unter XWayland (KDE) meldet GTK das Ablegen
/// auf dem Desktop, der unseren Typ ablehnt, nicht als „kein Ziel“.
fn watch_drag_end(source: &gtk::DragSource, outside: impl Fn() + 'static) {
    source.connect_drag_begin(|_, _| {
        DROPPED_HERE.set(false);
        DRAG_ABORTED.set(false);
    });
    // `true`: erledigt, ohne die Animation, die das Ziehbild zum Start
    // zurückfahren lässt. Ins Leere ziehen ist hier gewollt (eigenes Fenster),
    // und unter Windows 11 blieb das Bild dieser Animation als Fenster auf dem
    // Bildschirm stehen, über allen Programmen.
    source.connect_drag_cancel(|_, _, reason| {
        if reason == gdk::DragCancelReason::UserCancelled {
            DRAG_ABORTED.set(true);
        }
        true
    });
    source.connect_drag_end(move |_, drag, _| {
        // Das Ziehbild ausdrücklich verstecken (siehe oben, Windows 11).
        gtk::DragIcon::for_drag(drag).set_visible(false);
        DRAGGED_TAB.set(None);
        if !DROPPED_HERE.get() && !DRAG_ABORTED.get() {
            outside();
        }
    });
}

/// Text eines Ziehens: eigener Typ oder Text aus einem anderen Programm.
fn drop_text(value: &glib::Value) -> Option<String> {
    value
        .get::<DragText>()
        .map(|d| d.0)
        .ok()
        .or_else(|| value.get::<String>().ok())
}

/// Ein Ablageziel für Text (Ziehen aus einem Widget mit `set_drag_text` oder
/// einem anderen Programm); meldet Bewegung, Verlassen und Ablegen.
fn drop_target(id: Id) -> gtk::DropTarget {
    let target = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY);
    target.set_types(&[DragText::static_type(), glib::Type::STRING]);
    target.set_preload(true);
    let dropped = move |action, x: f64, y: f64, text: Option<String>| {
        notify(
            id,
            Notify::Drop(crate::canvas::DropEvent {
                action,
                x: x as i32,
                y: y as i32,
                text,
            }),
        );
    };
    target.connect_motion(move |t, x, y| {
        let text = t.value().as_ref().and_then(drop_text);
        dropped(crate::canvas::DropAction::Motion, x, y, text);
        gdk::DragAction::COPY
    });
    target.connect_leave(move |_| dropped(crate::canvas::DropAction::Leave, 0.0, 0.0, None));
    target.connect_drop(move |_, value, x, y| {
        DROPPED_HERE.set(true);
        dropped(crate::canvas::DropAction::Drop, x, y, drop_text(value));
        true
    });
    target
}

/// Maus, Rad und Tasten der Zeichenfläche; liefert den Tasten-Controller und
/// die Eingabemethode (eingeschaltet erst mit `enable_text_input`).
fn connect_canvas_input(
    area: &gtk::DrawingArea,
    id: Id,
) -> (gtk::EventControllerKey, gtk::IMMulticontext) {
    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.connect_pressed(move |g, n, x, y| {
        if let Some(w) = g.widget() {
            w.grab_focus();
        }
        notify(
            id,
            Notify::Mouse(MouseEvent {
                action: if n == 2 {
                    MouseAction::DoubleClicked
                } else {
                    MouseAction::Pressed
                },
                x: x as i32,
                y: y as i32,
                button: g.current_button() as u8,
                modifiers: modifiers(g.current_event_state()),
            }),
        );
    });
    click.connect_released(move |g, _, x, y| {
        notify(
            id,
            Notify::Mouse(MouseEvent {
                action: MouseAction::Released,
                x: x as i32,
                y: y as i32,
                button: g.current_button() as u8,
                modifiers: modifiers(g.current_event_state()),
            }),
        );
    });
    area.add_controller(click);

    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion(move |c, x, y| {
        notify(
            id,
            Notify::Mouse(MouseEvent {
                action: MouseAction::Moved,
                x: x as i32,
                y: y as i32,
                button: 0,
                modifiers: modifiers(c.current_event_state()),
            }),
        );
    });
    area.add_controller(motion);

    // Ziehen und Ablegen (Text, z. B. aus einem Paletten-Knopf).
    area.add_controller(drop_target(id));

    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.connect_scroll(move |c, _, dy| {
        if dy == 0.0 {
            return glib::Propagation::Proceed;
        }
        notify(
            id,
            Notify::Mouse(MouseEvent {
                action: if dy < 0.0 {
                    MouseAction::ScrollUp
                } else {
                    MouseAction::ScrollDown
                },
                x: 0,
                y: 0,
                button: 0,
                modifiers: modifiers(c.current_event_state()),
            }),
        );
        glib::Propagation::Stop
    });
    area.add_controller(scroll);

    // Eingabemethode: setzt tote Tasten (^ + e = ê), AltGr-Zeichen und IME-
    // Eingaben zusammen und liefert fertigen Text.
    let input = gtk::IMMulticontext::new();
    input.set_client_widget(Some(area));
    input.connect_commit(move |_, text| notify(id, Notify::Text(text.to_owned())));
    let focus = gtk::EventControllerFocus::new();
    {
        let (i, o) = (input.clone(), input.clone());
        focus.connect_enter(move |_| i.focus_in());
        focus.connect_leave(move |_| o.focus_out());
    }
    area.add_controller(focus);

    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, keyval, _, state| match key_from(keyval) {
        Some(key) => {
            notify(
                id,
                Notify::Key(KeyEvent {
                    key,
                    modifiers: modifiers(state),
                    text: keyval.to_unicode().filter(|c| !c.is_control()),
                }),
            );
            glib::Propagation::Stop
        }
        None => glib::Propagation::Proceed,
    });
    area.add_controller(keys.clone());
    (keys, input)
}

// --- Menüs -------------------------------------------------------------------------------

/// Baut ein GIO-Menü; jeder Eintrag bekommt eine eigene Aktion in `group`
/// (`<prefix>.<prefix><n>`), die `Notify::Menu(id)` für `window` meldet.
fn build_menu(
    menu: &Menu,
    prefix: &str,
    group: &gio::SimpleActionGroup,
    counter: &mut usize,
    window: Id,
    shortcuts: Option<&gtk::ShortcutController>,
) -> gio::Menu {
    let model = gio::Menu::new();
    let mut section = gio::Menu::new();
    for entry in &menu.entries {
        match entry {
            MenuEntry::Item {
                id,
                label,
                shortcut,
                enabled,
            } => {
                let name = format!("{prefix}{counter}");
                *counter += 1;
                let action = gio::SimpleAction::new(&name, None);
                action.set_enabled(*enabled);
                let item = id.clone();
                action.connect_activate(move |_, _| {
                    // Nach dem Schließen des Menüs melden (Handler dürfen Dialoge öffnen).
                    let item = item.clone();
                    glib::idle_add_local_once(move || notify(window, Notify::Menu(item)));
                });
                group.add_action(&action);
                let detailed = format!("{prefix}.{name}");
                let menu_item = gio::MenuItem::new(Some(label), Some(&detailed));
                if let Some(spec) = shortcut.as_deref().and_then(KeySpec::parse) {
                    let accel = accelerator(&spec);
                    menu_item.set_attribute_value("accel", Some(&accel.to_variant()));
                    if let (Some(controller), Some(trigger)) =
                        (shortcuts, gtk::ShortcutTrigger::parse_string(&accel))
                    {
                        controller.add_shortcut(gtk::Shortcut::new(
                            Some(trigger),
                            Some(gtk::NamedAction::new(&detailed)),
                        ));
                    }
                }
                section.append_item(&menu_item);
            }
            MenuEntry::Separator => {
                model.append_section(None, &section);
                section = gio::Menu::new();
            }
            MenuEntry::Submenu { label, menu } => {
                let sub = build_menu(menu, prefix, group, counter, window, shortcuts);
                section.append_submenu(Some(label), &sub);
            }
        }
    }
    model.append_section(None, &section);
    model
}

// --- Dateidialoge ----------------------------------------------------------------------

fn file_dialog(title: &str, filters: &[FileFilter]) -> gtk::FileDialog {
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    if let Some(folder) = crate::dialog::default_folder() {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }
    if !filters.is_empty() {
        let store = gio::ListStore::new::<gtk::FileFilter>();
        for filter in filters {
            let f = gtk::FileFilter::new();
            f.set_name(Some(&filter.name));
            for pattern in &filter.patterns {
                f.add_pattern(pattern);
            }
            store.append(&f);
        }
        dialog.set_filters(Some(&store));
    }
    dialog
}

/// Startet einen asynchronen Dateidialog und wartet in einer eigenen
/// Ereignisschleife auf das Ergebnis.
fn run_file_dialog(start: impl FnOnce(Box<dyn FnOnce(Option<PathBuf>)>)) -> Option<PathBuf> {
    let main_loop = glib::MainLoop::new(None, false);
    let result: Rc<RefCell<Option<PathBuf>>> = Rc::default();
    let (l, r) = (main_loop.clone(), result.clone());
    start(Box::new(move |path| {
        *r.borrow_mut() = path;
        l.quit();
    }));
    main_loop.run();
    result.take()
}

// --- Fensterposition (nativ) -----------------------------------------------------------

#[cfg(all(unix, not(target_os = "macos")))]
mod position {
    use std::sync::OnceLock;

    use gdk4_x11::x11::xlib;
    use gdk4_x11::{X11Display, X11Surface};
    use gtk::prelude::*;
    use gtk4 as gtk;

    use crate::geometry::Point;

    /// Xlib, zur Laufzeit geladen (keine feste Abhängigkeit von libX11).
    fn xlib() -> Option<&'static xlib::Xlib> {
        static XLIB: OnceLock<Option<xlib::Xlib>> = OnceLock::new();
        XLIB.get_or_init(|| xlib::Xlib::open().ok()).as_ref()
    }

    /// Nur unter X11 (bzw. XWayland); Wayland verbietet das Positionieren.
    pub fn supported(display: &gtk::gdk::Display) -> bool {
        display.is::<X11Display>() && xlib().is_some()
    }

    fn handles(window: &gtk::Window) -> Option<(*mut xlib::Display, xlib::Window)> {
        let surface = window.surface()?.downcast::<X11Surface>().ok()?;
        let display = WidgetExt::display(window).downcast::<X11Display>().ok()?;
        // SAFETY: die Display-Verbindung gehört GDK und lebt so lange wie das Display.
        let xdisplay = unsafe { display.xdisplay() };
        Some((xdisplay, surface.xid()))
    }

    pub fn set(window: &gtk::Window, x: i32, y: i32) -> bool {
        let (Some(x11), Some((display, xid))) = (xlib(), handles(window)) else {
            return false;
        };
        // SAFETY: gültige Verbindung und Fensterkennung von GDK; die Hinweis-
        // Struktur kommt von Xlib und wird mit XFree freigegeben.
        unsafe {
            // "Vom Programm festgelegte Position" (ICCCM): Fenstermanager wie
            // KWin platzieren das Fenster dann nicht nach eigener Regel
            // (unter der Maus, auf dem aktiven Bildschirm …).
            let hints = (x11.XAllocSizeHints)();
            if !hints.is_null() {
                let mut supplied = 0;
                (x11.XGetWMNormalHints)(display, xid, hints, &mut supplied);
                (*hints).flags |= xlib::USPosition | xlib::PPosition;
                (*hints).x = x;
                (*hints).y = y;
                (x11.XSetWMNormalHints)(display, xid, hints);
                (x11.XFree)(hints.cast());
            }
            (x11.XMoveWindow)(display, xid, x, y);
            // Zusätzlich wie eine Fensterliste (EWMH `_NET_MOVERESIZE_WINDOW`,
            // Quelle „Pager“): KWin hält Fenster, die ein Programm verschiebt,
            // in seiner X11-Arbeitsfläche – bei Bildschirmen mit verschiedener
            // Höhe ein einziges Rechteck, unten auf den äußeren Bildschirmen zu
            // knapp. Anfragen eines Pagers behandelt es wie Verschieben von Hand.
            let atom = (x11.XInternAtom)(display, c"_NET_MOVERESIZE_WINDOW".as_ptr(), xlib::False);
            if atom != 0 {
                let mut event: xlib::XEvent = std::mem::zeroed();
                event.client_message.type_ = xlib::ClientMessage;
                event.client_message.window = xid;
                event.client_message.message_type = atom;
                event.client_message.format = 32;
                // Schwerkraft Nordwest, x und y gültig, Quelle 2 (Pager).
                let flags = 1 | (1 << 8) | (1 << 9) | (2 << 12);
                let data = event.client_message.data.as_longs_mut();
                data[0] = flags;
                data[1] = x.into();
                data[2] = y.into();
                (x11.XSendEvent)(
                    display,
                    (x11.XDefaultRootWindow)(display),
                    xlib::False,
                    xlib::SubstructureRedirectMask | xlib::SubstructureNotifyMask,
                    &mut event,
                );
            }
            (x11.XFlush)(display);
        }
        true
    }

    /// Lage des Fensters samt Rahmen des Fenstermanagers – dieselbe Bedeutung
    /// wie bei [`set`]: dort legt `XMoveWindow` (Schwerkraft Nordwest) die
    /// linke obere Ecke des Rahmens fest. Ohne Abzug des Rahmens wanderte ein
    /// Fenster bei jedem Neustart um Titelleiste und Rand (KWin).
    pub fn get(window: &gtk::Window) -> Option<Point> {
        let x11 = xlib()?;
        let (display, xid) = handles(window)?;
        let (mut x, mut y, mut child) = (0, 0, 0);
        // SAFETY: gültige Verbindung und Fensterkennung von GDK.
        let ok = unsafe {
            let root = (x11.XDefaultRootWindow)(display);
            (x11.XTranslateCoordinates)(display, xid, root, 0, 0, &mut x, &mut y, &mut child)
        };
        if ok == 0 {
            return None;
        }
        let (left, top) = frame_extents(x11, display, xid).unwrap_or((0, 0));
        Some(Point::new(x - left, y - top))
    }

    /// Sichtbares Rechteck: mit dem Rahmen des Fenstermanagers bzw. (GTK
    /// zeichnet selbst) ohne den Schatten um das GTK-Fenster.
    pub fn frame(window: &gtk::Window) -> Option<crate::geometry::Rect> {
        let x11 = xlib()?;
        let (display, xid) = handles(window)?;
        let origin = get(window)?;
        let (left, right, top, bottom) =
            frame_extents_all(x11, display, xid).unwrap_or((0, 0, 0, 0));
        let scale = window.scale_factor();
        let (tx, ty) = window.surface_transform();
        Some(crate::geometry::Rect::new(
            origin.x + (tx * f64::from(scale)).round() as i32,
            origin.y + (ty * f64::from(scale)).round() as i32,
            window.width() * scale + left + right,
            window.height() * scale + top + bottom,
        ))
    }

    pub fn set_frame(window: &gtk::Window, frame: crate::geometry::Rect) -> bool {
        let (Some(x11), Some((display, xid)), Some(now)) =
            (xlib(), handles(window), self::frame(window))
        else {
            return false;
        };
        let Some(surface) = window.surface() else {
            return false;
        };
        let scale = window.scale_factor();
        let (left, right, top, bottom) =
            frame_extents_all(x11, display, xid).unwrap_or((0, 0, 0, 0));
        // X-Fenster = GTK-Fenster plus selbst gezeichneter Schatten.
        let extra_w = (surface.width() - window.width()) * scale;
        let extra_h = (surface.height() - window.height()) * scale;
        let width = (frame.width - left - right + extra_w).max(1);
        let height = (frame.height - top - bottom + extra_h).max(1);
        // SAFETY: gültige Verbindung und Fensterkennung von GDK.
        unsafe {
            (x11.XResizeWindow)(display, xid, width as u32, height as u32);
            (x11.XFlush)(display);
        }
        let origin = get(window).unwrap_or(Point::new(now.x, now.y));
        set(
            window,
            frame.x - (now.x - origin.x),
            frame.y - (now.y - origin.y),
        )
    }

    /// Arbeitsfläche: `_NET_WORKAREA` des aktuellen Desktops (ohne Panels),
    /// geschnitten mit dem Bildschirm, auf dem das Fenster liegt – der
    /// Fenstermanager meldet nur ein Rechteck über alle Bildschirme.
    pub fn work_area(window: &gtk::Window) -> Option<crate::geometry::Rect> {
        let x11 = xlib()?;
        let (display, _) = handles(window)?;
        let gdk_display = WidgetExt::display(window);
        let monitor = gdk_display.monitor_at_surface(&window.surface()?)?;
        let scale = monitor.scale_factor();
        let g = monitor.geometry();
        let screen = crate::geometry::Rect::new(
            g.x() * scale,
            g.y() * scale,
            g.width() * scale,
            g.height() * scale,
        );
        // SAFETY: gültige Verbindung; die gelieferten Daten gehören Xlib und
        // werden mit XFree freigegeben.
        let area = unsafe {
            let root = (x11.XDefaultRootWindow)(display);
            let desktop = cardinals(x11, display, root, c"_NET_CURRENT_DESKTOP", 1)
                .and_then(|v| v.first().copied())
                .unwrap_or(0);
            cardinals(x11, display, root, c"_NET_WORKAREA", 4 * (desktop + 1))
                .filter(|v| v.len() >= 4 * (desktop + 1))
                .map(|v| {
                    let d = &v[4 * desktop..4 * desktop + 4];
                    crate::geometry::Rect::new(d[0] as i32, d[1] as i32, d[2] as i32, d[3] as i32)
                })
        };
        Some(match area {
            Some(area) => intersect(screen, area).unwrap_or(screen),
            None => screen,
        })
    }

    fn intersect(
        a: crate::geometry::Rect,
        b: crate::geometry::Rect,
    ) -> Option<crate::geometry::Rect> {
        let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
        let x1 = (a.x + a.width).min(b.x + b.width);
        let y1 = (a.y + a.height).min(b.y + b.height);
        (x1 > x0 && y1 > y0).then(|| crate::geometry::Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// Ein CARDINAL-Feld einer Eigenschaft (höchstens `count` Werte).
    ///
    /// # Safety
    /// `display` und `xid` müssen gültig sein.
    unsafe fn cardinals(
        x11: &xlib::Xlib,
        display: *mut xlib::Display,
        xid: xlib::Window,
        name: &std::ffi::CStr,
        count: usize,
    ) -> Option<Vec<usize>> {
        // SAFETY: vom Aufrufer zugesichert; Daten werden mit XFree freigegeben.
        unsafe {
            let atom = (x11.XInternAtom)(display, name.as_ptr(), xlib::True);
            if atom == 0 {
                return None;
            }
            let (mut actual, mut format, mut items, mut rest) = (0, 0, 0, 0);
            let mut data: *mut u8 = std::ptr::null_mut();
            let status = (x11.XGetWindowProperty)(
                display,
                xid,
                atom,
                0,
                count as std::ffi::c_long,
                xlib::False,
                xlib::XA_CARDINAL,
                &mut actual,
                &mut format,
                &mut items,
                &mut rest,
                &mut data,
            );
            if data.is_null() {
                return None;
            }
            let result = (status == 0 && format == 32).then(|| {
                std::slice::from_raw_parts(data.cast::<std::ffi::c_long>(), items as usize)
                    .iter()
                    .map(|v| *v as usize)
                    .collect()
            });
            (x11.XFree)(data.cast());
            result
        }
    }

    /// Bittet den Fenstermanager über `_MOTIF_WM_HINTS`, Maximieren nicht
    /// anzubieten (Funktionen ohne `MWM_FUNC_MAXIMIZE`). Die Dekorationen, die
    /// GTK dort einträgt, bleiben erhalten. Nicht jeder Fenstermanager hält
    /// sich daran; RUF hebt ein Maximieren zusätzlich wieder auf.
    pub fn set_maximizable(window: &gtk::Window, maximizable: bool) {
        let (Some(x11), Some((display, xid))) = (xlib(), handles(window)) else {
            return;
        };
        const FUNCTIONS: std::ffi::c_long = 1;
        // RESIZE | MOVE | MINIMIZE | CLOSE (ohne MAXIMIZE = 16)
        const ALLOWED: std::ffi::c_long = 2 | 4 | 8 | 32;
        // SAFETY: gültige Verbindung und Fensterkennung; gelesene Daten werden
        // mit XFree freigegeben, geschrieben wird ein eigenes Feld.
        unsafe {
            let atom = (x11.XInternAtom)(display, c"_MOTIF_WM_HINTS".as_ptr(), xlib::False);
            let mut hints: [std::ffi::c_long; 5] = [0; 5];
            let (mut actual, mut format, mut items, mut rest) = (0, 0, 0, 0);
            let mut data: *mut u8 = std::ptr::null_mut();
            (x11.XGetWindowProperty)(
                display,
                xid,
                atom,
                0,
                5,
                xlib::False,
                atom,
                &mut actual,
                &mut format,
                &mut items,
                &mut rest,
                &mut data,
            );
            if !data.is_null() {
                if format == 32 && items >= 5 {
                    hints.copy_from_slice(std::slice::from_raw_parts(
                        data.cast::<std::ffi::c_long>(),
                        5,
                    ));
                }
                (x11.XFree)(data.cast());
            }
            if maximizable {
                hints[0] &= !FUNCTIONS;
                hints[1] = 0;
            } else {
                hints[0] |= FUNCTIONS;
                hints[1] = ALLOWED;
            }
            (x11.XChangeProperty)(
                display,
                xid,
                atom,
                atom,
                32,
                xlib::PropModeReplace,
                hints.as_ptr().cast(),
                5,
            );
            (x11.XFlush)(display);
        }
    }

    /// `_NET_FRAME_EXTENTS` (links, rechts, oben, unten), vom Fenstermanager
    /// gesetzt; liefert links und oben.
    fn frame_extents(
        x11: &xlib::Xlib,
        display: *mut xlib::Display,
        xid: xlib::Window,
    ) -> Option<(i32, i32)> {
        frame_extents_all(x11, display, xid).map(|(left, _, top, _)| (left, top))
    }

    /// `_NET_FRAME_EXTENTS`: links, rechts, oben, unten.
    fn frame_extents_all(
        x11: &xlib::Xlib,
        display: *mut xlib::Display,
        xid: xlib::Window,
    ) -> Option<(i32, i32, i32, i32)> {
        // SAFETY: gültige Verbindung und Fensterkennung; die gelieferten Daten
        // gehören Xlib und werden mit XFree freigegeben.
        unsafe {
            let atom = (x11.XInternAtom)(display, c"_NET_FRAME_EXTENTS".as_ptr(), xlib::True);
            if atom == 0 {
                return None;
            }
            let (mut actual, mut format, mut items, mut rest) = (0, 0, 0, 0);
            let mut data: *mut u8 = std::ptr::null_mut();
            let status = (x11.XGetWindowProperty)(
                display,
                xid,
                atom,
                0,
                4,
                xlib::False,
                xlib::XA_CARDINAL,
                &mut actual,
                &mut format,
                &mut items,
                &mut rest,
                &mut data,
            );
            if data.is_null() {
                return None;
            }
            // Format 32 kommt bei Xlib als Feld von `c_long`.
            let result = (status == 0 && format == 32 && items >= 4).then(|| {
                let values = std::slice::from_raw_parts(data.cast::<std::ffi::c_long>(), 4);
                (
                    values[0] as i32,
                    values[1] as i32,
                    values[2] as i32,
                    values[3] as i32,
                )
            });
            (x11.XFree)(data.cast());
            result
        }
    }
}

#[cfg(windows)]
mod position {
    use gdk4_win32::Win32Surface;
    use gtk::prelude::*;
    use gtk4 as gtk;
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    };

    use crate::geometry::Point;

    pub fn supported(_display: &gtk::gdk::Display) -> bool {
        true
    }

    fn hwnd(window: &gtk::Window) -> Option<*mut std::ffi::c_void> {
        let surface = window.surface()?.downcast::<Win32Surface>().ok()?;
        Some(surface.handle().0)
    }

    pub fn set(window: &gtk::Window, x: i32, y: i32) -> bool {
        let Some(hwnd) = hwnd(window) else {
            return false;
        };
        // SAFETY: gültiges Fenster-Handle von GDK.
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            ) != 0
        }
    }

    pub fn get(window: &gtk::Window) -> Option<Point> {
        let hwnd = hwnd(window)?;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: gültiges Fenster-Handle von GDK.
        let ok = unsafe { GetWindowRect(hwnd, &mut rect) } != 0;
        ok.then_some(Point::new(rect.left, rect.top))
    }

    fn window_rect(hwnd: *mut std::ffi::c_void) -> Option<RECT> {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: gültiges Fenster-Handle von GDK.
        (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then_some(rect)
    }

    /// GTK zeichnet Titelleiste und Schatten selbst: das Fenster-Handle umfasst
    /// den unsichtbaren Schatten, das GTK-Fenster (Widget) liegt darin um
    /// `surface_transform` versetzt.
    pub fn frame(window: &gtk::Window) -> Option<crate::geometry::Rect> {
        let rect = window_rect(hwnd(window)?)?;
        let scale = f64::from(window.scale_factor());
        let (tx, ty) = window.surface_transform();
        Some(crate::geometry::Rect::new(
            rect.left + (tx * scale).round() as i32,
            rect.top + (ty * scale).round() as i32,
            (f64::from(window.width()) * scale).round() as i32,
            (f64::from(window.height()) * scale).round() as i32,
        ))
    }

    pub fn set_frame(window: &gtk::Window, frame: crate::geometry::Rect) -> bool {
        let Some(hwnd) = hwnd(window) else {
            return false;
        };
        let (Some(now), Some(rect)) = (self::frame(window), window_rect(hwnd)) else {
            return false;
        };
        // Schatten links/oben und insgesamt bleiben gleich.
        let (left, top) = (now.x - rect.left, now.y - rect.top);
        let extra_w = (rect.right - rect.left) - now.width;
        let extra_h = (rect.bottom - rect.top) - now.height;
        // SAFETY: gültiges Fenster-Handle von GDK.
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                frame.x - left,
                frame.y - top,
                frame.width + extra_w,
                frame.height + extra_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            ) != 0
        }
    }

    /// Arbeitsfläche des Bildschirms ohne Taskleiste (`rcWork`).
    pub fn work_area(window: &gtk::Window) -> Option<crate::geometry::Rect> {
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        };
        let hwnd = hwnd(window)?;
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            rcWork: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            dwFlags: 0,
        };
        // SAFETY: gültiges Fenster-Handle; `info` mit gesetzter Größe.
        let ok = unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0
        };
        let w = info.rcWork;
        ok.then(|| crate::geometry::Rect::new(w.left, w.top, w.right - w.left, w.bottom - w.top))
    }

    /// Unter Windows zeichnet GTK die Titelleiste selbst; den Knopf nimmt
    /// [`set_maximize_button`](super::set_maximize_button) aus ihr heraus.
    pub fn set_maximizable(_window: &gtk::Window, _maximizable: bool) {}
}

#[cfg(target_os = "macos")]
mod position {
    use gdk4_macos::MacosSurface;
    use gtk::prelude::*;
    use gtk4 as gtk;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSPoint, NSRect};

    use crate::geometry::Point;

    pub fn supported(_display: &gtk::gdk::Display) -> bool {
        true
    }

    fn ns_window(window: &gtk::Window) -> Option<*mut AnyObject> {
        let surface = window.surface()?.downcast::<MacosSurface>().ok()?;
        let ns = surface.native() as *mut AnyObject;
        (!ns.is_null()).then_some(ns)
    }

    /// Höhe des Hauptbildschirms: Cocoa zählt y von unten.
    fn screen_height() -> f64 {
        // SAFETY: Klassenmethoden von AppKit im Hauptthread.
        unsafe {
            let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
            let first: *mut AnyObject = msg_send![screens, firstObject];
            if first.is_null() {
                return 0.0;
            }
            let frame: NSRect = msg_send![first, frame];
            frame.size.height
        }
    }

    pub fn set(window: &gtk::Window, x: i32, y: i32) -> bool {
        let Some(ns) = ns_window(window) else {
            return false;
        };
        let point = NSPoint::new(f64::from(x), screen_height() - f64::from(y));
        // SAFETY: gültiges NSWindow von GDK, im Hauptthread.
        unsafe {
            let _: () = msg_send![ns, setFrameTopLeftPoint: point];
        }
        true
    }

    /// Meldet das Programm bei AppKit als normales, aktives Programm an. Ohne
    /// `GtkApplication` tut das niemand: unter macOS 27 blieb das Programm dann
    /// ohne Fokus (Fenster grau, Menüleiste des vorigen Programms, keine
    /// Tastatureingaben), obwohl macOS es als vorderstes meldete.
    pub fn activate_app() {
        // SAFETY: AppKit im Hauptthread, direkt nach `gtk::init`.
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            if app.is_null() {
                return;
            }
            // NSApplicationActivationPolicyRegular
            let _: bool = msg_send![app, setActivationPolicy: 0isize];
            // Schließt den Programmstart ab (sonst blieb die Menüleiste beim vorigen
            // Programm); das übernimmt sonst `GtkApplication`.
            let _: () = msg_send![app, finishLaunching];
            let modern: bool = msg_send![app, respondsToSelector: objc2::sel!(activate)];
            if modern {
                let _: () = msg_send![app, activate];
            } else {
                let _: () = msg_send![app, activateIgnoringOtherApps: true];
            }
        }
    }

    pub fn get(window: &gtk::Window) -> Option<Point> {
        let ns = ns_window(window)?;
        // SAFETY: gültiges NSWindow von GDK, im Hauptthread.
        let frame: NSRect = unsafe { msg_send![ns, frame] };
        let top = screen_height() - (frame.origin.y + frame.size.height);
        Some(Point::new(frame.origin.x as i32, top as i32))
    }

    /// Cocoa-Rechteck (y von unten) als Rechteck von oben.
    fn from_cocoa(r: NSRect) -> crate::geometry::Rect {
        let top = screen_height() - (r.origin.y + r.size.height);
        crate::geometry::Rect::new(
            r.origin.x as i32,
            top as i32,
            r.size.width as i32,
            r.size.height as i32,
        )
    }

    /// Das NSWindow-Rechteck samt Titelleiste.
    pub fn frame(window: &gtk::Window) -> Option<crate::geometry::Rect> {
        let ns = ns_window(window)?;
        // SAFETY: gültiges NSWindow von GDK, im Hauptthread.
        let frame: NSRect = unsafe { msg_send![ns, frame] };
        Some(from_cocoa(frame))
    }

    pub fn set_frame(window: &gtk::Window, frame: crate::geometry::Rect) -> bool {
        let (Some(ns), Some(now)) = (ns_window(window), self::frame(window)) else {
            return false;
        };
        // GTK setzt ein Fenster, dessen NSWindow von außen die Größe ändert,
        // beim nächsten Layout auf seine Standardgröße zurück – also auch die
        // anpassen (Inhalt = Rahmen ohne Titelleiste).
        let titlebar = now.height - window.height();
        window.set_default_size(frame.width, (frame.height - titlebar).max(1));
        let y = screen_height() - f64::from(frame.y + frame.height);
        let rect = NSRect::new(
            NSPoint::new(f64::from(frame.x), y),
            objc2_foundation::NSSize::new(f64::from(frame.width), f64::from(frame.height)),
        );
        // SAFETY: gültiges NSWindow von GDK, im Hauptthread.
        unsafe {
            let _: () = msg_send![ns, setFrame: rect, display: true];
        }
        true
    }

    /// `visibleFrame` des Bildschirms, auf dem das Fenster liegt (ohne
    /// Menüleiste und Dock).
    pub fn work_area(window: &gtk::Window) -> Option<crate::geometry::Rect> {
        let ns = ns_window(window)?;
        // SAFETY: gültiges NSWindow von GDK, im Hauptthread.
        unsafe {
            let screen: *mut AnyObject = msg_send![ns, screen];
            if screen.is_null() {
                return None;
            }
            let visible: NSRect = msg_send![screen, visibleFrame];
            Some(from_cocoa(visible))
        }
    }

    /// Kein eigener Vollbild-Space: der grüne Knopf zoomt das Fenster
    /// (`NSWindowCollectionBehaviorFullScreenNone`), GTK meldet das als
    /// „maximiert“.
    pub fn prefer_zoom(window: &gtk::Window) {
        let Some(ns) = ns_window(window) else {
            return;
        };
        // SAFETY: gültiges NSWindow von GDK, im Hauptthread.
        unsafe {
            let behavior: usize = msg_send![ns, collectionBehavior];
            // FullScreenPrimary (1<<7) weg, FullScreenNone (1<<9) dazu.
            let behavior = (behavior & !(1 << 7)) | (1 << 9);
            let _: () = msg_send![ns, setCollectionBehavior: behavior];
        }
    }

    /// Der grüne Knopf (Zoom/Vollbild) – an oder aus.
    pub fn set_maximizable(window: &gtk::Window, maximizable: bool) {
        let Some(ns) = ns_window(window) else {
            return;
        };
        // SAFETY: gültiges NSWindow von GDK, im Hauptthread.
        unsafe {
            // NSWindowZoomButton = 2
            let button: *mut AnyObject = msg_send![ns, standardWindowButton: 2usize];
            if !button.is_null() {
                let _: () = msg_send![button, setEnabled: maximizable];
            }
        }
    }
}

// --- Hell/Dunkel des Systems -----------------------------------------------------------

/// Übernimmt das Hell/Dunkel des Systems, solange das Programm es nicht
/// selbst festgelegt hat.
fn apply_system_scheme() {
    if !FOLLOW_SYSTEM.get() {
        return;
    }
    if let (Some(dark), Some(settings)) = (system_scheme::dark(), gtk::Settings::default())
        && APPLIED.get() != Some(dark)
    {
        set_dark(&settings, Some(dark));
        notify_scheme_watchers();
    }
}

thread_local! {
    /// Wer von Wechseln zwischen Hell und Dunkel hören will.
    static SCHEME_WATCHERS: RefCell<Vec<Box<dyn Fn()>>> = const { RefCell::new(Vec::new()) };
}

/// Meldet den Wechsel, sobald GTK die neuen Farben übernommen hat.
fn notify_scheme_watchers() {
    glib::idle_add_local_once(|| {
        SCHEME_WATCHERS.with(|w| {
            for f in w.borrow().iter() {
                f();
            }
        });
    });
}

thread_local! {
    /// Zuletzt gesetztes Hell/Dunkel (nur bei Änderung neu setzen).
    static APPLIED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Setzt Hell/Dunkel (`None` = Vorgabe des Themas). GTK ab 4.20 nutzt
/// `gtk-interface-color-scheme` (über den Namen gesetzt, damit RUF auch mit
/// GTK 4.12 läuft), ältere Versionen `gtk-application-prefer-dark-theme`.
fn set_dark(settings: &gtk::Settings, dark: Option<bool>) {
    APPLIED.set(dark);
    update_code_schemes(dark == Some(true));
    let Some(spec) = settings.find_property("gtk-interface-color-scheme") else {
        settings.set_gtk_application_prefer_dark_theme(dark == Some(true));
        return;
    };
    let nick = match dark {
        Some(true) => "dark",
        Some(false) => "light",
        None => "default",
    };
    if let Some(value) =
        glib::EnumClass::with_type(spec.value_type()).and_then(|class| class.to_value_by_nick(nick))
    {
        settings.set_property_from_value("gtk-interface-color-scheme", &value);
    }
}

/// Linux/BSD: Desktop-Portal `org.freedesktop.appearance color-scheme`
/// (GNOME, KDE, …), Änderungen kommen als D-Bus-Signal.
#[cfg(all(unix, not(target_os = "macos")))]
mod system_scheme {
    use std::cell::{Cell, RefCell};

    use gtk::glib::prelude::*;
    use gtk::{gio, glib};
    use gtk4 as gtk;

    const DEST: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const IFACE: &str = "org.freedesktop.portal.Settings";
    const NAMESPACE: &str = "org.freedesktop.appearance";
    const KEY: &str = "color-scheme";

    thread_local! {
        static DARK: Cell<Option<bool>> = const { Cell::new(None) };
        static SUBSCRIPTION: RefCell<Option<(gio::DBusConnection, gio::SignalSubscriptionId)>> =
            const { RefCell::new(None) };
    }

    /// 1 = dunkel bevorzugt, 2 = hell, 0 = keine Vorgabe (auch verschachtelt in `v`).
    fn parse(value: &glib::Variant) -> Option<bool> {
        let mut value = value.clone();
        while value.is_type(glib::VariantTy::VARIANT) {
            value = value.as_variant()?;
        }
        match value.get::<u32>()? {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    fn read(connection: &gio::DBusConnection) -> Option<bool> {
        let args = (NAMESPACE, KEY).to_variant();
        // `ReadOne` (neuere Portale), sonst `Read`.
        ["ReadOne", "Read"].iter().find_map(|method| {
            let reply = connection
                .call_sync(
                    Some(DEST),
                    PATH,
                    IFACE,
                    method,
                    Some(&args),
                    None,
                    gio::DBusCallFlags::NONE,
                    1000,
                    None::<&gio::Cancellable>,
                )
                .ok()?;
            parse(&reply.child_value(0))
        })
    }

    pub fn dark() -> Option<bool> {
        DARK.get()
    }

    pub fn watch(changed: fn()) {
        let Ok(connection) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>)
        else {
            return;
        };
        DARK.set(read(&connection));
        #[allow(deprecated)]
        let id = connection.signal_subscribe(
            Some(DEST),
            Some(IFACE),
            Some("SettingChanged"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |_, _, _, _, _, params| {
                let namespace = params.child_value(0);
                let key = params.child_value(1);
                if namespace.str() == Some(NAMESPACE) && key.str() == Some(KEY) {
                    DARK.set(parse(&params.child_value(2)));
                    changed();
                }
            },
        );
        SUBSCRIPTION.with(|s| *s.borrow_mut() = Some((connection, id)));
    }
}

/// Windows: `AppsUseLightTheme` in der Registry, alle 2 s abgefragt.
#[cfg(windows)]
mod system_scheme {
    use std::time::Duration;

    use gtk::glib;
    use gtk4 as gtk;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn dark() -> Option<bool> {
        let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let name = wide("AppsUseLightTheme");
        let mut value: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: gültige, nullterminierte Zeichenketten und Puffer passender Größe.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut value as *mut u32).cast(),
                &mut size,
            )
        };
        (status == 0).then_some(value == 0)
    }

    pub fn watch(changed: fn()) {
        glib::timeout_add_local(Duration::from_secs(2), move || {
            changed();
            glib::ControlFlow::Continue
        });
    }
}

/// macOS: `AppleInterfaceStyle` (nur bei dunkler Darstellung gesetzt), alle 2 s abgefragt.
#[cfg(target_os = "macos")]
mod system_scheme {
    use std::time::Duration;

    use gtk::glib;
    use gtk4 as gtk;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

    pub fn dark() -> Option<bool> {
        let key = NSString::from_str("AppleInterfaceStyle");
        // SAFETY: Klassenmethode und Abfrage von Foundation, im Hauptthread.
        let value: *mut AnyObject = unsafe {
            let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
            msg_send![defaults, stringForKey: &*key]
        };
        Some(!value.is_null())
    }

    pub fn watch(changed: fn()) {
        glib::timeout_add_local(Duration::from_secs(2), move || {
            changed();
            glib::ControlFlow::Continue
        });
    }
}

// --- Meldungen -------------------------------------------------------------------------

/// GDK warnt über Unstimmigkeiten seines eigenen Bildtakts (z. B. auf
/// 120-Hz-Displays unter macOS oder unter Xvfb): `gdk_frame_timings_…`,
/// `gdk_frame_presented()`. Unter macOS meldet GTK außerdem beim Öffnen von
/// Auswahllisten `gdk_surface_thaw_updates: assertion … failed` – ein Fehler
/// in GTK selbst (tritt auch in `gtk4-demo` auf), ohne sichtbare Folgen.
/// Das Breeze-Theme von KDE gibt den Schiebern der Scrollbalken negative
/// Abstände, GTK meldet dann `GtkGizmo … (slider) reported min width -2` –
/// ein Fehler des Themes, ebenfalls ohne Folgen.
/// Diese Meldungen werden ausgefiltert, alle anderen bleiben.
///
/// GLib erlaubt nur einen Log-Writer pro Prozess; RUF setzt ihn einmalig.
fn quiet_frame_timing_warnings() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(install_log_filter);
}

fn install_log_filter() {
    glib::log_set_writer_func(|level, fields| {
        let field = |key: &str| {
            fields
                .iter()
                .find(|f| f.key() == key)
                .and_then(|f| f.value_str())
        };
        let frame_noise = field("GLIB_DOMAIN") == Some("Gdk")
            && field("MESSAGE").is_some_and(|m| {
                m.contains("gdk_frame_timings_")
                    || m.contains("gdk_frame_presented()")
                    || (cfg!(target_os = "macos")
                        && m.contains(
                            "gdk_surface_thaw_updates: assertion 'surface->update_freeze_count > 0' failed",
                        ))
            });
        let theme_noise = field("GLIB_DOMAIN") == Some("Gtk")
            && field("MESSAGE").is_some_and(|m| {
                m.starts_with("GtkGizmo")
                    && m.contains("(slider) reported min")
                    && m.contains("but sizes must be >= 0")
            });
        if frame_noise || theme_noise {
            glib::LogWriterOutput::Handled
        } else {
            glib::log_writer_default(level, fields)
        }
    });
}

// --- Code-Editor ---------------------------------------------------------------------------

const MARK_CATEGORIES: [&str; 3] = ["ruf-error", "ruf-warning", "ruf-info"];

fn mark_category(kind: MarkKind) -> &'static str {
    match kind {
        MarkKind::Error => MARK_CATEGORIES[0],
        MarkKind::Warning => MARK_CATEGORIES[1],
        MarkKind::Info => MARK_CATEGORIES[2],
    }
}

thread_local! {
    /// Texte der Marken (Tooltip), zum Mark-Objekt.
    static MARK_MESSAGES: RefCell<Vec<(glib::WeakRef<sourceview5::Mark>, String)>> =
        const { RefCell::new(Vec::new()) };
    /// Alle Code-Editoren: ihr Farbschema folgt Hell/Dunkel.
    static CODE_BUFFERS: RefCell<Vec<glib::WeakRef<sourceview5::Buffer>>> =
        const { RefCell::new(Vec::new()) };
}

/// Farbschema von GtkSourceView passend zu Hell/Dunkel.
fn code_scheme(dark: bool) -> Option<sourceview5::StyleScheme> {
    let manager = sourceview5::StyleSchemeManager::default();
    let ids: &[&str] = if dark {
        &["Adwaita-dark", "classic-dark", "oblivion"]
    } else {
        &["Adwaita", "classic"]
    };
    ids.iter().find_map(|id| manager.scheme(id))
}

/// Setzt das Farbschema aller Code-Editoren (nach einem Hell/Dunkel-Wechsel).
fn update_code_schemes(dark: bool) {
    let scheme = code_scheme(dark);
    CODE_BUFFERS.with(|buffers| {
        buffers.borrow_mut().retain(|weak| match weak.upgrade() {
            Some(buffer) => {
                buffer.set_style_scheme(scheme.as_ref());
                true
            }
            None => false,
        });
    });
}

fn new_code_view() -> sourceview5::View {
    let buffer = sourceview5::Buffer::new(None::<&gtk::TextTagTable>);
    buffer.set_highlight_matching_brackets(true);
    buffer.set_style_scheme(code_scheme(APPLIED.get() == Some(true)).as_ref());
    CODE_BUFFERS.with(|b| b.borrow_mut().push(buffer.downgrade()));
    let view = sourceview5::View::with_buffer(&buffer);
    view.set_monospace(true);
    view.set_highlight_current_line(true);
    view.set_auto_indent(true);
    view.set_indent_on_tab(true);
    view.set_insert_spaces_instead_of_tabs(true);
    view.set_tab_width(4);
    view.set_smart_backspace(true);
    view.set_show_line_marks(true);
    view.set_left_margin(4);
    for (category, icon, color) in [
        (
            MARK_CATEGORIES[0],
            "dialog-error-symbolic",
            (0.88, 0.2, 0.2),
        ),
        (
            MARK_CATEGORIES[1],
            "dialog-warning-symbolic",
            (0.9, 0.6, 0.1),
        ),
        (
            MARK_CATEGORIES[2],
            "dialog-information-symbolic",
            (0.2, 0.5, 0.9),
        ),
    ] {
        let attributes = sourceview5::MarkAttributes::new();
        attributes.set_icon_name(icon);
        attributes.set_background(&gdk::RGBA::new(color.0, color.1, color.2, 0.18));
        attributes.connect_query_tooltip_text(|_, mark| {
            MARK_MESSAGES.with(|m| {
                let mut m = m.borrow_mut();
                m.retain(|(weak, _)| weak.upgrade().is_some());
                m.iter()
                    .find(|(weak, _)| weak.upgrade().as_ref() == Some(mark))
                    .map(|(_, text)| text.clone())
                    .unwrap_or_default()
            })
        });
        view.set_mark_attributes(category, &attributes, 10);
    }
    setup_folding(&view, &buffer);
    view
}

// --- Faltung ------------------------------------------------------------------------
//
// GtkSourceView 5 faltet nicht selbst. Die Bereiche kommen aus
// `code::fold_regions`; Pfeile stehen als Marken in der Markenleiste (Klick
// faltet), gefaltete Zeilen verbirgt eine unsichtbare Textmarke. Welche
// Bereiche gefaltet sind, merken sich Textmarken an der Startzeile – so
// überlebt der Zustand Bearbeitungen darüber.

const FOLD_OPEN: &str = "ruf-fold-open";
const FOLD_CLOSED: &str = "ruf-fold-closed";
const FOLDED_TAG: &str = "ruf-folded";

#[derive(Default)]
struct FoldState {
    regions: Vec<Fold>,
    /// Marken am Rand (Fehler usw.); in gefalteten Bereichen stehen sie an
    /// der Startzeile.
    line_marks: Vec<LineMark>,
    /// Anker der gefalteten Bereiche (Anfang der Startzeile).
    anchors: Vec<gtk::TextMark>,
    /// Änderungsbalken je Zeile (ab 1).
    diff: HashMap<usize, DiffKind>,
    /// Haltepunkte je Zeile (ab 1).
    breakpoints: HashMap<usize, BreakpointKind>,
    /// Zeile des Debuggers (ab 1).
    execution: Option<usize>,
}

type FoldStates = Vec<(glib::WeakRef<sourceview5::Buffer>, Rc<RefCell<FoldState>>)>;

thread_local! {
    static FOLDS: RefCell<FoldStates> =
        const { RefCell::new(Vec::new()) };
}

fn fold_state(buffer: &sourceview5::Buffer) -> Option<Rc<RefCell<FoldState>>> {
    FOLDS.with(|f| {
        let mut f = f.borrow_mut();
        f.retain(|(weak, _)| weak.upgrade().is_some());
        f.iter()
            .find(|(weak, _)| weak.upgrade().as_ref() == Some(buffer))
            .map(|(_, state)| state.clone())
    })
}

fn setup_folding(view: &sourceview5::View, buffer: &sourceview5::Buffer) {
    let tag = gtk::TextTag::builder()
        .name(FOLDED_TAG)
        .invisible(true)
        .build();
    buffer.tag_table().add(&tag);
    for (category, icon) in [
        (FOLD_OPEN, "pan-down-symbolic"),
        (FOLD_CLOSED, "pan-end-symbolic"),
    ] {
        let attributes = sourceview5::MarkAttributes::new();
        attributes.set_icon_name(icon);
        view.set_mark_attributes(category, &attributes, 0);
    }
    FOLDS.with(|f| f.borrow_mut().push((buffer.downgrade(), Rc::default())));
    buffer.connect_changed(refresh_folds);
    buffer.connect_language_notify(refresh_folds);
    // Cursor in verborgenen Zeilen (Sprung, Suche): Bereich aufklappen.
    buffer.connect_cursor_position_notify(|buffer| {
        let line = buffer.iter_at_mark(&buffer.get_insert()).line() as usize + 1;
        let Some(state) = fold_state(buffer) else {
            return;
        };
        let hidden: Vec<usize> = state
            .borrow()
            .regions
            .iter()
            .filter(|r| r.folded && r.start < line && line < r.end)
            .map(|r| r.start)
            .collect();
        for start in hidden {
            set_folded(buffer, start, false);
        }
    });
    // Eigene Zeilennummern: die eingebauten zeichnen verborgene Zeilen
    // übereinander. Diese lassen sie leer; die Cursorzeile ist fett.
    let numbers = sourceview5::GutterRendererText::new();
    numbers.set_xalign(1.0);
    numbers.set_xpad(6);
    numbers.set_alignment_mode(sourceview5::GutterRendererAlignmentMode::First);
    let weak = buffer.downgrade();
    numbers.connect_query_data(move |renderer, lines, line| {
        let Some(buffer) = weak.upgrade() else {
            return;
        };
        let number = line as usize + 1;
        let hidden = fold_state(&buffer).is_some_and(|state| {
            state
                .borrow()
                .regions
                .iter()
                .any(|r| r.folded && r.start < number && number < r.end)
        });
        let cursor = lines
            .downcast_ref::<sourceview5::GutterLines>()
            .is_some_and(|l| l.is_cursor(line));
        if hidden {
            renderer.set_text("");
        } else if cursor {
            renderer.set_markup(&format!("<b>{number}</b>"));
        } else {
            renderer.set_text(&number.to_string());
        }
    });
    // Die Bindung liefert die schwebende Referenz; ohne sie zu übernehmen
    // nähme die Randleiste sie an sich und Rust gäbe sie ein zweites Mal frei.
    // SAFETY: `numbers` ist ein gültiges GObject.
    unsafe {
        let object = numbers.as_ptr() as *mut glib::gobject_ffi::GObject;
        if glib::gobject_ffi::g_object_is_floating(object as *mut _) != 0 {
            glib::gobject_ffi::g_object_ref_sink(object as *mut _);
        }
    }
    sourceview5::prelude::ViewExt::gutter(view, gtk::TextWindowType::Left).insert(&numbers, -30);
    let fit = {
        let numbers = numbers.clone();
        move |buffer: &sourceview5::Buffer| {
            let digits = buffer.line_count().max(1).to_string().len().max(2);
            let (width, _) = numbers.measure_markup(&format!("<b>{}</b>", "9".repeat(digits)));
            numbers.set_width_request(width + 12);
        }
    };
    fit(buffer);
    buffer.connect_changed(fit);
    // Änderungsbalken (Git) zwischen Zeilennummern und Marken, wie VS Code.
    let changes = sourceview5::GutterRendererText::new();
    changes.set_xalign(0.0);
    changes.set_xpad(0);
    changes.set_width_request(6);
    changes.set_alignment_mode(sourceview5::GutterRendererAlignmentMode::First);
    let weak = buffer.downgrade();
    changes.connect_query_data(move |renderer, _, line| {
        let Some(buffer) = weak.upgrade() else {
            return;
        };
        let number = line as usize + 1;
        let kind = fold_state(&buffer).and_then(|state| {
            let state = state.borrow();
            let hidden = state
                .regions
                .iter()
                .any(|r| r.folded && r.start < number && number < r.end);
            (!hidden)
                .then(|| state.diff.get(&number).copied())
                .flatten()
        });
        match kind {
            Some(DiffKind::Added) => renderer.set_markup("<span foreground=\"#2ea043\">▎</span>"),
            Some(DiffKind::Modified) => {
                renderer.set_markup("<span foreground=\"#1f7fd6\">▎</span>")
            }
            Some(DiffKind::Deleted) => renderer.set_markup("<span foreground=\"#e5534b\">▸</span>"),
            None => renderer.set_text(""),
        }
    });
    // SAFETY: wie bei den Zeilennummern – schwebende Referenz übernehmen.
    unsafe {
        let object = changes.as_ptr() as *mut glib::gobject_ffi::GObject;
        if glib::gobject_ffi::g_object_is_floating(object as *mut _) != 0 {
            glib::gobject_ffi::g_object_ref_sink(object as *mut _);
        }
    }
    sourceview5::prelude::ViewExt::gutter(view, gtk::TextWindowType::Left).insert(&changes, -25);
    view.connect_line_mark_activated(|view, iter, button, _, _| {
        if button != 1 {
            return;
        }
        let Ok(buffer) = view.buffer().downcast::<sourceview5::Buffer>() else {
            return;
        };
        let line = iter.line() as usize + 1;
        let folded = fold_state(&buffer).and_then(|state| {
            state
                .borrow()
                .regions
                .iter()
                .find(|r| r.start == line)
                .map(|r| r.folded)
        });
        if let Some(folded) = folded {
            set_folded(&buffer, line, !folded);
        }
    });
}

// --- Haltepunkte ----------------------------------------------------------------------
//
// Eigene Spalte ganz links (wie VS Code): Punkte für Haltepunkte, gelber
// Pfeil für die Zeile des Debuggers. Ein Klick meldet Zeile und Maustaste.

const EXECUTION_TAG: &str = "ruf-execution";

/// Zeichnet die Spalten der linken Randleiste neu. Jede Spalte ist ein
/// eigenes Widget mit eigenem Zwischenspeicher – die Randleiste allein neu
/// zu zeichnen, fragt ihre Daten nicht neu ab.
fn redraw_gutter(view: &sourceview5::View) {
    let gutter = sourceview5::prelude::ViewExt::gutter(view, gtk::TextWindowType::Left);
    gutter.queue_draw();
    let mut child = gutter.first_child();
    while let Some(c) = child {
        c.queue_draw();
        child = c.next_sibling();
    }
}

/// Punkt in `widget` umgerechnet auf den Bildlaufbereich um die Textansicht
/// (das äußere Widget des Code-Editors, an dem Kontextmenüs hängen).
fn to_editor(widget: &gtk::Widget, x: f64, y: f64) -> (i32, i32) {
    let outer = widget
        .ancestor(gtk::ScrolledWindow::static_type())
        .unwrap_or_else(|| widget.clone());
    widget
        .compute_point(&outer, &gtk::graphene::Point::new(x as f32, y as f32))
        .map_or((x as i32, y as i32), |p| (p.x() as i32, p.y() as i32))
}

fn setup_breakpoints(view: &sourceview5::View, id: Id) {
    let Ok(buffer) = view.buffer().downcast::<sourceview5::Buffer>() else {
        return;
    };
    let renderer = sourceview5::GutterRendererText::new();
    renderer.set_xalign(0.5);
    renderer.set_xpad(2);
    renderer.set_alignment_mode(sourceview5::GutterRendererAlignmentMode::First);
    let (width, _) = renderer.measure_markup("<b>▶</b>");
    renderer.set_width_request(width.max(12) + 6);
    let weak = buffer.downgrade();
    renderer.connect_query_data(move |renderer, _, line| {
        let Some(buffer) = weak.upgrade() else {
            return;
        };
        let number = line as usize + 1;
        let (kind, here, hidden) = fold_state(&buffer)
            .map(|state| {
                let state = state.borrow();
                let hidden = state
                    .regions
                    .iter()
                    .any(|r| r.folded && r.start < number && number < r.end);
                (
                    state.breakpoints.get(&number).copied(),
                    state.execution == Some(number),
                    hidden,
                )
            })
            .unwrap_or((None, false, false));
        if hidden {
            renderer.set_text("");
        } else if here {
            // Pfeil über dem Punkt (wie VS Code): rot umrandet, wenn auch ein
            // Haltepunkt dort steht.
            let color = if kind.is_some() { "#e5484d" } else { "#e0a800" };
            renderer.set_markup(&format!("<span foreground=\"{color}\"><b>▶</b></span>"));
        } else {
            let (glyph, color) = match kind {
                Some(BreakpointKind::Normal) => ("●", "#e5484d"),
                Some(BreakpointKind::Conditional) => ("●", "#e8930c"),
                Some(BreakpointKind::Log) => ("◆", "#e5484d"),
                Some(BreakpointKind::Disabled) => ("●", "#8b8b8b"),
                Some(BreakpointKind::Unverified) => ("○", "#8b8b8b"),
                None => ("", ""),
            };
            if glyph.is_empty() {
                renderer.set_text("");
            } else {
                renderer.set_markup(&format!(
                    "<span foreground=\"{color}\" size=\"large\">{glyph}</span>"
                ));
            }
        }
    });
    renderer.connect_query_activatable(|_, _, _| true);
    renderer.connect_activate(move |renderer, iter, area, button, _, _| {
        // Mitte der Zelle, umgerechnet auf den Code-Editor (Bildlaufbereich).
        let (x, y) = to_editor(
            renderer.upcast_ref(),
            area.x() as f64 + area.width() as f64 / 2.0,
            area.y() as f64 + area.height() as f64 / 2.0,
        );
        notify(
            id,
            Notify::Gutter(GutterClick {
                line: iter.line() as usize + 1,
                button: button as u8,
                x,
                y,
            }),
        );
    });
    // Die Randleiste aktiviert nur mit der linken Taste; Rechtsklick (z. B.
    // für ein Kontextmenü) selbst abfangen und die Zeile bestimmen.
    let gutter = sourceview5::prelude::ViewExt::gutter(view, gtk::TextWindowType::Left);
    let secondary = gtk::GestureClick::new();
    secondary.set_button(3);
    let weak_view = view.downgrade();
    let weak_gutter = gutter.downgrade();
    secondary.connect_pressed(move |gesture, _, x, y| {
        let (Some(view), Some(gutter)) = (weak_view.upgrade(), weak_gutter.upgrade()) else {
            return;
        };
        let Some(point) =
            gutter.compute_point(&view, &gtk::graphene::Point::new(x as f32, y as f32))
        else {
            return;
        };
        let (_, by) = view.window_to_buffer_coords(
            gtk::TextWindowType::Widget,
            point.x() as i32,
            point.y() as i32,
        );
        let (iter, _) = view.line_at_y(by);
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let (ex, ey) = to_editor(gutter.upcast_ref(), x, y);
        notify(
            id,
            Notify::Gutter(GutterClick {
                line: iter.line() as usize + 1,
                button: 3,
                x: ex,
                y: ey,
            }),
        );
    });
    gutter.add_controller(secondary);
    // SAFETY: wie bei den Zeilennummern – schwebende Referenz übernehmen.
    unsafe {
        let object = renderer.as_ptr() as *mut glib::gobject_ffi::GObject;
        if glib::gobject_ffi::g_object_is_floating(object as *mut _) != 0 {
            glib::gobject_ffi::g_object_ref_sink(object as *mut _);
        }
    }
    sourceview5::prelude::ViewExt::gutter(view, gtk::TextWindowType::Left).insert(&renderer, -40);
}

/// Bereiche neu bestimmen, Pfeile und verborgene Zeilen neu setzen.
fn refresh_folds(buffer: &sourceview5::Buffer) {
    let Some(state) = fold_state(buffer) else {
        return;
    };
    let mut state = state.borrow_mut();
    let enabled = buffer
        .language()
        .is_some_and(|l| folds_language(l.id().as_str()));
    let (start, end) = buffer.bounds();
    let mut regions = if enabled {
        fold_regions(&buffer.text(&start, &end, true))
    } else {
        Vec::new()
    };
    // Anker, deren Zeile keinen Bereich mehr beginnt, verwerfen.
    let mut folded = Vec::new();
    state.anchors.retain(|mark| {
        let line = buffer.iter_at_mark(mark).line() as usize + 1;
        let keep = !folded.contains(&line) && regions.iter().any(|r| r.start == line);
        if keep {
            folded.push(line);
        } else {
            buffer.delete_mark(mark);
        }
        keep
    });
    buffer.remove_tag_by_name(FOLDED_TAG, &start, &end);
    buffer.remove_source_marks(&start, &end, Some(FOLD_OPEN));
    buffer.remove_source_marks(&start, &end, Some(FOLD_CLOSED));
    for region in &mut regions {
        region.folded = folded.contains(&region.start);
    }
    let folded_ranges: Vec<(usize, usize)> = regions
        .iter()
        .filter(|r| r.folded)
        .map(|r| (r.start, r.end))
        .collect();
    for region in &regions {
        let Some(at) = buffer.iter_at_line(region.start as i32 - 1) else {
            continue;
        };
        let category = if region.folded {
            FOLD_CLOSED
        } else {
            FOLD_OPEN
        };
        // Pfeile verborgener Zeilen lägen übereinander.
        let hidden = folded_ranges
            .iter()
            .any(|(s, e)| *s < region.start && region.start < *e);
        if !hidden {
            buffer.create_source_mark(None, category, &at);
        }
        if region.folded
            && let (Some(from), Some(to)) = (
                buffer.iter_at_line(region.start as i32),
                buffer.iter_at_line(region.end as i32 - 1),
            )
        {
            buffer.apply_tag_by_name(FOLDED_TAG, &from, &to);
        }
    }
    state.regions = regions;
    place_line_marks(buffer, &state);
}

/// Setzt die Marken am Rand; Marken verborgener Zeilen an die Startzeile des
/// äußersten gefalteten Bereichs.
fn place_line_marks(buffer: &sourceview5::Buffer, state: &FoldState) {
    let (start, end) = buffer.bounds();
    for category in MARK_CATEGORIES {
        buffer.remove_source_marks(&start, &end, Some(category));
    }
    for mark in &state.line_marks {
        let line = state
            .regions
            .iter()
            .find(|r| r.folded && r.start < mark.line && mark.line < r.end)
            .map_or(mark.line, |r| r.start);
        let Some(iter) = buffer.iter_at_line(line.saturating_sub(1) as i32) else {
            continue;
        };
        let source_mark = buffer.create_source_mark(None, mark_category(mark.kind), &iter);
        MARK_MESSAGES.with(|m| {
            m.borrow_mut()
                .push((source_mark.downgrade(), mark.message.clone()))
        });
    }
}

fn set_folded(buffer: &sourceview5::Buffer, line: usize, folded: bool) {
    let Some(state) = fold_state(buffer) else {
        return;
    };
    // Cursor aus dem Bereich, der gleich verschwindet (sonst klappte er
    // sofort wieder auf): ans Ende der Startzeile.
    let end = state
        .borrow()
        .regions
        .iter()
        .find(|r| r.start == line)
        .map(|r| r.end);
    let cursor = buffer.iter_at_mark(&buffer.get_insert()).line() as usize + 1;
    if folded
        && let Some(end) = end
        && line < cursor
        && cursor < end
        && let Some(mut at) = buffer.iter_at_line(line as i32 - 1)
    {
        at.forward_to_line_end();
        buffer.place_cursor(&at);
    }
    {
        let mut state = state.borrow_mut();
        let Some(region) = state.regions.iter().find(|r| r.start == line).copied() else {
            return;
        };
        if region.folded == folded {
            return;
        }
        if folded {
            if let Some(at) = buffer.iter_at_line(line as i32 - 1) {
                state.anchors.push(buffer.create_mark(None, &at, true));
            }
        } else {
            state.anchors.retain(|mark| {
                let at = buffer.iter_at_mark(mark).line() as usize + 1;
                if at == line {
                    buffer.delete_mark(mark);
                }
                at != line
            });
        }
    }
    refresh_folds(buffer);
}

thread_local! {
    /// Die offene Vorschlagsliste (höchstens eine).
    static COMPLETION: RefCell<Option<glib::WeakRef<gtk::Popover>>> = const { RefCell::new(None) };
}

/// Die Vorschlagsliste eines Code-Editors (angelegt beim ersten Mal).
fn completion_popover(view: &sourceview5::View) -> gtk::Popover {
    COMPLETIONS.with(|c| {
        let mut lists = c.borrow_mut();
        lists.retain(|(v, _)| v.upgrade().is_some());
        if let Some((_, popover)) = lists
            .iter()
            .find(|(v, _)| v.upgrade().as_ref() == Some(view))
        {
            return popover.clone();
        }
        let popover = gtk::Popover::new();
        popover.set_has_arrow(false);
        popover.set_position(gtk::PositionType::Bottom);
        popover.set_parent(view);
        let v = view.downgrade();
        popover.connect_closed(move |_| {
            if let Some(view) = v.upgrade() {
                view.grab_focus();
            }
        });
        lists.push((view.downgrade(), popover.clone()));
        popover
    })
}

fn close_completions() {
    if let Some(popover) = COMPLETION
        .with(|c| c.borrow_mut().take())
        .and_then(|w| w.upgrade())
    {
        popover.popdown();
    }
}

/// Ersetzt das Bezeichner-Stück vor dem Cursor durch `text`.
fn replace_word_before_cursor(view: &sourceview5::View, text: &str) {
    let buffer = view.buffer();
    let end = buffer.iter_at_mark(&buffer.get_insert());
    let mut start = end;
    while start.backward_char() {
        let c = start.char();
        if !(c.is_alphanumeric() || c == '_') {
            start.forward_char();
            break;
        }
    }
    let (mut start, mut end) = (start, end);
    buffer.begin_user_action();
    buffer.delete(&mut start, &mut end);
    buffer.insert(&mut start, text);
    buffer.end_user_action();
}

#[cfg(test)]
mod tone_tests {
    use super::{MAX_SIZE_OFFSET, apply_tone, size_offset, without_maximize};

    #[test]
    fn decoration_layout_without_maximize() {
        assert_eq!(
            without_maximize("icon:minimize,maximize,close"),
            "icon:minimize,close"
        );
        assert_eq!(without_maximize("close,maximize:menu"), "close:menu");
        assert_eq!(without_maximize("menu:close"), "menu:close");
    }

    #[test]
    fn size_offset_only_for_smaller_content() {
        // Windows 10/11: 39 px Titelleiste fehlten in der Höhe.
        assert_eq!(size_offset((1310, 426), (1310, 387)), (0, 39));
        assert_eq!(size_offset((800, 600), (800, 600)), (0, 0));
        // Größer als angefordert (Mindestgröße des Inhalts): nichts lernen.
        assert_eq!(size_offset((300, 100), (320, 152)), (0, 0));
        // Sehr viel kleiner hat der Fenstermanager entschieden (Bildschirm).
        assert_eq!(size_offset((800, 3000), (800, 1000)), (0, 0));
        assert_eq!(
            size_offset((800, 600), (800, 600 - MAX_SIZE_OFFSET)),
            (0, MAX_SIZE_OFFSET)
        );
    }

    #[test]
    fn gamma_and_opacity_on_premultiplied_pixels() {
        // BGRA, vormultipliziert: Weiß deckend, Grau 64 deckend, durchsichtig.
        let mut data = [255, 255, 255, 255, 64, 64, 64, 255, 0, 0, 0, 0];
        apply_tone(&mut data, 1.0, 0.5);
        assert_eq!(
            &data[..4],
            &[128, 128, 128, 128],
            "halbe Deckkraft, vormultipliziert"
        );
        assert_eq!(
            &data[8..],
            &[0, 0, 0, 0],
            "durchsichtig bleibt durchsichtig"
        );
        let mut grey = [64, 64, 64, 255];
        apply_tone(&mut grey, 2.0, 1.0);
        assert_eq!(
            grey,
            [128, 128, 128, 255],
            "Gamma 2 hellt auf: (64/255)^0,5"
        );
    }
}
