//! Formula manager: one list of every technical indicator the app can draw (built-in, user
//! scripts, Tongdaxin formulas), opened with Ctrl+F or from Settings > Scripts.
//! The editing buttons are placeholders for the next step; list, search, preview and close work.
use super::{kit, l, theme::*};
use eframe::egui::{self, pos2, vec2, Align2, Color32, RichText, Sense, Ui};

#[derive(Clone)]
struct Item {
    key: String,
    name: String,
    cat: &'static str,
    /// file to read for the preview (user scripts and .tdx formulas)
    file: Option<std::path::PathBuf>,
    note: String,
}#[derive(Default)]
struct State {
    open: bool,
    filter: String,
    sel: Option<String>,
    preview: bool,
    find: bool,
    folded: std::collections::HashSet<&'static str>,
    /// (item key, source) of the preview, so files are not read every frame
    cached: Option<(String, String)>,
    /// item key waiting for the second click of Delete
    confirm: Option<String>,
    /// result of the last Modify / Delete
    msg: String,
}

thread_local! { static UI: std::cell::RefCell<State> = std::cell::RefCell::new(State::default()); }

pub fn open() { UI.with_borrow_mut(|s| s.open = true); }
pub fn is_open() -> bool { UI.with_borrow(|s| s.open) }

/// Screenshot hook (`T1_FORMULA=2`): select the first indicator and open its preview.
pub fn preview_first() {
    UI.with_borrow_mut(|s| { s.sel = items().first().map(|i| i.key.clone()); s.preview = true; });
}

/// Built-in indicators, by the list they belong to (main chart or a sub-pane).
const SYSTEM: &[(&str, &str)] = &[
    ("Main chart indicators", "MA"),
    ("Main chart indicators", "VWAP"),
    ("Main chart indicators", "BOLL"),
    ("Main chart indicators", "S/R"),
    ("Main chart indicators", "Volume profile"),
    ("Main chart indicators", "Footprint"),
    ("Main chart indicators", "Liquidation map"),
    ("Main chart indicators", "Liquidity walls"),
    ("Main chart indicators", "Mark price"),
    ("Sub-chart indicators", "VOL"),
    ("Sub-chart indicators", "CVD"),
    ("Sub-chart indicators", "OI"),
    ("Sub-chart indicators", "Long / short"),
    ("Sub-chart indicators", "Funding"),
    ("Sub-chart indicators", "Basis"),
    ("Sub-chart indicators", "Premium"),
    ("Sub-chart indicators", "OFI"),
    ("Sub-chart indicators", "Book flow"),
    ("Sub-chart indicators", "RSI"),
    ("Sub-chart indicators", "MACD"),
    ("Sub-chart indicators", "Delta"),
    ("Sub-chart indicators", "IV"),
    ("Sub-chart indicators", "Skew"),
];

const CATS: [&str; 4] = ["Main chart indicators", "Sub-chart indicators", "User indicators", "Tongdaxin indicators"];

fn items() -> Vec<Item> {
    let mut v: Vec<Item> = SYSTEM.iter().map(|(cat, name)| Item {
        key: format!("sys:{name}"), name: (*name).to_string(), cat, file: None, note: l("Built-in indicator").to_string(),
    }).collect();
    let tdx: Vec<_> = crate::script::tdx_list();
    let tdx_stems: std::collections::HashSet<String> = tdx.iter().map(|(stem, ..)| stem.clone()).collect();
    for (stem, name, err) in crate::script::list() {
        if tdx_stems.contains(&stem) { continue; }
        let file = crate::script::dir().and_then(|d| ["ts", "js"].iter().map(|e| d.join(format!("{stem}.{e}"))).find(|p| p.exists()));
        v.push(Item {
            key: format!("js:{stem}"), name, cat: "User indicators", file,
            note: err.unwrap_or_else(|| l("User script").to_string()),
        });
    }
    for (stem, name, err, overlay) in tdx {
        let file = crate::script::dir().map(|d| d.join(format!("{stem}.tdx")));
        let note = err.unwrap_or_else(|| l(if overlay { "Draw over the candles" } else { "Sub-chart indicators" }).to_string());
        v.push(Item { key: format!("tdx:{stem}"), name, cat: "Tongdaxin indicators", file, note });
    }
    v
}

fn preview_source(it: &Item) -> String {
    if let Some(p) = &it.file {
        match std::fs::read_to_string(p) {
            Ok(s) => s,
            Err(e) => format!("{}: {e}", p.display()),
        }
    } else {
        format!("{}\n\n{}", it.name, it.note)
    }
}

/// The stem of a `.tdx` item (`tdx:<stem>`), empty for anything else.
fn tdx_stem(key: &str) -> &str {
    if key.starts_with("tdx:") { key.split_once(':').map_or("", |(_, v)| v) } else { "" }
}

/// Modify: a `.tdx` opens in the formula editor, a `.ts`/`.js` in its own file; a built-in has no source.
fn edit_item(it: &Item) -> Result<(), String> {
    if it.key.starts_with("tdx:") {
        crate::formula_edit::open(&it.name, tdx_stem(&it.key), it.file.as_deref());
        Ok(())
    } else if let Some(p) = &it.file {
        crate::settings::reveal(p);
        Ok(())
    } else {
        Err(l("Built-in indicator").to_string())
    }
}

/// Delete: removes the item's file (a built-in indicator has none).
fn delete_item(it: &Item) -> Result<(), String> {
    let p = it.file.as_ref().ok_or_else(|| l("Built-in indicator").to_string())?;
    std::fs::remove_file(p).map_err(|e| format!("{}: {e}", p.display()))?;
    crate::script::refresh();
    Ok(())
}

/// Row of a formula or folder in the list.
fn row(ui: &mut Ui, name: &str, indent: f32, selected: bool, strong: bool, marker: Option<char>) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    let p = ui.painter();
    if selected { p.rect_filled(r, 3, accent().gamma_multiply(0.2)); }
    else if resp.hovered() { p.rect_filled(r, 3, hl()); }
    let x = r.left() + 6.0 + indent;
    let mut text = String::new();
    if let Some(m) = marker { text.push_str(&format!("{m} ")); }
    text.push_str(name);
    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, text, prop_m(12.5),
        if selected { fg_strong() } else if strong { fg_strong() } else { fg() });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn show(ctx: &egui::Context) {
    UI.with_borrow_mut(|s| {
        if !s.open { return; }
        let frame = egui::Frame::new().fill(panel()).corner_radius(6).stroke(egui::Stroke::new(1.0, line())).inner_margin(0)
            .shadow(egui::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(if light() { 50 } else { 150 }) });
        let items = items();
        let mut close = false;
        // the row double-clicked this frame: its editor opens once the list is done
        let mut edit: Option<String> = None;
        // Modify / Delete, applied once the list's borrows end (Delete needs the second click)
        let mut modify = false;
        let mut del = false;
        let sel_item: Option<Item> = s.sel.as_deref().and_then(|k| items.iter().find(|i| i.key == k)).cloned();
        let editable = sel_item.as_ref().is_some_and(|i| i.file.is_some());
        let confirming = sel_item.as_ref().is_some_and(|i| s.confirm.as_deref() == Some(i.key.as_str()));
        let m = egui::Modal::new(egui::Id::new("formula-manager")).frame(frame).show(ctx, |ui| {
            ui.set_width(780.0);
            ui.set_height(560.0);
            // header
            let (hr, _) = ui.allocate_exact_size(vec2(780.0, 46.0), Sense::hover());
            ui.painter().hline(hr.x_range(), hr.bottom() - 0.5, egui::Stroke::new(1.0, line()));
            let mut head = ui.new_child(egui::UiBuilder::new().max_rect(hr.shrink2(vec2(16.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
            head.label(RichText::new(l("Formula manager")).font(prop_s(16.0)).color(fg_strong()));
            head.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{}: {}", l("Indicators"), items.len())).font(prop(12.0)).color(mu()));
            });
            // search
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(l("Find")).font(prop_m(12.5)).color(mu()));
                let r = ui.add(egui::TextEdit::singleline(&mut s.filter).hint_text(l("Search formulas")).desired_width(280.0).font(prop(12.5)));
                if std::mem::take(&mut s.find) { r.request_focus(); }
            });
            ui.add_space(6.0);
            // list + buttons
            let body_h = 560.0 - 46.0 - 34.0 - 30.0 - if s.preview { 132.0 } else { 0.0 };
            ui.horizontal_top(|ui| {
                ui.add_space(16.0);
                ui.set_height(body_h);
                egui::Frame::new().fill(bg()).stroke(egui::Stroke::new(1.0, line())).corner_radius(4)
                    .inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                    ui.set_width(590.0);
                    ui.set_height(body_h - 10.0);
                    egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                        // the body is a horizontal layout (list beside the buttons): the rows need a vertical one
                        ui.vertical(|ui| {
                        let f = s.filter.to_lowercase();
                        let mut any = false;
                        for cat in CATS {
                            let hits: Vec<&Item> = items.iter().filter(|i| i.cat == cat)
                                .filter(|i| f.is_empty() || i.name.to_lowercase().contains(&f)).collect();
                            if hits.is_empty() { continue; }
                            any = true;
                            let folded = s.folded.contains(cat);
                            let name = l(cat);
                            if row(ui, name, 0.0, false, true, Some(if folded { '▸' } else { '▾' })).clicked() {
                                if folded { s.folded.remove(cat); } else { s.folded.insert(cat); }
                            }
                            if !folded {
                                for it in hits {
                                    let r = row(ui, &it.name, 18.0, s.sel.as_deref() == Some(it.key.as_str()), false, None);
                                    if r.clicked() { s.sel = Some(it.key.clone()); s.confirm = None; }
                                    if r.double_clicked() { edit = Some(it.key.clone()); }
                                }
                            }
                        }
                        if !any { ui.label(RichText::new(l("No matching formulas")).font(prop(12.5)).color(mu())); }
                        });
                    });
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(150.0);
                    let b = |ui: &mut Ui, text: &str, on: bool| {
                        kit::button(ui, text, kit::Look::Secondary, kit::H, Some(150.0), on)
                    };
                    if b(ui, l("New"), true).clicked() { crate::formula_edit::open_new(); }
                    if b(ui, l("Modify"), editable).on_disabled_hover_text(l("Built-in indicator")).clicked() { modify = true; }
                    let (label, on) = if confirming { (l("Delete?"), editable) } else { (l("Delete"), editable) };
                    if b(ui, label, on).on_disabled_hover_text(l("Built-in indicator")).clicked() {
                        if confirming { del = true; } else if let Some(i) = &sel_item { s.confirm = Some(i.key.clone()); }
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if kit::button(ui, l("Move up"), kit::Look::Secondary, kit::H, Some(71.0), false).clicked() {}
                        if kit::button(ui, l("Move down"), kit::Look::Secondary, kit::H, Some(71.0), false).clicked() {}
                    });
                    ui.add_space(4.0);
                    if b(ui, l("Add to favorites"), false).clicked() {}
                    if b(ui, l("Find"), true).clicked() { s.find = true; }
                    if b(ui, l("Preview"), true).clicked() { s.preview = !s.preview; }
                    if b(ui, l("Linked preview"), true).clicked() { s.preview = true; }
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(4.0);
                    if b(ui, l("Export formula"), false).clicked() {}
                    if b(ui, l("Quick export"), false).clicked() {}
                    if b(ui, l("Import formula"), false).clicked() {}
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(4.0);
                    if kit::button(ui, l("Close window"), kit::Look::Secondary, kit::H, Some(150.0), true).clicked() { close = true; }
                });
            });
            // preview
            if s.preview {
                let it = s.sel.as_deref().and_then(|k| items.iter().find(|i| i.key == k));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.label(RichText::new(match it { Some(i) => format!("{}: {}", l("Preview"), i.name), None => l("Preview").to_string() })
                        .font(prop_m(12.5)).color(fg_strong()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if kit::button(ui, l("Close window"), kit::Look::Ghost, kit::H_SM, None, true).clicked() { s.preview = false; }
                    });
                });
                if let Some(it) = it {
                    if s.cached.as_ref().is_none_or(|(k, _)| k != &it.key) {
                        s.cached = Some((it.key.clone(), preview_source(it)));
                    }
                    let src = s.cached.as_ref().map_or(String::new(), |(_, v)| v.clone());
                    ui.indent("preview", |ui| {
                    egui::Frame::new().fill(bg()).stroke(egui::Stroke::new(1.0, line())).corner_radius(4)
                        .inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                        ui.set_width(748.0);
                        egui::ScrollArea::vertical().max_height(96.0).auto_shrink([false, true]).show(ui, |ui| {
                            ui.label(RichText::new(src).font(mono(11.0)).color(fg()));
                        });
                    });
                    });
                }
            }
            // status
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(if s.msg.is_empty() { l("Select an indicator to preview its formula").to_string() } else { s.msg.clone() })
                    .font(prop(11.5)).color(if s.msg.is_empty() { dim() } else { fg() }));
            });
            ui.add_space(4.0);
        });
        if modify {
            s.msg = match sel_item.as_ref().map(edit_item) {
                Some(Err(e)) => e,
                _ => String::new(),
            };
        }
        if del {
            match sel_item.as_ref().map(delete_item) {
                Some(Ok(())) => {
                    s.sel = None;
                    s.cached = None;
                    s.preview = false;
                    s.msg.clear();
                }
                Some(Err(e)) => s.msg = e,
                None => {}
            }
            s.confirm = None;
        }
        if let Some(k) = edit {
            if let Some(it) = items.iter().find(|i| i.key == k) {
                if k.starts_with("js:") || it.file.is_none() {
                    // TypeScript indicators and built-ins are edited in their own file: the manager only previews them
                    s.sel = Some(k);
                    s.preview = true;
                } else {
                    crate::formula_edit::open(&it.name, tdx_stem(&k), it.file.as_deref());
                }
            }
        }
        if m.should_close() && !crate::formula_edit::is_open() || close { s.open = false; }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_removes_the_file_and_refuses_a_builtin() {
        let p = std::env::temp_dir().join(format!("depth-formula-del-{}.tdx", std::process::id()));
        std::fs::write(&p, "{名称: x}\nX:1;").unwrap();
        let it = Item { key: "tdx:x".into(), name: "x".into(), cat: "Tongdaxin indicators", file: Some(p.clone()), note: String::new() };
        assert_eq!(tdx_stem(&it.key), "x");
        assert!(delete_item(&it).is_ok());
        assert!(!p.exists());
        let builtin = Item { key: "sys:MA".into(), name: "MA".into(), cat: "Main chart indicators", file: None, note: String::new() };
        assert!(delete_item(&builtin).is_err());
        assert!(edit_item(&builtin).is_err());
    }
}
