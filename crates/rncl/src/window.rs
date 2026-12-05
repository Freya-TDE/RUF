use ruf::{
    Component, ComponentInfo, Menu, MenuBar, Point, PropertyDescriptor, PropertyError,
    PropertyType, PropertyValue, Rect, Widget, WidgetKind, base,
};

/// Ein Top-Level-Fenster – der Container für alle anderen Komponenten.
///
/// Wird das (besitzende) `RnclWindow` gedroppt, schließt sich das Fenster und
/// alle enthaltenen Komponenten werden mit freigegeben.
#[derive(Debug, Clone)]
pub struct RnclWindow {
    widget: Widget,
}

impl RnclWindow {
    pub const TYPE_NAME: &'static str = "RnclWindow";
    pub const TITLE: &'static str = "title";

    /// Erzeugt ein (noch unsichtbares) Fenster mit Titel und Standardgröße 640×480.
    pub fn new(title: &str) -> Self {
        let widget = Widget::new(WidgetKind::Window);
        widget.set_text(title);
        widget.set_size(640, 480);
        Self { widget }
    }

    pub fn set_title(&self, title: &str) {
        self.widget.set_text(title);
    }

    pub fn title(&self) -> String {
        self.widget.text()
    }

    /// Wird bei jeder Größenänderung mit neuer Breite und Höhe aufgerufen –
    /// hier die Kinder neu anordnen.
    pub fn on_resized(&self, f: impl FnMut(i32, i32) + 'static) {
        self.widget.on_resized(f);
    }

    /// Wird vor dem Schließen aufgerufen; `false` hält das Fenster offen.
    pub fn on_close_requested(&self, f: impl FnMut() -> bool + 'static) {
        self.widget.on_close_requested(f);
    }

    /// Tastenkürzel für dieses Fenster, z. B. `"Ctrl+S"`. `false` bei ungültiger Folge.
    pub fn add_shortcut(&self, sequence: &str, f: impl FnMut() + 'static) -> bool {
        self.widget.add_shortcut(sequence, f)
    }

    /// Menüleiste: Titel und Menü je Eintrag. Gewählte Einträge (auch per
    /// Tastenkürzel) meldet [`RnclWindow::on_menu`].
    pub fn set_menu_bar(&self, bar: MenuBar) {
        self.widget.set_menu_bar(bar);
    }

    /// Die Menükürzel von `source` gelten auch in diesem Fenster (außer
    /// denen seines eigenen Menüs); gewählte Einträge meldet `source`.
    pub fn inherit_menu_shortcuts(&self, source: &RnclWindow) -> usize {
        self.widget.inherit_menu_shortcuts(&source.widget)
    }

    /// Gewählter Menüeintrag (Kennung) – aus Menüleiste, Kontextmenü oder Kürzel.
    pub fn on_menu(&self, f: impl FnMut(String) + 'static) {
        self.widget.on_menu(f);
    }

    /// Zeigt ein Kontextmenü an `x`/`y` im Fenster.
    pub fn popup_menu(&self, menu: &Menu, x: i32, y: i32) -> bool {
        self.widget.popup_menu(menu, x, y)
    }

    /// Setzt die Position auf dem Bildschirm (vor dem Anzeigen vorgemerkt).
    /// `false`, wenn das System es nicht erlaubt (Wayland).
    pub fn set_screen_position(&self, x: i32, y: i32) -> bool {
        self.widget.set_window_position(x, y)
    }

    /// Position auf dem Bildschirm, solange das Fenster angezeigt wird.
    pub fn screen_position(&self) -> Option<Point> {
        self.widget.window_position()
    }

    /// Sichtbares Rechteck auf dem Bildschirm (mit Titelleiste und Rahmen,
    /// ohne Schatten), solange das Fenster angezeigt wird.
    pub fn frame(&self) -> Option<Rect> {
        self.widget.window_frame()
    }

    /// Lage und Größe so setzen, dass das sichtbare Rechteck `frame` ist.
    pub fn set_frame(&self, frame: Rect) -> bool {
        self.widget.set_window_frame(frame)
    }

    /// Arbeitsfläche des Bildschirms, auf dem das Fenster liegt (ohne
    /// Taskleiste, Dock und Panels).
    pub fn work_area(&self) -> Option<Rect> {
        self.widget.window_work_area()
    }

    /// Schatten an oder aus (siehe [`ruf::Widget::set_window_shadow`]).
    pub fn set_shadow(&self, shadow: bool) {
        self.widget.set_window_shadow(shadow);
    }

    /// Maximieren erlauben oder verbieten (Knopf, Doppelklick, Kürzel).
    pub fn set_maximizable(&self, maximizable: bool) {
        self.widget.set_window_maximizable(maximizable);
    }

    /// Der Anwender will maximieren; `true` = selbst erledigt (das Fenster
    /// bleibt normal), `false` = das System maximiert.
    pub fn on_maximize_requested(&self, f: impl FnMut() -> bool + 'static) {
        self.widget.on_maximize_requested(f);
    }

    /// Schließt das Fenster. Ist es das letzte, endet `Application::exec`.
    pub fn close(&self) {
        self.widget.close();
    }

    pub fn info() -> ComponentInfo {
        // Fenster sind immer Top-Level; ein übergebenes Elternteil wird ignoriert.
        ComponentInfo::new(Self::TYPE_NAME, |_| Box::new(Self::new("Fenster")))
            .category("Container")
            .description("Top-level window that contains other components")
            .container(true)
    }
}

impl Component for RnclWindow {
    fn widget(&self) -> &Widget {
        &self.widget
    }

    fn type_name(&self) -> &'static str {
        Self::TYPE_NAME
    }

    fn properties(&self) -> Vec<PropertyDescriptor> {
        let mut props = base::descriptors();
        props.push(PropertyDescriptor::new(
            Self::TITLE,
            PropertyType::Text,
            "Window title",
        ));
        props
    }

    fn property(&self, name: &str) -> Option<PropertyValue> {
        match name {
            Self::TITLE => Some(self.title().into()),
            _ => base::get(&self.widget, name),
        }
    }

    fn set_property(&mut self, name: &str, value: PropertyValue) -> Result<(), PropertyError> {
        match name {
            Self::TITLE => self.set_title(base::expect_text(name, &value)?),
            _ => return base::set(&self.widget, name, value),
        }
        Ok(())
    }
}
