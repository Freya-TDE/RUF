use ruf::{
    AsWidget, Column, Component, ComponentInfo, PropertyDescriptor, PropertyError, PropertyValue,
    Row, SortOrder, Widget, WidgetKind, base,
};

/// Eine Tabelle mit Spalten (`GtkColumnView`) – für lange Listen wie Kunden,
/// Artikel oder Belege.
///
/// * **Virtualisiert:** nur die sichtbaren Zeilen haben Widgets, auch
///   zehntausende Zeilen bleiben flüssig.
/// * **Zeilen mit Kennung** (z. B. eine UUID): Auswahl und Ereignisse nennen
///   sie; die Auswahl bleibt beim Neuladen ([`set_rows`](Self::set_rows)) und
///   Umsortieren erhalten, ebenso die Scrollposition.
/// * **Sortieren:** Klick auf den Spaltenkopf, ein zweiter Klick dreht die
///   Richtung; je Spalte als Text (deutsche Reihenfolge), Zahl oder Datum
///   ([`ruf::SortKind`]), bei Bedarf nach einem eigenen Schlüssel je Zelle
///   ([`Row::sort_key`]) statt nach dem angezeigten Text.
/// * **Tastatur:** Pfeiltasten, Bild auf/ab, Pos1/Ende, Enter (wie
///   Doppelklick) und Typeahead (Tippen springt zur ersten passenden Zeile in
///   der sortierten bzw. ersten Spalte).
///
/// ```no_run
/// use rncl::prelude::*;
///
/// # let window = RnclWindow::new("Kunden");
/// let table = RnclTable::new(&window);
/// table.set_columns(vec![
///     Column::new("nr", "Kd.-Nr.").width(80).align(Align::Right),
///     Column::new("name", "Name").width(220).stretch(),
///     Column::new("offen", "Offen").width(100).align(Align::Right).sort(SortKind::Number),
/// ]);
/// table.set_rows(vec![
///     Row::new("7f3c…", vec!["10001".into(), "Familie Schäfer".into(), "1.234,56 €".into()])
///         .sort_key(2, "1234.56"),
/// ]);
/// table.on_row_activated(|id| println!("öffnen: {id}"));
/// ```
#[derive(Debug, Clone)]
pub struct RnclTable {
    widget: Widget,
}

impl RnclTable {
    pub const TYPE_NAME: &'static str = "RnclTable";

    /// Erzeugt eine leere Tabelle (Standardgröße 320×200).
    pub fn new<P: AsWidget + ?Sized>(parent: &P) -> Self {
        Self::with_parent(Some(parent.as_widget()))
    }

    pub fn with_parent(parent: Option<&Widget>) -> Self {
        let widget = Widget::create(WidgetKind::Table, parent);
        widget.set_size(320, 200);
        Self { widget }
    }

    /// Ersetzt die Spalten. Eine Sortierung nach einer Spalte, die es nicht
    /// mehr gibt, fällt weg.
    pub fn set_columns(&self, columns: Vec<Column>) {
        self.widget.set_table_columns(columns);
    }

    pub fn columns(&self) -> Vec<Column> {
        self.widget.table_columns()
    }

    /// Index der Spalte mit dieser Kennung.
    pub fn column_index(&self, name: &str) -> Option<usize> {
        self.columns().iter().position(|c| c.name == name)
    }

    /// Ersetzt alle Zeilen (z. B. beim Filtern während der Eingabe).
    /// Sortierung, Scrollposition und Auswahl bleiben, soweit möglich; fehlt
    /// die gewählte Zeile, meldet [`on_selection_changed`](Self::on_selection_changed)
    /// `None`.
    pub fn set_rows(&self, rows: Vec<Row>) {
        self.widget.set_table_rows(rows);
    }

    pub fn row_count(&self) -> usize {
        self.widget.table_row_count()
    }

    /// Die Zeile mit dieser Kennung.
    pub fn row(&self, id: &str) -> Option<Row> {
        self.widget.table_row(id)
    }

    /// Kennungen der Zeilen in der angezeigten (sortierten) Reihenfolge.
    pub fn visible_rows(&self) -> Vec<String> {
        self.widget.visible_tree_items()
    }

    /// Wählt die Zeile mit dieser Kennung (`None` = keine Auswahl) und holt
    /// sie in den sichtbaren Bereich – z. B. nach dem Speichern dieselbe Zeile.
    pub fn select(&self, id: Option<&str>) {
        self.widget.select_tree_item(id);
    }

    /// Kennung der gewählten Zeile.
    pub fn selected(&self) -> Option<String> {
        self.widget.selected_tree_item()
    }

    /// Sortiert nach der Spalte `column` (wie ein Klick auf ihren Kopf).
    pub fn sort_by(&self, column: usize, order: SortOrder) {
        self.widget.sort_table(Some((column, order)));
    }

    /// Hebt die Sortierung auf: Zeilen wie geliefert.
    pub fn clear_sort(&self) {
        self.widget.sort_table(None);
    }

    /// Aktuelle Sortierung: Spalte und Richtung.
    pub fn sort(&self) -> Option<(usize, SortOrder)> {
        self.widget.table_sort()
    }

    /// Zeilen per Ziehen mit der Maus umordnen (Vorgabe: aus), z. B. Positionen
    /// eines Belegs. Wirkt nur ohne Sortierung (nach [`clear_sort`](Self::clear_sort);
    /// Spalten mit `SortKind::None` lassen sich gar nicht sortieren). Die Tabelle
    /// verschiebt die Zeile selbst, wählt sie und meldet es über
    /// [`on_row_moved`](Self::on_row_moved).
    pub fn set_reorderable(&self, reorderable: bool) {
        self.widget.set_table_reorderable(reorderable);
    }

    pub fn is_reorderable(&self) -> bool {
        self.widget.is_table_reorderable()
    }

    /// Eine Zeile wurde per Ziehen verschoben: Kennung und neue Stelle (ab 0)
    /// – die Anwendung zieht ihre eigenen Daten nach (z. B. Positionsnummern).
    pub fn on_row_moved(&self, f: impl FnMut(String, usize) + 'static) {
        self.widget.on_table_row_moved(f);
    }

    /// Auswahlwechsel mit der Kennung (`None` = keine Auswahl), per Maus,
    /// Tastatur oder Code.
    pub fn on_selection_changed(&self, mut f: impl FnMut(Option<String>) + 'static) {
        self.widget
            .on_tree_selection_changed(move |id| f((!id.is_empty()).then_some(id)));
    }

    /// Doppelklick bzw. Enter auf einer Zeile.
    pub fn on_row_activated(&self, f: impl FnMut(String) + 'static) {
        self.widget.on_tree_item_activated(f);
    }

    /// Rechtsklick auf eine Zeile (sie ist dann gewählt): Kennung und Position
    /// relativ zur Tabelle – passend für `widget().popup_menu(&menu, x, y)`;
    /// die Wahl meldet `on_menu` des Fensters.
    pub fn on_context_menu(&self, mut f: impl FnMut(String, i32, i32) + 'static) {
        let widget = self.widget.clone();
        self.widget.on_mouse(move |e| {
            if e.button == 3
                && let Some(id) = widget.selected_tree_item()
            {
                f(id, e.x, e.y);
            }
        });
    }

    pub fn info() -> ComponentInfo {
        ComponentInfo::new(Self::TYPE_NAME, |parent| {
            Box::new(Self::with_parent(parent))
        })
        .category("Input")
        .description("Table with sortable columns and many rows")
    }
}

impl Component for RnclTable {
    fn widget(&self) -> &Widget {
        &self.widget
    }

    fn type_name(&self) -> &'static str {
        Self::TYPE_NAME
    }

    fn properties(&self) -> Vec<PropertyDescriptor> {
        base::descriptors()
    }

    fn property(&self, name: &str) -> Option<PropertyValue> {
        base::get(&self.widget, name)
    }

    fn set_property(&mut self, name: &str, value: PropertyValue) -> Result<(), PropertyError> {
        base::set(&self.widget, name, value)
    }
}
