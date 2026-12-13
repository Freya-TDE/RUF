//! Positionen eines Belegs mit `RnclTable`: oben die Liste, unten die Maske
//! für die gewählte Position. Umordnen per Ziehen oder mit „Nach oben“/„Nach unten“.
//!
//! cargo run -p rncl --example positions

use std::cell::RefCell;
use std::rc::Rc;

use rncl::prelude::*;

struct Position {
    id: String,
    text: String,
    quantity: String,
}

/// Zeilen der Tabelle; die Positionsnummer ergibt sich aus der Reihenfolge.
fn rows(positions: &[Position]) -> Vec<Row> {
    positions
        .iter()
        .enumerate()
        .map(|(i, p)| {
            Row::new(
                &p.id,
                vec![(i + 1).to_string(), p.text.clone(), p.quantity.clone()],
            )
        })
        .collect()
}

fn main() {
    let app = Application::new();
    let window = RnclWindow::new("Positionen");
    window.set_size(520, 360);

    let positions = Rc::new(RefCell::new(
        [
            "Montage",
            "Kabel NYM 3x1,5",
            "Steckdose",
            "Anfahrt",
            "Kleinmaterial",
        ]
        .iter()
        .enumerate()
        .map(|(i, text)| Position {
            id: format!("p{i}"),
            text: (*text).to_owned(),
            quantity: format!("{},00", i + 1),
        })
        .collect::<Vec<_>>(),
    ));

    let table = RnclTable::new(&window);
    table.set_geometry(12, 12, 400, 240);
    table.set_anchors(Anchors::ALL);
    // Positionen haben eine feste Reihenfolge: keine Kopf-Sortierung.
    table.set_columns(vec![
        Column::new("pos", "Pos.")
            .width(50)
            .align(Align::Right)
            .sort(SortKind::None),
        Column::new("text", "Bezeichnung")
            .width(240)
            .stretch()
            .sort(SortKind::None),
        Column::new("menge", "Menge")
            .width(80)
            .align(Align::Right)
            .sort(SortKind::None),
    ]);
    table.set_rows(rows(&positions.borrow()));
    table.set_reorderable(true);

    let up = RnclButton::new(&window, "Nach oben");
    up.set_geometry(420, 12, 88, 30);
    up.set_anchors(Anchors::TOP_RIGHT);
    let down = RnclButton::new(&window, "Nach unten");
    down.set_geometry(420, 48, 88, 30);
    down.set_anchors(Anchors::TOP_RIGHT);

    // Die Maske für die gewählte Position (hier nur als Text).
    let mask = RnclLabel::new(&window, "Keine Position gewählt");
    mask.set_geometry(12, 264, 496, 24);
    mask.set_anchors(Anchors::BOTTOM_STRETCH);
    let show = {
        let (positions, mask) = (positions.clone(), mask.clone());
        Rc::new(move |id: Option<String>| {
            let positions = positions.borrow();
            let text = id
                .and_then(|id| positions.iter().position(|p| p.id == id))
                .map_or("Keine Position gewählt".to_owned(), |i| {
                    let p = &positions[i];
                    format!("Position {}: {} – Menge {}", i + 1, p.text, p.quantity)
                });
            mask.set_text(&text);
        })
    };
    {
        let show = show.clone();
        table.on_selection_changed(move |id| show(id));
    }

    // Gezogen: die Tabelle hat schon verschoben; die Anwendung zieht ihre Daten
    // nach und nummeriert neu. Danach wählt die Tabelle die Zeile.
    {
        let (positions, t, show) = (positions.clone(), table.clone(), show.clone());
        table.on_row_moved(move |id, to| {
            let mut list = positions.borrow_mut();
            if let Some(from) = list.iter().position(|p| p.id == id) {
                let p = list.remove(from);
                list.insert(to, p);
            }
            t.set_rows(rows(&list));
            drop(list);
            // War die Zeile schon gewählt, meldet die Tabelle keinen Wechsel:
            // die Nummer in der Maske trotzdem nachziehen.
            show(t.selected());
        });
    }

    // Knöpfe: dasselbe von Hand.
    let shift = {
        let (positions, table, show) = (positions.clone(), table.clone(), show.clone());
        move |delta: isize| {
            let Some(id) = table.selected() else { return };
            let mut list = positions.borrow_mut();
            let Some(from) = list.iter().position(|p| p.id == id) else {
                return;
            };
            let Some(to) = from.checked_add_signed(delta).filter(|&t| t < list.len()) else {
                return;
            };
            list.swap(from, to);
            table.set_rows(rows(&list));
            drop(list);
            table.select(Some(&id));
            show(Some(id));
        }
    };
    let s = shift.clone();
    up.on_clicked(move || s(-1));
    down.on_clicked(move || shift(1));

    window.show();
    std::process::exit(app.exec());
}
