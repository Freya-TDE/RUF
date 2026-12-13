//! Daten der Tabelle ([`crate::WidgetKind::Table`]): Spalten, Zeilen, Sortierung.
//!
//! Sortiert wird im Kern, nicht im Toolkit: angezeigt wird formatierter Text
//! (`"1.234,56 €"`, `"13.12.2026"`), sortiert nach der Art der Spalte
//! ([`SortKind`]) und – falls gesetzt – nach einem eigenen Sortierschlüssel je
//! Zelle ([`Row::sort_key`]). So sortiert die Tabelle richtig, ohne die Typen
//! des Programms zu kennen.

use std::cmp::Ordering;

use crate::style::Color;

/// Ausrichtung des Zellinhalts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    /// Für Beträge und Nummern.
    Right,
}

/// Wie eine Spalte sortiert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKind {
    /// Text in deutscher Reihenfolge (DIN 5007-1: Ä wie A, ß wie ss), ohne
    /// Unterschied zwischen Groß- und Kleinschreibung; Ziffernfolgen zählen als
    /// Zahl („Rechnung 2“ vor „Rechnung 10“).
    #[default]
    Text,
    /// Zahlen: `"1.234,56 €"`, `"-3,5"`, `"1234.56"`; ein Komma gilt als
    /// Dezimalzeichen, dann sind Punkte Tausendertrenner.
    Number,
    /// Datum (und Uhrzeit): `"13.12.2026"`, `"13.12.2026 14:30"`,
    /// `"2026-12-13"`, `"2026-12-13T14:30:00"`.
    Date,
    /// Die Spalte lässt sich nicht sortieren.
    None,
}

/// Sortierrichtung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    Ascending,
    Descending,
}

/// Eine Spalte der Tabelle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// Kennung der Spalte (z. B. für gespeicherte Einstellungen).
    pub name: String,
    /// Überschrift.
    pub title: String,
    /// Anfangsbreite in Pixeln.
    pub width: i32,
    /// Kleinste Breite beim Ziehen mit der Maus.
    pub min_width: i32,
    pub align: Align,
    /// Nimmt übrigen Platz auf.
    pub stretch: bool,
    /// Breite mit der Maus änderbar (Vorgabe: ja).
    pub resizable: bool,
    pub sort: SortKind,
}

impl Column {
    /// Eine linksbündige Textspalte, 100 Pixel breit, mindestens 30.
    pub fn new(name: &str, title: &str) -> Self {
        Self {
            name: name.to_owned(),
            title: title.to_owned(),
            width: 100,
            min_width: 30,
            align: Align::Left,
            stretch: false,
            resizable: true,
            sort: SortKind::Text,
        }
    }

    pub fn width(mut self, width: i32) -> Self {
        self.width = width;
        self
    }

    pub fn min_width(mut self, min_width: i32) -> Self {
        self.min_width = min_width;
        self
    }

    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Die Spalte nimmt übrigen Platz auf.
    pub fn stretch(mut self) -> Self {
        self.stretch = true;
        self
    }

    /// Feste Breite (nicht mit der Maus änderbar).
    pub fn fixed(mut self) -> Self {
        self.resizable = false;
        self
    }

    pub fn sort(mut self, sort: SortKind) -> Self {
        self.sort = sort;
        self
    }
}

/// Eine Zeile der Tabelle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Eindeutige Kennung (z. B. eine UUID); Auswahl und Ereignisse nennen sie.
    pub id: String,
    /// Angezeigter Text je Spalte.
    pub cells: Vec<String>,
    /// Eigener Sortierschlüssel je Spalte (`None` = der angezeigte Text).
    pub sort_keys: Vec<Option<String>>,
    /// Textfarbe der Zeile (`None` = Standard).
    pub color: Option<Color>,
}

impl Row {
    /// `id` kann alles sein, was sich als Text schreiben lässt (`&str`,
    /// `String`, `Uuid` …).
    pub fn new(id: impl ToString, cells: Vec<String>) -> Self {
        Self {
            id: id.to_string(),
            cells,
            sort_keys: Vec::new(),
            color: None,
        }
    }

    /// Sortiert Spalte `column` nach `key` statt nach dem angezeigten Text,
    /// z. B. `"1234.56"` für `"1.234,56 €"` oder `"2026-12-13"` für `"13.12.2026"`.
    pub fn sort_key(mut self, column: usize, key: impl ToString) -> Self {
        if self.sort_keys.len() <= column {
            self.sort_keys.resize(column + 1, None);
        }
        self.sort_keys[column] = Some(key.to_string());
        self
    }

    /// Textfarbe der ganzen Zeile (z. B. gedämpft für Entwürfe, rot für Überfälliges).
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Angezeigter Text der Spalte `column` (leer, wenn es sie nicht gibt).
    pub fn cell(&self, column: usize) -> &str {
        self.cells.get(column).map_or("", String::as_str)
    }

    /// Der Wert, nach dem Spalte `column` sortiert.
    fn sort_text(&self, column: usize) -> &str {
        match self.sort_keys.get(column) {
            Some(Some(key)) => key,
            _ => self.cell(column),
        }
    }
}

/// Vergleichswert einer Zelle; Zellen ohne Wert (leer, nicht lesbar) stehen
/// immer am Ende, in beiden Richtungen.
#[derive(Debug, Clone, PartialEq, PartialOrd)]
enum Key {
    /// Natürliche Reihenfolge, bei Gleichstand der Text in Kleinbuchstaben.
    Text(Vec<Part>, String),
    Number(f64),
    Date((i32, u32, u32, u32, u32, u32)),
}

fn key(kind: SortKind, text: &str) -> Option<Key> {
    match kind {
        SortKind::Text | SortKind::None => {
            let text = text.trim();
            (!text.is_empty()).then(|| Key::Text(natural(&fold(text)), text.to_lowercase()))
        }
        SortKind::Number => parse_number(text).map(Key::Number),
        SortKind::Date => parse_date(text).map(Key::Date),
    }
}

fn compare(a: &Key, b: &Key) -> Ordering {
    a.partial_cmp(b).unwrap_or(Ordering::Equal)
}

/// Reihenfolge der Zeilen (Indizes in `rows`) für die Sortierung `sort`.
/// Gleiche Werte behalten ihre ursprüngliche Reihenfolge.
pub(crate) fn order(
    columns: &[Column],
    rows: &[std::rc::Rc<Row>],
    sort: Option<(usize, SortOrder)>,
) -> Vec<usize> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    let Some((column, direction)) = sort else {
        return order;
    };
    let Some(kind) = columns
        .get(column)
        .map(|c| c.sort)
        .filter(|k| *k != SortKind::None)
    else {
        return order;
    };
    let keys: Vec<Option<Key>> = rows
        .iter()
        .map(|r| key(kind, r.sort_text(column)))
        .collect();
    order.sort_by(|&a, &b| match (&keys[a], &keys[b]) {
        (Some(x), Some(y)) => match direction {
            SortOrder::Ascending => compare(x, y),
            SortOrder::Descending => compare(y, x),
        },
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    });
    order
}

/// Typeahead: die erste Zeile ab `start` (im Kreis), deren Text in `column`
/// mit `prefix` beginnt – ohne Unterschied zwischen Groß und Klein, Ä wie A.
pub(crate) fn find_prefix(
    shown: &[std::rc::Rc<Row>],
    column: usize,
    prefix: &str,
    start: usize,
) -> Option<usize> {
    let prefix = fold(prefix);
    if prefix.is_empty() || shown.is_empty() {
        return None;
    }
    let start = start.min(shown.len() - 1);
    (start..shown.len())
        .chain(0..start)
        .find(|&i| fold(shown[i].cell(column).trim()).starts_with(&prefix))
}

/// Teil eines Texts für die natürliche Reihenfolge: Zahlen vor Buchstaben,
/// Zahlen nach ihrem Wert (Länge ohne führende Nullen, dann Ziffern).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Number(usize, String),
    Text(String),
}

fn natural(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let digit = c.is_ascii_digit();
        let end = rest
            .find(|c: char| c.is_ascii_digit() != digit)
            .unwrap_or(rest.len());
        let (chunk, tail) = rest.split_at(end);
        parts.push(if digit {
            let value = chunk.trim_start_matches('0');
            Part::Number(value.len(), value.to_owned())
        } else {
            Part::Text(chunk.to_owned())
        });
        rest = tail;
    }
    parts
}

/// Text für den Vergleich: klein, Umlaute und Akzente auf den Grundbuchstaben,
/// ß als ss (DIN 5007-1).
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'ü' | 'ú' | 'ù' | 'û' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            c => out.push(c),
        }
    }
    out
}

/// Liest eine Zahl aus formatiertem Text: Währung, Leerzeichen und Einheiten
/// fallen weg; mit Komma deutsch (`1.234,56`), sonst mit Punkt (`1234.56`).
pub(crate) fn parse_number(text: &str) -> Option<f64> {
    let negative = text.contains('-') || text.contains('−');
    let kept: String = text
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
        .collect();
    if !kept.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let normalized = if kept.contains(',') {
        kept.replace('.', "").replace(',', ".")
    } else if kept.matches('.').count() > 1 {
        // Nur Tausenderpunkte: 1.234.567
        kept.replace('.', "")
    } else {
        kept
    };
    let value: f64 = normalized.parse().ok()?;
    Some(if negative { -value } else { value })
}

/// Liest ein Datum (mit optionaler Uhrzeit) als vergleichbares Tupel.
pub(crate) fn parse_date(text: &str) -> Option<(i32, u32, u32, u32, u32, u32)> {
    let text = text.trim();
    let (date, time) = match text.split_once(['T', ' ']) {
        Some((d, t)) => (d, t.trim()),
        None => (text, ""),
    };
    let numbers = |s: &str, sep: char| -> Option<Vec<u32>> {
        s.split(sep).map(|p| p.trim().parse().ok()).collect()
    };
    let (y, m, d) = if date.contains('-') {
        match numbers(date, '-')?.as_slice() {
            [y, m, d] => (*y as i32, *m, *d),
            _ => return None,
        }
    } else {
        match numbers(date, '.')?.as_slice() {
            [d, m, y] => (*y as i32, *m, *d),
            _ => return None,
        }
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Zeitzone und Bruchteile von Sekunden (`14:30:00.5+01:00`, `Z`) zählen nicht.
    let time = time.split(['+', 'Z', 'z', '.']).next().unwrap_or_default();
    let (h, mi, s) = if time.is_empty() {
        (0, 0, 0)
    } else {
        match numbers(time, ':')?.as_slice() {
            [h, mi] => (*h, *mi, 0),
            [h, mi, s] => (*h, *mi, *s),
            _ => return None,
        }
    };
    Some((y, m, d, h, mi, s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    fn rows(cells: &[&str]) -> Vec<Rc<Row>> {
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| Rc::new(Row::new(i, vec![(*c).to_owned()])))
            .collect()
    }

    fn sorted(kind: SortKind, cells: &[&str], dir: SortOrder) -> Vec<usize> {
        order(
            &[Column::new("a", "A").sort(kind)],
            &rows(cells),
            Some((0, dir)),
        )
    }

    #[test]
    fn numbers_sort_by_value() {
        let cells = ["10,00 €", "9,00 €", "1.234,56 €", "-3,50 €", ""];
        assert_eq!(
            sorted(SortKind::Number, &cells, SortOrder::Ascending),
            [3, 1, 0, 2, 4]
        );
        // Leere Zellen bleiben auch absteigend am Ende.
        assert_eq!(
            sorted(SortKind::Number, &cells, SortOrder::Descending),
            [2, 0, 1, 3, 4]
        );
        assert_eq!(parse_number("1234.56"), Some(1234.56));
        assert_eq!(parse_number("1.234.567"), Some(1_234_567.0));
        assert_eq!(parse_number("—"), None);
    }

    #[test]
    fn text_sorts_german() {
        let cells = ["Zander", "Ärger", "apfel", "Bär", "Straße", "Strasse"];
        assert_eq!(
            sorted(SortKind::Text, &cells, SortOrder::Ascending),
            [2, 1, 3, 5, 4, 0]
        );
    }

    #[test]
    fn text_sorts_numbers_naturally() {
        let cells = [
            "Rechnung 10",
            "Rechnung 2",
            "Rechnung 1",
            "Rechnung",
            "Rechnung 002",
        ];
        // Gleicher Zahlenwert („2“, „002“): der Text entscheidet.
        assert_eq!(
            sorted(SortKind::Text, &cells, SortOrder::Ascending),
            [3, 2, 4, 1, 0]
        );
    }

    #[test]
    fn dates_sort_by_date() {
        let cells = [
            "13.12.2026",
            "2.1.2027",
            "2026-12-13T08:00:00",
            "kein Datum",
            "13.12.2026 14:30",
        ];
        assert_eq!(
            sorted(SortKind::Date, &cells, SortOrder::Ascending),
            [0, 2, 4, 1, 3]
        );
        assert_eq!(
            parse_date("2026-12-13T14:30:00.123+01:00"),
            Some((2026, 12, 13, 14, 30, 0))
        );
        assert_eq!(parse_date("32.1.2026"), None);
    }

    #[test]
    fn sort_key_overrides_text() {
        let rows: Vec<Rc<Row>> = vec![
            Rc::new(Row::new("a", vec!["zehn".into()]).sort_key(0, 10)),
            Rc::new(Row::new("b", vec!["neun".into()]).sort_key(0, 9)),
        ];
        let columns = [Column::new("n", "N").sort(SortKind::Number)];
        assert_eq!(
            order(&columns, &rows, Some((0, SortOrder::Ascending))),
            [1, 0]
        );
        // Nicht sortierbare Spalte und keine Sortierung: Reihenfolge wie geliefert.
        let none = [Column::new("n", "N").sort(SortKind::None)];
        assert_eq!(order(&none, &rows, Some((0, SortOrder::Ascending))), [0, 1]);
        assert_eq!(order(&columns, &rows, None), [0, 1]);
    }

    #[test]
    fn typeahead_finds_prefix() {
        let shown = rows(&["Becker", "Ärztehaus", "Bäcker", "Albrecht"]);
        assert_eq!(find_prefix(&shown, 0, "b", 0), Some(0));
        assert_eq!(find_prefix(&shown, 0, "ba", 0), Some(2));
        assert_eq!(find_prefix(&shown, 0, "a", 2), Some(3));
        assert_eq!(find_prefix(&shown, 0, "ar", 2), Some(1));
        assert_eq!(find_prefix(&shown, 0, "x", 0), None);
    }
}
