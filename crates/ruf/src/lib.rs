//! # RUF – Rust native UI Framework
//!
//! **English:** the native foundation of the [RNCL](https://docs.rs/rncl)
//! components and of the RAD tool *Freya TDE*. RUF drives **GTK 4 widgets**
//! through a safe, pure Rust API on Linux, Windows and macOS (`gtk4-rs`):
//! the same code for every system. Layers: the GTK 4 backend behind a trait,
//! a platform-independent core (lifetime, signals, geometry, timers), and
//! [`Widget`], [`Component`], [`ComponentRegistry`] with the property model,
//! which RNCL and visual designers build on. Needs the GTK 4 (≥ 4.12) and
//! GtkSourceView 5 libraries; Windows and macOS releases can ship them
//! (see the repository's `tools/` and `docs/en/release.md`).
//!
//! **Deutsch:**
//! Das native Fundament für [RNCL](https://docs.rs/rncl)-Komponenten und das
//! RAD-Tool *Freya TDE*. RUF steuert **GTK-4-Steuerelemente** über eine
//! sichere, pure Rust-API – auf Linux, Windows und macOS (`gtk4-rs`).
//! Anwendungen und Komponenten schreiben denselben Code für alle Systeme;
//! Releases für Windows und macOS liefern die GTK-Laufzeit mit.
//!
//! ## Ebenen
//!
//! 1. **System-Ebene** – das GTK-4-Backend hinter einem Trait (intern, `backend/`).
//! 2. **Kern** – plattformunabhängige Logik: Lebensdauer, Signale,
//!    Geometrie, Timer (intern, siehe `core.rs`).
//! 3. **Logik-Ebene** – [`Widget`], [`Component`], [`ComponentRegistry`] und
//!    das Eigenschaftsmodell; darauf bauen die RNCL-Komponenten auf.
//! 4. **Designer** – spricht nur [`Component`] und [`ComponentRegistry`] an.
//!
//! ## Minimalbeispiel
//!
//! ```no_run
//! use ruf::{Application, Widget, WidgetKind};
//!
//! let app = Application::new();
//! let window = Widget::new(WidgetKind::Window);
//! window.set_text("Hallo RUF");
//! window.set_size(320, 200);
//! window.set_visible(true);
//! std::process::exit(app.exec());
//! ```

mod app;
mod backend;
mod canvas;
pub mod clipboard;
mod code;
mod component;
mod core;
pub mod dialog;
mod geometry;
mod gui_sender;
pub mod i18n;
mod menu;
mod property;
mod registry;
mod style;
mod table;
mod text;
mod timer;
mod toolkit;
mod tree;
mod widget;

pub use app::{Application, ColorScheme};
pub use canvas::{
    DropAction, DropEvent, Gallery, GalleryLayout, Image, ImageFit, KeyEvent, Modifiers,
    MouseAction, MouseEvent, Shape, measure_text,
};
pub use code::{
    BreakpointKind, BreakpointMark, Completion, DiffKind, DiffMark, Fold, GutterClick, LineMark,
    MarkKind, fold_regions,
};
pub use component::{Component, base};
pub use geometry::{Anchors, Elide, Point, Rect, Size};
pub use gui_sender::{GuiSender, post_to_gui};
pub use menu::{Menu, MenuBar, MenuEntry};
pub use property::{PropertyDescriptor, PropertyError, PropertyType, PropertyValue};
pub use registry::{ComponentFactory, ComponentInfo, ComponentRegistry, RegistryError};
pub use style::{Color, Style};
pub use table::{Align, Column, Row, SortKind, SortOrder};
pub use text::{Key, KeySpec};
pub use timer::Timer;
pub use toolkit::{Toolkit, toolkit};
pub use tree::TreeItem;
pub use widget::{AsWidget, Widget, WidgetKind};

/// `use ruf::prelude::*;` holt die wichtigsten Typen und den
/// [`Component`]-Trait (für `.set_position()` & Co.) in den Scope.
pub mod prelude {
    pub use crate::{
        Anchors, Application, AsWidget, Component, ComponentInfo, ComponentRegistry, GuiSender,
        Point, PropertyValue, Rect, Size, Timer, Widget, WidgetKind,
    };
}
