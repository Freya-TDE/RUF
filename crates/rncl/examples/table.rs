//! Eine Kundenliste mit `RnclTable`: 20.000 Zeilen, Suchfeld zum Filtern,
//! Sortieren per Klick auf den Spaltenkopf, Doppelklick/Enter öffnet.
//!
//! cargo run -p rncl --example table
//! cargo run -p rncl --example table -- --screenshot table.png

use std::rc::Rc;

use rncl::prelude::*;
use ruf::Color;

const CITIES: [&str; 6] = [
    "Musterstadt",
    "Österreich-Ring",
    "Aachen",
    "Zwickau",
    "Bremen",
    "Überlingen",
];
const NAMES: [&str; 8] = [
    "Familie Schäfer",
    "Ärztehaus Süd",
    "Bäckerei Müller",
    "Albrecht GmbH",
    "Zander & Söhne",
    "Öko-Hof Berger",
    "Becker Elektro",
    "Ulmer Druck",
];

/// Ein Kunde, wie ihn das Programm kennt; die Tabelle sieht nur Text.
struct Customer {
    id: String,
    number: u32,
    name: String,
    city: &'static str,
    open_cents: i64,
    since: (u32, u32, u32),
}

fn customers() -> Vec<Customer> {
    (0..20_000u32)
        .map(|i| Customer {
            id: format!("c0ffee00-0000-4000-8000-{i:012}"),
            number: 10_001 + i,
            name: format!("{} {}", NAMES[(i % 8) as usize], i / 8 + 1),
            city: CITIES[(i % 6) as usize],
            open_cents: i64::from((i * 7919) % 250_000) - 20_000,
            since: (i % 28 + 1, i % 12 + 1, 2015 + i % 12),
        })
        .collect()
}

/// `1234567` → `"12.345,67 €"`.
fn euro(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let (whole, rest) = (cents.abs() / 100, cents.abs() % 100);
    let digits = whole.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(c);
    }
    format!("{sign}{grouped},{rest:02} €")
}

fn row(c: &Customer) -> Row {
    let (d, m, y) = c.since;
    let row = Row::new(
        &c.id,
        vec![
            c.number.to_string(),
            c.name.clone(),
            c.city.to_owned(),
            format!("{d:02}.{m:02}.{y}"),
            euro(c.open_cents),
        ],
    )
    // Sortiert wird nach dem Betrag in Cent, angezeigt formatiert.
    .sort_key(4, c.open_cents);
    // Überfällig (negativ): rot.
    if c.open_cents < 0 {
        row.with_color(Color::rgb(0xd0, 0x30, 0x30))
    } else {
        row
    }
}

fn main() {
    let app = Application::new();
    let window = RnclWindow::new("Kunden");
    window.set_size(760, 460);

    RnclLabel::new(&window, "Suche:").set_position(12, 16);
    let search = RnclTextField::new(&window);
    search.set_geometry(70, 12, 300, 26);
    search.set_placeholder("Name oder Ort");

    let table = RnclTable::new(&window);
    table.set_geometry(12, 48, 736, 370);
    table.set_anchors(Anchors::ALL);
    table.set_columns(vec![
        Column::new("nr", "Kd.-Nr.")
            .width(80)
            .align(Align::Right)
            .sort(SortKind::Number),
        Column::new("name", "Name").width(220).stretch(),
        Column::new("ort", "Ort").width(140),
        Column::new("seit", "Kunde seit")
            .width(110)
            .sort(SortKind::Date),
        Column::new("offen", "Offen")
            .width(110)
            .align(Align::Right)
            .sort(SortKind::Number),
    ]);

    let status = RnclLabel::new(&window, "");
    status.set_geometry(12, 426, 736, 24);
    status.set_anchors(Anchors::BOTTOM_STRETCH);

    let all = Rc::new(customers());
    table.set_rows(all.iter().map(row).collect());
    status.set_text(&format!("{} Kunden", all.len()));

    {
        let (table, status, all) = (table.clone(), status.clone(), all.clone());
        search.on_text_changed(move |text| {
            let needle = text.to_lowercase();
            let rows: Vec<Row> = all
                .iter()
                .filter(|c| {
                    needle.is_empty()
                        || c.name.to_lowercase().contains(&needle)
                        || c.city.to_lowercase().contains(&needle)
                })
                .map(row)
                .collect();
            status.set_text(&format!("{} von {} Kunden", rows.len(), all.len()));
            table.set_rows(rows);
        });
    }
    {
        let (table, status) = (table.clone(), status.clone());
        table.clone().on_selection_changed(move |id| {
            let text = id
                .and_then(|id| table.row(&id))
                .map_or("Keine Auswahl".to_owned(), |r| {
                    format!("Gewählt: {} {}", r.cell(0), r.cell(1))
                });
            status.set_text(&text);
        });
    }
    {
        let (table, window) = (table.clone(), window.clone());
        table.clone().on_row_activated(move |id| {
            if let Some(r) = table.row(&id) {
                ruf::dialog::information(
                    Some(window.widget()),
                    "Kunde öffnen",
                    &format!("{} – {}", r.cell(0), r.cell(1)),
                );
            }
        });
    }

    window.show();

    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--screenshot") {
        let path = args.get(pos + 1).map_or("table.png", String::as_str);
        table.sort_by(4, SortOrder::Descending);
        table.select(table.visible_rows().get(2).map(String::as_str));
        Application::process_events();
        let ok = window.widget().save_screenshot(path);
        // Gefiltert und nach Text sortiert (Ö bei O, Ü bei U).
        search.set_text("ö");
        table.sort_by(2, SortOrder::Ascending);
        Application::process_events();
        let second = path.replace(".png", "-filter.png");
        let ok2 = window.widget().save_screenshot(&second);
        println!("Screenshots {path}, {second}: {}", ok && ok2);
        return;
    }

    std::process::exit(app.exec());
}
