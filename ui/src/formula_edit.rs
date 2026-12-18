//! Indicator formula editor (Tongdaxin style): New opens it empty, double-clicking a formula in the
//! manager opens its source. Two tabs: the parameters (name, min, max, default — read by name in the
//! formula, `MA(CLOSE, N1)`) and the formula itself. OK checks the rows and the formula with the .tdx
//! engine first: a problem keeps the dialog open and shows the message in the bottom pane.
use super::{kit, l, theme::*};
use eframe::egui::scroll_area::ScrollBarVisibility;
use eframe::egui::{self, pos2, vec2, Align2, Color32, RichText, Sense, Ui};

/// A row of the parameter table: text as typed, parsed and checked on Test / OK. A row with an empty
/// name and three empty values is unused (the table starts with four, as Tongdaxin's does).
#[derive(Clone, Default)]
struct ParamRow {
    name: String,
    min: String,
    max: String,
    def: String,
}

impl From<&crate::tdx::Param> for ParamRow {
    fn from(p: &crate::tdx::Param) -> Self {
        ParamRow { name: p.name.clone(), min: p.min.to_string(), max: p.max.to_string(), def: p.def.to_string() }
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    Formula,
    Params,
}

#[derive(Default)]
struct State {
    open: bool,
    /// .tdx file stem being edited; empty for a formula that has no file yet
    stem: String,
    name: String,
    src: String,
    /// draw over the candles (`{主图}`) instead of in a sub-pane
    overlay: bool,
    params: Vec<ParamRow>,
    tab: Tab,
    err: String,
    /// whether the formula editor shows a line-number gutter
    show_lines: bool,
    /// code font size in the formula box; 0 means the default (a thread-local State starts empty)
    font_size: f32,
    /// dialog top-left while not maximized; None = centered
    pos: Option<egui::Pos2>,
    /// dialog fills the viewport
    maximized: bool,
}

impl State {
    fn fs(&self) -> f32 { if self.font_size > 0.0 { self.font_size } else { 13.0 } }
}

thread_local! { static UI: std::cell::RefCell<State> = std::cell::RefCell::new(State::default()); }

/// The formula box's colours on its white background.
const CODE_BLACK: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
const CODE_GREEN: Color32 = Color32::from_rgb(0x0a, 0x8a, 0x3c);
const CODE_GREY: Color32 = Color32::from_rgb(0x8c, 0x8c, 0x8c);

/// Tongdaxin colouring for the source: `{comments}` grey, built-in functions green, everything else
/// (the formula's own names, numbers, punctuation) black. A built-in is an ASCII upper-case word
/// followed by `(`; a user's variable is normally Chinese or carries a digit, so it stays black.
fn code_job(src: &str, fs: f32) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    let fmt = |color: Color32| TextFormat { font_id: mono(fs), color, ..Default::default() };
    let mut job = LayoutJob::default();
    let (mut from, mut cur, mut i) = (0usize, CODE_BLACK, 0usize);
    while i < src.len() {
        let ch = src[i..].chars().next().unwrap();
        let (next, col) = if ch == '{' {
            (src[i..].find('}').map_or(src.len(), |k| i + k + 1), CODE_GREY)
        } else if ch == '\'' {
            (src[i + 1..].find('\'').map_or(src.len(), |k| i + k + 2), CODE_BLACK)
        } else if ch.is_alphanumeric() || ch == '_' || ch == '％' || ch == '￥' {
            let mut j = i;
            for c in src[i..].chars() {
                if !(c.is_alphanumeric() || c == '_' || c == '％' || c == '￥') { break; }
                j += c.len_utf8();
            }
            let w = &src[i..j];
            let caps = w.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            let call = caps && src[j..].trim_start().starts_with('(');
            (j, if call { CODE_GREEN } else { CODE_BLACK })
        } else {
            (i + ch.len_utf8(), CODE_BLACK)
        };
        if col != cur {
            job.append(&src[from..i], 0.0, fmt(cur));
            from = i;
            cur = col;
        }
        i = next;
    }
    job.append(&src[from..], 0.0, fmt(cur));
    job
}

/// The table New starts with: four empty rows, like the Tongdaxin editor.
fn blank_rows() -> Vec<ParamRow> { (0..4).map(|_| ParamRow::default()).collect() }

/// Opens the editor on `file`; a built-in indicator has none, so it starts empty.
pub fn open(name: &str, stem: &str, file: Option<&std::path::Path>) {
    UI.with_borrow_mut(|s| {
        let (src, mut err) = match file {
            Some(p) => match std::fs::read_to_string(p) {
                Ok(t) => (t, String::new()),
                Err(e) => (String::new(), format!("{}: {e}", p.display())),
            },
            None => (String::new(), String::new()),
        };
        // the file's parameter table becomes editable rows; four empty rows when it has none
        let params = match crate::tdx::params_src(&src) {
            Ok(v) if !v.is_empty() => v.iter().map(ParamRow::from).collect(),
            Ok(_) => blank_rows(),
            Err(e) => { err = e; blank_rows() }
        };
        let overlay = crate::tdx::overlay_src(&src);
        *s = State { open: true, stem: stem.to_string(), name: name.to_string(), src, overlay, params, err, ..State::default() };
    });
}

/// New: an empty formula written from scratch.
pub fn open_new() { UI.with_borrow_mut(|s| *s = State { open: true, params: blank_rows(), ..State::default() }); }

pub fn is_open() -> bool { UI.with_borrow(|s| s.open) }

/// Screenshot hook (`T1_EDIT=<stem>`): opens the editor on that .tdx file.
pub fn open_file_stem(stem: &str) {
    let file = crate::script::dir().map(|d| d.join(format!("{stem}.tdx")));
    let file = file.as_ref().filter(|p| p.exists());
    let name = file.and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| crate::tdx::Tdx::parse(&s, stem).ok().map(|t| t.name().to_string()))
        .unwrap_or_else(|| stem.to_string());
    open(&name, stem, file.map(|p| p.as_path()));
}

impl State {
    /// The parameter table as the engine reads it. Blank rows are unused; a named row needs three
    /// numbers with min <= default <= max. Names are upper-case, as the formula lexer makes them.
    fn params(&self) -> Result<Vec<crate::tdx::Param>, String> {
        let mut out: Vec<crate::tdx::Param> = Vec::new();
        for (i, r) in self.params.iter().enumerate() {
            let blank = r.name.trim().is_empty() && r.min.trim().is_empty() && r.max.trim().is_empty() && r.def.trim().is_empty();
            if blank { continue; }
            let n = i + 1;
            let name = r.name.trim().to_uppercase();
            if name.is_empty() { return Err(format!("parameter {n}: name is required")); }
            if !crate::tdx::is_param_name(&name) { return Err(format!("parameter {n}: '{name}' is not a name a formula can use")); }
            let num = |what: &str, v: &str| v.trim().parse::<f64>().map_err(|_| format!("parameter {n}: {what} must be a number"));
            let (min, max, def) = (num("min", &r.min)?, num("max", &r.max)?, num("default", &r.def)?);
            if !(min.is_finite() && max.is_finite() && def.is_finite()) { return Err(format!("parameter {n}: values must be finite")); }
            if min > max { return Err(format!("parameter {n} ({name}): min is greater than max")); }
            if def < min || def > max { return Err(format!("parameter {n} ({name}): default is outside min..max")); }
            if out.iter().any(|p| p.name == name) { return Err(format!("parameter {n}: {name} is defined twice")); }
            if out.len() >= crate::tdx::MAX_PARAMS { return Err(format!("more than {} parameters", crate::tdx::MAX_PARAMS)); }
            out.push(crate::tdx::Param { name, min, max, def });
        }
        Ok(out)
    }

    /// The source as it goes into the file: the parameter table and the name header are rewritten so
    /// the manager shows the edited name, and the drawing-method marker follows the choice.
    fn source(&self) -> Result<String, String> {
        let name = self.name.trim();
        let params = self.params()?;
        let mut out: Vec<String> = Vec::new();
        let mut had_head = false;
        for (i, l) in self.src.lines().filter(|l| !crate::tdx::overlay_line(l) && !crate::tdx::param_line(l)).enumerate() {
            if i == 0 && name_head(l).is_some() {
                had_head = true;
                if !name.is_empty() { out.push(format!("{{名称: {name}}}")); }
                continue;
            }
            out.push(l.to_string());
        }
        if !params.is_empty() { out.insert(0, crate::tdx::params_line(&params)); }
        if !name.is_empty() && !had_head { out.insert(0, format!("{{名称: {name}}}")); }
        if self.overlay { out.insert(0, "{主图}".to_string()); }
        Ok(out.join("\n"))
    }

    /// The text to save, or the first problem: a malformed parameter row, then the engine's message
    /// (it names the line).
    fn compile(&self) -> Result<String, String> {
        let src = self.source()?;
        match crate::tdx::Tdx::parse(&src, &file_stem(&self.name)).err() {
            Some(e) => Err(e),
            None => Ok(src),
        }
    }

    /// Empty when the table and the formula are clean, else the first message.
    fn check(&self) -> String { self.compile().err().unwrap_or_default() }

    fn save(&mut self) -> Result<(), String> {
        if self.name.trim().is_empty() { return Err(l("Formula name is required").to_string()); }
        let src = self.compile()?;
        let dir = crate::script::dir().ok_or("no indicators folder")?;
        // a formula being edited keeps its file name; only a new one takes the name's
        let stem = if self.stem.is_empty() { file_stem(&self.name) } else { self.stem.clone() };
        std::fs::write(dir.join(format!("{stem}.tdx")), src).map_err(|e| e.to_string())?;
        crate::script::refresh();
        Ok(())
    }

    /// The parameter tab: a note, the table, and Add (up to `MAX_PARAMS` rows).
    fn params_page(&mut self, ui: &mut Ui, h: f32, w: f32) {
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            egui::Frame::new().fill(bg()).stroke(egui::Stroke::new(1.0, line())).corner_radius(4)
                .inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                ui.set_width((w - 32.0).max(200.0));
                ui.set_height(h);
                // its own scroll state: every ScrollArea in this dialog needs a distinct id_salt, or
                // they share one persisted offset and each rewrites the other's every frame
                egui::ScrollArea::vertical().id_salt("formula-params").auto_shrink([false; 2]).show(ui, |ui| {
                    ui.add_space(4.0);
                    kit::note(ui, l("Blank rows are unused. Parameters belong to this formula only; write a name in the formula to read its value: MA(CLOSE, N1)"), dim());
                    ui.add_space(8.0);
                    self.params_table(ui);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let room = self.params.len() < crate::tdx::MAX_PARAMS;
                        if kit::button(ui, l("Add parameter"), kit::Look::Secondary, kit::H_SM, Some(120.0), room).clicked() {
                            self.params.push(ParamRow::default());
                        }
                        ui.label(RichText::new(format!("{}/{}", self.params.len(), crate::tdx::MAX_PARAMS)).font(prop(11.5)).color(dim()));
                    });
                });
            });
        });
    }

    fn params_table(&mut self, ui: &mut Ui) {
        let mut remove: Option<usize> = None;
        egui::Grid::new("formula-param-table").num_columns(6).spacing([8.0, 6.0]).show(ui, |ui| {
            for head in [l("No."), l("Parameter name"), l("Parameter min"), l("Parameter max"), l("Parameter default")] {
                ui.label(RichText::new(head).font(prop_m(11.5)).color(mu()));
            }
            ui.label("");
            ui.end_row();
            for i in 0..self.params.len() {
                ui.label(RichText::new(format!("{}", i + 1)).font(mono(12.0)).color(dim()));
                let row = &mut self.params[i];
                ui.add(egui::TextEdit::singleline(&mut row.name).id(ui.id().with(("pname", i)))
                    .hint_text("N1").desired_width(210.0).font(mono(12.5)));
                for (j, field) in [&mut row.min, &mut row.max, &mut row.def].into_iter().enumerate() {
                    let r = ui.add(egui::TextEdit::singleline(field).id(ui.id().with(("pval", i, j)))
                        .hint_text("0").desired_width(92.0).font(mono(12.5)));
                    if r.changed() { *field = param_num(field); }
                }
                if kit::button(ui, "×", kit::Look::Ghost, kit::H_SM, Some(24.0), true)
                    .on_hover_text(l("Remove parameter")).clicked() { remove = Some(i); }
                ui.end_row();
            }
        });
        if let Some(i) = remove { self.params.remove(i); }
    }
}

/// 通达信 puts GBK bytes on the clipboard as one code point per byte (`0xB1 0xEA` -> `±è`), so a
/// paste of a Chinese comment arrives as Latin-1 mojibake. Turn the code points back into bytes and
/// decode them as GBK; leave every other paste alone.
fn fix_paste(s: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(s.len());
    for c in s.chars() {
        let v = c as u32;
        if v > 0xFF { return None; }
        bytes.push(v as u8);
    }
    if !bytes.iter().any(|b| *b >= 0x80) { return None; }
    let text = gbk_to_utf8(&bytes)?;
    // a plain Latin-1 text decodes to more Latin-1; only take it when Chinese comes out
    text.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)).then_some(text)
}

#[cfg(windows)]
fn gbk_to_utf8(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::MultiByteToWideChar;
    let (ptr, len) = (bytes.as_ptr(), bytes.len() as i32);
    unsafe {
        let n = MultiByteToWideChar(936, 0, ptr, len, std::ptr::null_mut(), 0);
        if n <= 0 { return None; }
        let mut wide = vec![0u16; n as usize];
        let n = MultiByteToWideChar(936, 0, ptr, len, wide.as_mut_ptr(), n);
        if n <= 0 { return None; }
        wide.truncate(n as usize);
        String::from_utf16(&wide).ok()
    }
}

#[cfg(not(windows))]
fn gbk_to_utf8(_: &[u8]) -> Option<String> { None }

/// What a parameter's number field keeps of typed text: digits, one '.', and a leading '-'.
fn param_num(s: &str) -> String {
    let mut out = String::new();
    let mut dot = false;
    for (i, c) in s.chars().enumerate() {
        match c {
            '0'..='9' => out.push(c),
            '.' if !dot => { dot = true; out.push('.'); }
            '-' if i == 0 => out.push('-'),
            _ => {}
        }
    }
    out
}

/// The file stem for a formula name: path separators and Windows-reserved characters become `_`.
fn file_stem(name: &str) -> String {
    let s: String = name.trim().chars().take(40)
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let s = s.trim_matches([' ', '.']).to_string();
    if s.is_empty() { "formula".into() } else { s }
}

/// The value of a `{名称: ...}` / `{name: ...}` leading comment, if `line` is one.
fn name_head(line: &str) -> Option<&str> {
    let head = line.trim().strip_prefix('{')?.strip_suffix('}')?;
    let (k, v) = head.split_once([':', '：'])?;
    (k.trim().contains("名称") || k.trim().eq_ignore_ascii_case("name")).then_some(v)
}

pub fn show(ctx: &egui::Context) {
    UI.with_borrow_mut(|s| {
        if !s.open { return; }
        // 通达信 puts its GBK formula bytes on the clipboard one code point per byte, so a Chinese
        // comment pastes as mojibake; repair it before the text field reads the paste event
        ctx.input_mut(|i| {
            for e in &mut i.events {
                if let egui::Event::Paste(text) = e {
                    if let Some(fixed) = fix_paste(text) { *text = fixed; }
                }
            }
        });
        let frame = egui::Frame::new().fill(panel()).corner_radius(6).stroke(egui::Stroke::new(1.0, line())).inner_margin(0)
            .shadow(egui::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(if light() { 50 } else { 150 }) });
        let mut ok = false;
        let mut cancel = false;
        let id = egui::Id::new("formula-editor");
        let screen = ctx.content_rect();
        let margin = 8.0;
        let maximized = s.maximized;
        let (w, h, pos) = if maximized {
            (screen.width() - 2.0 * margin, screen.height() - 2.0 * margin, screen.left_top() + vec2(margin, margin))
        } else {
            let p = s.pos.unwrap_or_else(|| screen.center() - vec2(860.0 / 2.0, 620.0 / 2.0));
            let p = pos2(p.x.clamp(screen.left() - 860.0 + 120.0, screen.right() - 120.0),
                p.y.clamp(screen.top(), (screen.bottom() - 40.0).max(screen.top())));
            (860.0, 620.0, p)
        };
        let area = egui::Area::new(id)
            .kind(egui::UiKind::Modal)
            .sense(Sense::hover())
            .order(egui::Order::Foreground)
            .interactable(true)
            .fixed_pos(pos);
        egui::Modal::new(id).area(area).frame(frame).show(ctx, |ui| {
            ui.set_width(w);
            ui.set_height(h);
            // title: drag to move, double-click (or the button) to maximize
            let (hr, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
            let btn_r = egui::Rect::from_min_size(pos2(hr.right() - 42.0, hr.top()), vec2(42.0, 40.0));
            let drag_r = egui::Rect::from_min_size(hr.left_top(), vec2((w - 42.0).max(0.0), 40.0));
            let btn = ui.interact(btn_r, id.with("formula-editor-max"), Sense::click());
            let bar = ui.interact(drag_r, id.with("formula-editor-drag"), Sense::click_and_drag());
            if btn.clicked() { s.maximized = !s.maximized; }
            if bar.double_clicked() { s.maximized = !s.maximized; }
            if bar.dragged() && !s.maximized { s.pos = Some(pos + bar.drag_delta()); }
            if bar.hovered() || bar.dragged() { ui.ctx().set_cursor_icon(egui::CursorIcon::Grab); }
            ui.painter().hline(hr.x_range(), hr.bottom() - 0.5, egui::Stroke::new(1.0, line()));
            ui.painter().text(pos2(hr.left() + 16.0, hr.center().y), Align2::LEFT_CENTER,
                l("Indicator formula editor"), prop_s(15.0), fg_strong());
            if btn.hovered() { ui.painter().rect_filled(btn_r, 0, hl()); }
            let (c, st) = (btn_r.center(), egui::Stroke::new(1.0, fg()));
            if maximized {
                let p = ui.painter();
                p.rect_stroke(egui::Rect::from_min_size(c + vec2(-5.0, -2.0), vec2(7.0, 7.0)), 0, st, egui::StrokeKind::Inside);
                p.line_segment([c + vec2(-2.0, -2.0), c + vec2(-2.0, -5.0)], st);
                p.line_segment([c + vec2(-2.0, -5.0), c + vec2(5.0, -5.0)], st);
                p.line_segment([c + vec2(5.0, -5.0), c + vec2(5.0, 2.0)], st);
                p.line_segment([c + vec2(5.0, 2.0), c + vec2(2.0, 2.0)], st);
            } else {
                ui.painter().rect_stroke(egui::Rect::from_center_size(c, vec2(10.0, 10.0)), 0, st, egui::StrokeKind::Inside);
            }
            // name, drawing method, OK / Cancel
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(l("Formula name")).font(prop_m(12.0)).color(mu()));
                ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(230.0).font(prop(12.5)));
                ui.add_space(18.0);
                ui.label(RichText::new(l("Drawing method")).font(prop_m(12.0)).color(mu()));
                let seg = |ui: &mut Ui, text: &str, on: bool| {
                    kit::button(ui, text, if on { kit::Look::Fill(accent()) } else { kit::Look::Secondary }, kit::H_SM, Some(58.0), true)
                };
                if seg(ui, l("Main chart"), s.overlay).clicked() { s.overlay = true; }
                if seg(ui, l("Sub-chart"), !s.overlay).clicked() { s.overlay = false; }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(16.0);
                    if kit::button(ui, l("Cancel"), kit::Look::Secondary, kit::H_SM, Some(64.0), true).clicked() { cancel = true; }
                    if kit::button(ui, l("Confirm"), kit::Look::Fill(accent()), kit::H_SM, Some(64.0), true).clicked() { ok = true; }
                });
            });
            // tabs: the parameter table, the formula
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                if kit::tab(ui, l("Parameters"), s.tab == Tab::Params).clicked() { s.tab = Tab::Params; }
                if kit::tab(ui, l("Formula"), s.tab == Tab::Formula).clicked() { s.tab = Tab::Formula; }
            });
            ui.add_space(2.0);
            let pane_h = (ui.available_height() - 136.0).max(120.0);
            match s.tab {
                Tab::Params => s.params_page(ui, pane_h, w),
                Tab::Formula => {
                    let fs = s.fs();
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        ui.label(RichText::new(l("Line numbers")).font(prop_m(12.0)).color(mu()));
                        kit::switch(ui, &mut s.show_lines);
                        ui.add_space(12.0);
                        ui.label(RichText::new(l("Font size")).font(prop_m(12.0)).color(mu()));
                        if kit::button(ui, "-", kit::Look::Secondary, kit::H_SM, Some(22.0), true).clicked() {
                            s.font_size = (fs - 1.0).max(10.0);
                        }
                        ui.label(RichText::new(format!("{fs:.0}")).font(mono(12.0)).color(fg_strong()));
                        if kit::button(ui, "+", kit::Look::Secondary, kit::H_SM, Some(22.0), true).clicked() {
                            s.font_size = (fs + 1.0).min(28.0);
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        // white code area with Tongdaxin colours: built-in functions green, the
                        // formula's own names black, `{comments}` grey
                        egui::Frame::new().fill(Color32::WHITE).stroke(egui::Stroke::new(1.0, line())).corner_radius(4)
                            .inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                            ui.set_width((w - 32.0).max(200.0));
                            ui.set_height(pane_h - 12.0);
                            // the source scrolls inside the pane: a long pasted formula used to grow the
                            // text edit and push the whole dialog off the screen. A bar that stays
                            // visible at rest (thin, not the theme's fade-out floating bar) is the only
                            // hint that there is more code below the pane, and the id_salt keeps the
                            // offset from being reset by the parameter and error scroll areas.
                            // 10 px bar at rest (thin grows from 2 px to 10 px only while hovered),
                            // with its own gutter so it never covers the code
                            ui.spacing_mut().scroll = egui::style::ScrollStyle {
                                floating_width: 10.0,
                                floating_allocated_width: 10.0,
                                ..egui::style::ScrollStyle::thin()
                            };
                            // the dark theme's white-on-dark values do not carry over to a white box
                            let v = ui.visuals_mut();
                            v.extreme_bg_color = Color32::WHITE;
                            v.text_cursor.stroke.color = Color32::from_rgb(0x20, 0x20, 0x20);
                            v.selection.bg_fill = Color32::from_rgb(0xbb, 0xd8, 0xff);
                            v.selection.stroke = egui::Stroke::new(1.0, Color32::from_rgb(0x20, 0x20, 0x20));
                            // egui paints the scroll handle from widgets.<state>.bg_fill; the dark
                            // theme's inactive fill is a near-transparent veil, so the bar vanished
                            // on the white pane until clicked. Fixed grey keeps it visible at rest.
                            v.widgets.inactive.bg_fill = Color32::from_rgb(0xa8, 0xa8, 0xa8);
                            v.widgets.hovered.bg_fill = Color32::from_rgb(0x88, 0x88, 0x88);
                            v.widgets.active.bg_fill = Color32::from_rgb(0x60, 0x60, 0x60);
                            let mut lay = |ui: &Ui, b: &dyn egui::TextBuffer, wrap: f32| {
                                let mut j = code_job(b.as_str(), fs);
                                j.wrap.max_width = wrap;
                                ui.ctx().fonts_mut(|f| f.layout_job(j))
                            };
                            egui::ScrollArea::vertical().id_salt("formula-source")
                                .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                                .auto_shrink([false; 2]).show(ui, |ui| {
                                    let rows = ((pane_h - 24.0) / (fs * 1.3)).max(4.0) as usize;
                                    if s.show_lines {
                                        ui.horizontal_top(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            // gutter: one number per source line, matching the editor's line height
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 0.0;
                                                let n = s.src.lines().count().max(1) + if s.src.ends_with('\n') { 1 } else { 0 };
                                                for i in 1..=n {
                                                    ui.label(RichText::new(format!("{i:>4}")).font(mono(fs)).color(CODE_GREY));
                                                }
                                            });
                                            ui.add(egui::TextEdit::multiline(&mut s.src).code_editor().font(mono(fs))
                                                .desired_width((w - 100.0).max(160.0)).desired_rows(rows).layouter(&mut lay));
                                        });
                                    } else {
                                        ui.add(egui::TextEdit::multiline(&mut s.src).code_editor().font(mono(fs))
                                            .desired_width((w - 60.0).max(160.0)).desired_rows(rows).layouter(&mut lay));
                                    }
                                });
                        });
                    });
                }
            }
            // errors: the bottom pane only, as in Tongdaxin
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(l("Errors")).font(prop_m(12.0)).color(if s.err.is_empty() { mu() } else { dn() }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(16.0);
                    if kit::button(ui, l("Test formula"), kit::Look::Secondary, kit::H_SM, Some(90.0), true).clicked() {
                        let e = s.check();
                        s.err = e;
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                egui::Frame::new().fill(bg()).stroke(egui::Stroke::new(1.0, line())).corner_radius(4)
                    .inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                    ui.set_width((w - 32.0).max(200.0));
                    egui::ScrollArea::vertical().id_salt("formula-errors").max_height(96.0).auto_shrink([false, true]).show(ui, |ui| {
                        if s.err.is_empty() {
                            ui.label(RichText::new(l("No errors")).font(mono(12.0)).color(dim()));
                        } else {
                            ui.label(RichText::new(&s.err).font(mono(12.0)).color(dn()));
                        }
                    });
                });
            });
        });
        if cancel { s.open = false; s.err.clear(); }
        if ok {
            match s.save() {
                Ok(()) => { s.open = false; s.err.clear(); }
                Err(e) => s.err = e,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(src: &str) -> State { State { open: true, name: "TEST".into(), src: src.into(), ..State::default() } }

    fn row(name: &str, min: &str, max: &str, def: &str) -> ParamRow {
        ParamRow { name: name.into(), min: min.into(), max: max.into(), def: def.into() }
    }

    #[test]
    fn the_code_box_colours_functions_variables_and_comments() {
        let src = "{注释} 大盘:=EMA(C,5); MA5:MA(C,5);";
        let j = code_job(src, 13.0);
        let color_at = |needle: &str| {
            let at = src.find(needle).unwrap();
            j.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).map(|s| s.format.color)
        };
        assert_eq!(color_at("{注释}"), Some(CODE_GREY), "a comment is grey");
        assert_eq!(color_at("EMA"), Some(CODE_GREEN), "a built-in call is green");
        assert_eq!(color_at("大盘"), Some(CODE_BLACK), "a user variable is black");
        assert_eq!(color_at("MA5"), Some(CODE_BLACK), "a name with a digit is the user's");
    }

    #[test]
    fn a_syntax_error_keeps_the_editor_open() {
        let e = st("A:MA(CLOSE;").check();
        assert!(e.contains("line"), "the message names the line: {e}");
    }

    // the GBK clipboard repair is Windows-only (`gbk_to_utf8` is a no-op elsewhere): on Linux and
    // macOS the test would assert a repair the platform does not do
    #[cfg(windows)]
    #[test]
    fn a_gbk_paste_is_repaired() {
        // 通达信 clips "标准" (GBK B1 EA D7 BC) as the code points ±è×¼
        let s: String = [0xB1u8, 0xEA, 0xD7, 0xBC].iter().map(|b| *b as char).collect();
        assert_eq!(fix_paste(&s).as_deref(), Some("标准"));
        // ordinary pastes are left alone
        assert!(fix_paste("MA(CLOSE,5)").is_none());
        assert!(fix_paste("中文注释").is_none());
        assert!(fix_paste("café").is_none());
    }

    #[test]
    fn a_clean_formula_passes() {
        assert_eq!(st("A:MA(CLOSE,5);").check(), "");
    }

    #[test]
    fn the_name_header_is_rewritten() {
        assert_eq!(st("A:MA(CLOSE,5);").source().unwrap(), "{名称: TEST}\nA:MA(CLOSE,5);");
        let mut s = st("{名称: OLD}\nA:MA(CLOSE,5);");
        s.name = "NEW".into();
        assert_eq!(s.source().unwrap(), "{名称: NEW}\nA:MA(CLOSE,5);");
    }

    #[test]
    fn the_overlay_marker_follows_the_drawing_method() {
        let mut s = st("{主图}\n{名称: OLD}\nA:MA(CLOSE,5);");
        assert_eq!(s.source().unwrap(), "{名称: TEST}\nA:MA(CLOSE,5);");
        s.overlay = true;
        assert_eq!(s.source().unwrap(), "{主图}\n{名称: TEST}\nA:MA(CLOSE,5);");
    }

    #[test]
    fn file_stems_are_safe() {
        assert_eq!(file_stem("MACD"), "MACD");
        assert_eq!(file_stem("a/b:c"), "a_b_c");
        assert_eq!(file_stem("  . "), "formula");
    }

    #[test]
    fn the_parameter_table_is_written_into_the_header() {
        let mut s = st("A:MA(C,N1);");
        s.params = vec![row("n1", "1", "10", "3")];
        assert_eq!(s.source().unwrap(), "{名称: TEST}\n{参数: N1(1,10,3)}\nA:MA(C,N1);");
        assert_eq!(s.check(), "");
        // a file's own table replaces the old header instead of piling up
        s.src = "{参数: OLD(1,2,1)}\nA:MA(C,N1);".into();
        assert_eq!(s.source().unwrap(), "{名称: TEST}\n{参数: N1(1,10,3)}\nA:MA(C,N1);");
    }

    #[test]
    fn blank_rows_are_unused() {
        let mut s = st("A:C;");
        s.params = blank_rows();
        assert_eq!(s.source().unwrap(), "{名称: TEST}\nA:C;");
        assert_eq!(s.check(), "");
    }

    #[test]
    fn parameter_rows_are_checked() {
        let mut s = st("A:C;");
        s.params = vec![row("N1", "9", "1", "5")];
        assert!(s.check().contains("min is greater than max"), "{}", s.check());
        s.params = vec![row("N1", "1", "10", "20")];
        assert!(s.check().contains("outside min..max"), "{}", s.check());
        s.params = vec![row("N1", "one", "10", "5")];
        assert!(s.check().contains("min must be a number"), "{}", s.check());
        s.params = vec![row("", "1", "10", "5")];
        assert!(s.check().contains("name is required"), "{}", s.check());
        s.params = vec![row("N1", "1", "10", "5"), row("n1", "1", "10", "5")];
        assert!(s.check().contains("defined twice"), "{}", s.check());
        s.params = (0..crate::tdx::MAX_PARAMS + 1).map(|i| row(&format!("N{i}"), "1", "10", "5")).collect();
        assert!(s.check().contains("more than"), "{}", s.check());
    }

    #[test]
    fn number_fields_keep_a_decimal() {
        assert_eq!(param_num("1.5"), "1.5");
        assert_eq!(param_num("12a.3x.4"), "12.34");
        assert_eq!(param_num("-0.5"), "-0.5");
        assert_eq!(param_num("5-"), "5");
    }
}
