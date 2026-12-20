//! The row that picks the typeface of EPUB text.

use std::cell::RefCell;
use std::rc::Rc;

use bookwall_core::epub::EpubFont;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};

const CHOICES: [(EpubFont, &str); 3] = [
    (EpubFont::Book, "本の指定どおり"),
    (EpubFont::Serif, "明朝体"),
    (EpubFont::SansSerif, "ゴシック体"),
];
/// Names fontconfig gives its generic families, which the choices above cover.
const ALIASES: [&str; 6] = [
    "sans",
    "sans-serif",
    "serif",
    "monospace",
    "system-ui",
    "emoji",
];

/// A searchable row with the generic typefaces and every family installed.
#[derive(Debug)]
pub(super) struct FontRow {
    row: adw::ComboRow,
    model: gtk::StringList,
    fonts: Rc<RefCell<Vec<EpubFont>>>,
}

impl FontRow {
    pub(super) fn new(on_pick: impl Fn(EpubFont) + 'static) -> Self {
        let model = gtk::StringList::new(&[]);
        let row = adw::ComboRow::builder()
            .title("フォント")
            .enable_search(true)
            .expression(gtk::PropertyExpression::new(
                gtk::StringObject::static_type(),
                gtk::Expression::NONE,
                "string",
            ))
            .build();
        let mut fonts: Vec<EpubFont> = Vec::new();
        for (font, label) in CHOICES {
            model.append(label);
            fonts.push(font);
        }
        for family in installed_families(&row) {
            model.append(&family);
            fonts.push(EpubFont::Family(family));
        }
        row.set_model(Some(&model));
        let fonts = Rc::new(RefCell::new(fonts));
        row.connect_selected_notify({
            let fonts = Rc::clone(&fonts);
            move |row| {
                let font = fonts.borrow().get(row.selected() as usize).cloned();
                if let Some(font) = font {
                    on_pick(font);
                }
            }
        });
        Self { row, model, fonts }
    }

    pub(super) fn row(&self) -> &adw::ComboRow {
        &self.row
    }

    /// The label of the pick.
    pub(super) fn label(&self) -> Option<String> {
        let picked = self
            .row
            .selected_item()
            .and_downcast::<gtk::StringObject>()?;
        Some(picked.string().to_string())
    }

    /// Shows `font` as the pick, listing it first if it is not installed.
    pub(super) fn select(&self, font: &EpubFont) {
        let known = self.fonts.borrow().iter().position(|known| known == font);
        let position = known.unwrap_or_else(|| {
            let EpubFont::Family(name) = font else {
                return 0;
            };
            self.model.append(name);
            let mut fonts = self.fonts.borrow_mut();
            fonts.push(font.clone());
            fonts.len() - 1
        });
        let position = u32::try_from(position).unwrap_or(0);
        if self.row.selected() != position {
            self.row.set_selected(position);
        }
    }
}

fn installed_families(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    let mut families: Vec<String> = widget
        .pango_context()
        .list_families()
        .iter()
        .map(|family| family.name().to_string())
        .filter(|name| !ALIASES.contains(&name.to_lowercase().as_str()))
        .collect();
    families.sort_by_key(|name| name.to_lowercase());
    families.dedup();
    families
}
