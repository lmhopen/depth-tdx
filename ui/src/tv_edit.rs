//! TradingView indicator editor: a built-in replacement for finding the indicators folder and
//! creating `.ts` files by hand. Like the Tongdaxin formula editor it has one name, main/sub-chart
//! choice and a code box; Save writes the file into the indicators folder, reloads the scripts and
//! shows the indicator on the chart. Test compiles the source and runs it over synthetic bars.
use super::{kit, l, theme::*};
use eframe::egui::scroll_area::ScrollBarVisibility;
use eframe::egui::{self, pos2, vec2, Align2, Color32, RichText, Sense, Ui};

/// Starting point for a new indicator: the same shape as the bundled TradingView conversions.
const TEMPLATE: &str = r##"/// <reference path="./depth.d.ts" />
// TradingView-style indicator (TypeScript / JavaScript). Edit and Save: Depth reloads it and shows it.
// Data: d.t d.open d.high d.low d.close d.vol d.buy d.sell d.cvd d.oi d.funding d.basis d.ls ...
// Helpers: ta.sma ta.ema ta.rma ta.stdev ta.highest ta.lowest ta.change ta.cum ta.rsi ta.zscore
// Plot: plot(values, { title, color, style: "line" | "hist" | "dash" | "dot" | "circle" | "cross",
//                     width, nodraw, tag })

const LEN = 20;

export const meta = { name: "My indicator" };

export default function (d: Data): Plot[] {
  return [
    plot(ta.sma(d.close, LEN), { title: "MA", color: "#e6c200", width: 2 }),
  ];
}
"##;

/// Pasted Pine Script is not TypeScript, so the engine answers with an unrelated syntax error
/// ("Missing initializer in const declaration"). Name the real problem instead.
const PINE_ERR: &str = "This is Pine Script. Depth's TradingView indicators are TypeScript/JavaScript: port the logic to ta.sma / ta.ema / ta.rsi / ta.stdev over d.close, d.vol, d.cvd, d.buy, d.sell, d.oi, d.funding, then plot(...).";

/// A Pine script by its own markers: the version comment or a top-level indicator / strategy / study.
fn pine(src: &str) -> bool {
    src.lines().map(str::trim).any(|l| {
        l.starts_with("//@version=") || l.starts_with("indicator(") || l.starts_with("strategy(") || l.starts_with("study(")
    })
}

#[derive(Default)]
struct State {
    open: bool,
    /// file stem of the script being edited; empty for a new indicator
    stem: String,
    /// existing file extension ("ts" / "js"); new indicators use "ts"
    ext: String,
    name: String,
    /// draw over the candles instead of in a sub-pane
    overlay: bool,
    src: String,
    err: String,
    /// success message of the last Test
    info: String,
    font_size: f32,
    show_lines: bool,
    /// indicator just saved: the chart shows it after the dialog closes
    show: Option<String>,
}

impl State {
    fn fs(&self) -> f32 { if self.font_size > 0.0 { self.font_size } else { 13.0 } }
}

thread_local! { static UI: std::cell::RefCell<State> = std::cell::RefCell::new(State::default()); }

const CODE_BLACK: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
const CODE_GREEN: Color32 = Color32::from_rgb(0x0a, 0x8a, 0x3c);
const CODE_GREY: Color32 = Color32::from_rgb(0x8c, 0x8c, 0x8c);
const CODE_STRING: Color32 = Color32::from_rgb(0xa3, 0x15, 0x15);

/// JavaScript/TypeScript colouring for the source: comments grey, string literals dark red,
/// keywords green, everything else black.
fn code_job(src: &str, fs: f32) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    const KEYWORDS: &[&str] = &[
        "export", "default", "const", "let", "var", "function", "return", "if", "else", "for", "while",
        "of", "in", "new", "true", "false", "null", "undefined", "type", "interface", "number", "string",
        "boolean", "void", "import", "from", "class", "extends", "switch", "case", "break", "continue",
        "throw", "try", "catch", "typeof", "instanceof", "as",
    ];
    let fmt = |color: Color32| TextFormat { font_id: mono(fs), color, ..Default::default() };
    let mut job = LayoutJob::default();
    let (mut from, mut cur, mut i) = (0usize, CODE_BLACK, 0usize);
    while i < src.len() {
        let ch = src[i..].chars().next().unwrap();
        let (next, col) = if src[i..].starts_with("//") {
            (src[i..].find('\n').map_or(src.len(), |k| i + k), CODE_GREY)
        } else if src[i..].starts_with("/*") {
            (src[i + 2..].find("*/").map_or(src.len(), |k| i + k + 4), CODE_GREY)
        } else if ch == '"' || ch == '\'' || ch == '`' {
            let mut j = i + ch.len_utf8();
            let mut esc = false;
            for c in src[j..].chars() {
                j += c.len_utf8();
                if esc { esc = false; }
                else if c == '\\' { esc = true; }
                else if c == ch { break; }
            }
            (j, CODE_STRING)
        } else if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let mut j = i;
            for c in src[i..].chars() {
                if !(c.is_ascii_alphanumeric() || c == '_' || c == '$') { break; }
                j += c.len_utf8();
            }
            let w = &src[i..j];
            (j, if KEYWORDS.contains(&w) { CODE_GREEN } else { CODE_BLACK })
        } else if ch.is_ascii_digit() {
            let mut j = i;
            for c in src[i..].chars() {
                if !(c.is_ascii_alphanumeric() || c == '.' || c == '_') { break; }
                j += c.len_utf8();
            }
            (j, CODE_BLACK)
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

/// The `meta` declaration written on Save: the name and main/sub-chart choice live in one line so the
/// rest of the code stays exactly as typed.
fn meta_line(name: &str, overlay: bool) -> String {
    let name = name.replace('\\', "\\\\").replace('"', "\\\"");
    if overlay { format!("export const meta = {{ name: \"{name}\", overlay: true }};") }
    else { format!("export const meta = {{ name: \"{name}\" }};") }
}

/// Replaces the script's `meta` declaration with `line`, or prepends it when there is none. Braces,
/// strings and a trailing semicolon are skipped so a multi-line meta object is replaced as a whole.
fn rewrite_meta(src: &str, line: &str) -> String {
    let bytes = src.as_bytes();
    for key in ["const meta", "let meta", "var meta"] {
        let mut search = 0;
        while let Some(rel) = src[search..].find(key) {
            let at = search + rel;
            let after = at + key.len();
            let boundary = bytes.get(after).is_none_or(|b| !(b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$'));
            let line_start = src[..at].rfind('\n').map_or(0, |p| p + 1);
            let before = src[line_start..at].trim();
            let in_comment = before.starts_with("//") || before.starts_with('*') || before.starts_with("/*");
            if boundary && !in_comment && (before.is_empty() || before == "export") {
                let Some(eq_rel) = src[after..].find('=') else { break };
                let mut j = after + eq_rel + 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() { j += 1; }
                let end = if bytes.get(j) == Some(&b'{') {
                    let (mut depth, mut k, mut quote, mut esc) = (0i32, j, None::<u8>, false);
                    while k < bytes.len() {
                        let b = bytes[k];
                        if let Some(q) = quote {
                            if esc { esc = false; }
                            else if b == b'\\' { esc = true; }
                            else if b == q { quote = None; }
                        } else if b == b'"' || b == b'\'' || b == b'`' { quote = Some(b); }
                        else if b == b'{' { depth += 1; }
                        else if b == b'}' { depth -= 1; if depth == 0 { k += 1; break; } }
                        k += 1;
                    }
                    while k < bytes.len() && matches!(bytes[k], b' ' | b'\t') { k += 1; }
                    if bytes.get(k) == Some(&b';') { k += 1; }
                    k
                } else {
                    let r = src[j..].find(';').map(|r| j + r + 1).or_else(|| src[j..].find('\n').map(|r| j + r));
                    r.unwrap_or(src.len())
                };
                let mut out = String::with_capacity(src.len() + line.len());
                out.push_str(&src[..line_start]);
                out.push_str(line);
                out.push_str(&src[end..]);
                return out;
            }
            search = after;
        }
    }
    format!("{line}\n{src}")
}

/// The file stem for an indicator name: path separators and Windows-reserved characters become `_`.
fn file_stem(name: &str) -> String {
    let s: String = name.trim().chars().take(40)
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let s = s.trim_matches([' ', '.']).to_string();
    if s.is_empty() { "indicator".into() } else { s }
}

/// New: an empty-name indicator opened with the starter template.
pub fn open_new() {
    UI.with_borrow_mut(|s| {
        *s = State { open: true, src: TEMPLATE.to_string(), show_lines: true, ..State::default() };
    });
}

/// Opens an existing `.ts` / `.js` indicator from the indicators folder.
pub fn open_file(path: &std::path::Path) {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("indicator").to_string();
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_else(|| "ts".into());
    let (src, mut err) = match std::fs::read_to_string(path) {
        Ok(t) => (t, String::new()),
        Err(e) => (String::new(), format!("{}: {e}", path.display())),
    };
    let (name, overlay) = match crate::script::probe_meta(&stem, &src) {
        Ok((n, ov)) => (n.unwrap_or_else(|| stem.clone()), ov),
        Err(e) => { if err.is_empty() { err = e; } (stem.clone(), false) }
    };
    UI.with_borrow_mut(|s| {
        *s = State { open: true, stem, ext, name, overlay, src, err, show_lines: true, ..State::default() };
    });
}

/// Screenshot hook (`T1_TVEDIT=<stem>`): opens the editor on that `.ts` / `.js` file.
pub fn open_file_stem(stem: &str) {
    if let Some(d) = crate::script::dir() {
        for ext in ["ts", "js"] {
            let p = d.join(format!("{stem}.{ext}"));
            if p.exists() { open_file(&p); return; }
        }
    }
    open_new();
}

pub fn is_open() -> bool { UI.with_borrow(|s| s.open) }

/// The indicator just saved, consumed by the app so the chart can show it.
pub fn take_show() -> Option<String> { UI.with_borrow_mut(|s| s.show.take()) }

impl State {
    fn stem_for(&self) -> String {
        if self.stem.is_empty() { file_stem(&self.name) } else { self.stem.clone() }
    }

    /// The name-checked source as it goes into the file (meta rewritten with the edited name and
    /// drawing method), or the first problem.
    fn prepared(&self) -> Result<(String, String), String> {
        let name = self.name.trim();
        if name.is_empty() { return Err(l("Indicator name is required").to_string()); }
        let stem = self.stem_for();
        Ok((stem.clone(), rewrite_meta(&self.src, &meta_line(name, self.overlay))))
    }

    /// Syntax + module check through the same TypeScript/QuickJS pipeline the chart uses.
    fn compile(&self) -> Result<(String, String), String> {
        if pine(&self.src) { return Err(l(PINE_ERR).to_string()); }
        let (stem, src) = self.prepared()?;
        crate::script::probe_meta(&stem, &src)?;
        Ok((stem, src))
    }

    fn test(&mut self) {
        self.err.clear();
        self.info.clear();
        match self.compile() {
            Err(e) => self.err = e,
            Ok((stem, src)) => match crate::script::test_source(&stem, &src) {
                Err(e) => self.err = e,
                Ok(titles) => {
                    let mut msg = format!("{} · {} {}", l("Test passed"), titles.len(), l("lines"));
                    if titles.is_empty() { msg.push_str(" ("); msg.push_str(l("No plots returned")); msg.push(')'); }
                    else if titles.iter().any(|t| !t.is_empty()) {
                        msg.push_str(": ");
                        msg.push_str(&titles.iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(", "));
                    }
                    self.info = msg;
                }
            },
        }
    }

    /// Save: write `<stem>.ts` (or the edited `.js`) into the indicators folder, refresh the script
    /// list and hand the stem back so the chart draws it at once.
    fn save(&mut self) -> Result<(), String> {
        let (stem, src) = self.compile()?;
        let dir = crate::script::dir().ok_or_else(|| l("No indicators folder").to_string())?;
        let ext = if self.ext.is_empty() { "ts" } else { self.ext.as_str() };
        let p = dir.join(format!("{stem}.{ext}"));
        std::fs::write(&p, src).map_err(|e| format!("{}: {e}", p.display()))?;
        crate::script::refresh();
        self.show = Some(stem);
        Ok(())
    }
}

pub fn show(ctx: &egui::Context) {
    UI.with_borrow_mut(|s| {
        if !s.open { return; }
        let frame = egui::Frame::new().fill(panel()).corner_radius(6).stroke(egui::Stroke::new(1.0, line())).inner_margin(0)
            .shadow(egui::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(if light() { 50 } else { 150 }) });
        let mut ok = false;
        let mut cancel = false;
        egui::Modal::new(egui::Id::new("tv-editor")).frame(frame).show(ctx, |ui| {
            ui.set_width(860.0);
            ui.set_height(620.0);
            // title
            let (hr, _) = ui.allocate_exact_size(vec2(860.0, 40.0), Sense::hover());
            ui.painter().hline(hr.x_range(), hr.bottom() - 0.5, egui::Stroke::new(1.0, line()));
            ui.painter().text(pos2(hr.left() + 16.0, hr.center().y), Align2::LEFT_CENTER,
                l("TradingView indicator editor"), prop_s(15.0), fg_strong());
            // name, drawing method, Save / Cancel
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(l("Indicator name")).font(prop_m(12.0)).color(mu()));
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
                    if kit::button(ui, l("Save"), kit::Look::Fill(accent()), kit::H_SM, Some(64.0), true).clicked() { ok = true; }
                });
            });
            // short reference for what a script can use
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(l("TradingView hint")).font(prop(11.5)).color(dim()));
            });
            ui.add_space(4.0);
            let pane_h = (ui.available_height() - 136.0).max(120.0);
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
                // white code area with light syntax colours, same look as the Tongdaxin formula editor
                egui::Frame::new().fill(Color32::WHITE).stroke(egui::Stroke::new(1.0, line())).corner_radius(4)
                    .inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                    ui.set_width(828.0);
                    ui.set_height(pane_h - 12.0);
                    ui.spacing_mut().scroll = egui::style::ScrollStyle {
                        floating_width: 10.0,
                        floating_allocated_width: 10.0,
                        ..egui::style::ScrollStyle::thin()
                    };
                    let v = ui.visuals_mut();
                    v.extreme_bg_color = Color32::WHITE;
                    v.text_cursor.stroke.color = Color32::from_rgb(0x20, 0x20, 0x20);
                    v.selection.bg_fill = Color32::from_rgb(0xbb, 0xd8, 0xff);
                    v.selection.stroke = egui::Stroke::new(1.0, Color32::from_rgb(0x20, 0x20, 0x20));
                    v.widgets.inactive.bg_fill = Color32::from_rgb(0xa8, 0xa8, 0xa8);
                    v.widgets.hovered.bg_fill = Color32::from_rgb(0x88, 0x88, 0x88);
                    v.widgets.active.bg_fill = Color32::from_rgb(0x60, 0x60, 0x60);
                    let mut lay = |ui: &Ui, b: &dyn egui::TextBuffer, wrap: f32| {
                        let mut j = code_job(b.as_str(), fs);
                        j.wrap.max_width = wrap;
                        ui.ctx().fonts_mut(|f| f.layout_job(j))
                    };
                    egui::ScrollArea::vertical().id_salt("tv-source")
                        .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                        .auto_shrink([false; 2]).show(ui, |ui| {
                            let rows = ((pane_h - 24.0) / (fs * 1.3)).max(4.0) as usize;
                            if s.show_lines {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        let n = s.src.lines().count().max(1) + if s.src.ends_with('\n') { 1 } else { 0 };
                                        for i in 1..=n {
                                            ui.label(RichText::new(format!("{i:>4}")).font(mono(fs)).color(CODE_GREY));
                                        }
                                    });
                                    ui.add(egui::TextEdit::multiline(&mut s.src).code_editor().font(mono(fs))
                                        .desired_width(760.0).desired_rows(rows).layouter(&mut lay));
                                });
                            } else {
                                ui.add(egui::TextEdit::multiline(&mut s.src).code_editor().font(mono(fs))
                                    .desired_width(800.0).desired_rows(rows).layouter(&mut lay));
                            }
                        });
                });
            });
            // status: Test button and the bottom message pane
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new(l("Errors")).font(prop_m(12.0)).color(if s.err.is_empty() { mu() } else { dn() }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(16.0);
                    if kit::button(ui, l("Test indicator"), kit::Look::Secondary, kit::H_SM, Some(90.0), true).clicked() {
                        s.test();
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                egui::Frame::new().fill(bg()).stroke(egui::Stroke::new(1.0, line())).corner_radius(4)
                    .inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                    ui.set_width(828.0);
                    egui::ScrollArea::vertical().id_salt("tv-errors").max_height(96.0).auto_shrink([false, true]).show(ui, |ui| {
                        if !s.err.is_empty() {
                            ui.label(RichText::new(&s.err).font(mono(12.0)).color(dn()));
                        } else if pine(&s.src) {
                            ui.label(RichText::new(l(PINE_ERR)).font(mono(12.0)).color(dn()));
                        } else if !s.info.is_empty() {
                            ui.label(RichText::new(&s.info).font(mono(12.0)).color(up()));
                        } else {
                            ui.label(RichText::new(l("No errors")).font(mono(12.0)).color(dim()));
                        }
                    });
                });
            });
        });
        if cancel { s.open = false; s.err.clear(); s.info.clear(); }
        if ok {
            match s.save() {
                Ok(()) => { s.open = false; s.err.clear(); s.info.clear(); }
                Err(e) => { s.err = e; s.info.clear(); }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_box_colours_comments_strings_and_keywords() {
        let src = "// note\nexport const x = \"hi\";\nreturn ta.sma(d.close, 20);";
        let j = code_job(src, 13.0);
        let color_at = |needle: &str| {
            let at = src.find(needle).unwrap();
            j.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).map(|s| s.format.color)
        };
        assert_eq!(color_at("// note"), Some(CODE_GREY), "a comment is grey");
        assert_eq!(color_at("\"hi\""), Some(CODE_STRING), "a string is dark red");
        assert_eq!(color_at("export"), Some(CODE_GREEN), "a keyword is green");
        assert_eq!(color_at("ta"), Some(CODE_BLACK), "an identifier is black");
    }

    #[test]
    fn saving_rewrites_the_meta_with_name_and_overlay() {
        let src = "export const meta = { name: \"Old\" };\nexport default (d: Data) => [plot([1])];";
        let out = rewrite_meta(src, &meta_line("新指标", true));
        assert!(out.starts_with("export const meta = { name: \"新指标\", overlay: true };\n"), "{out}");
        assert!(out.contains("export default (d: Data) => [plot([1])];"), "{out}");
        // a script without meta gets one prepended
        let out = rewrite_meta("export default () => [plot([1])];", &meta_line("A", false));
        assert!(out.starts_with("export const meta = { name: \"A\" };\n"), "{out}");
        // a multi-line meta object is replaced as a whole
        let src = "export const meta = {\n  name: \"Old\",\n  overlay: true,\n};\nconst x = 1;";
        let out = rewrite_meta(src, &meta_line("B", false));
        assert_eq!(out, "export const meta = { name: \"B\" };\nconst x = 1;");
        // quotes in the name are escaped
        assert!(meta_line("a\"b", false).contains("a\\\"b"));
    }

    #[test]
    fn the_prepared_source_passes_the_script_engine() {
        let mut s = State { open: true, name: "TV测试".into(), src: TEMPLATE.into(), ..State::default() };
        let (stem, src) = s.prepared().unwrap();
        assert_eq!(stem, "TV测试");
        let (name, overlay) = crate::script::probe_meta(&stem, &src).unwrap();
        assert_eq!(name.as_deref(), Some("TV测试"));
        assert!(!overlay);
        s.overlay = true;
        let (_, src) = s.prepared().unwrap();
        let (_, overlay) = crate::script::probe_meta(&stem, &src).unwrap();
        assert!(overlay);
    }

    #[test]
    fn a_pasted_pine_script_says_what_is_wrong() {
        let src = "// This Pine Script code is subject to the Mozilla Public License 2.0\n//@version=6\n\nindicator(\"Delta and CVD\", overlay = false)\n\nconst string G_FLOW = \"Order flow\"\nplot(close)";
        assert!(pine(src), "a version comment and indicator() are Pine");
        assert!(pine("//@version=5\nstudy(\"x\")"), "a v5 study is Pine too");
        assert!(!pine(TEMPLATE), "the TypeScript template is not Pine");
        let s = State { open: true, name: "Delta and CVD".into(), src: src.into(), ..State::default() };
        assert_eq!(s.compile().unwrap_err(), l(PINE_ERR).to_string(), "the error names Pine, not a JS line");
        let s = State { open: true, name: "TV测试".into(), src: TEMPLATE.into(), ..State::default() };
        assert!(s.compile().is_ok(), "TypeScript still compiles");
    }

    #[test]
    fn empty_names_and_broken_sources_are_refused() {
        let mut s = State { open: true, src: TEMPLATE.into(), ..State::default() };
        assert!(s.compile().unwrap_err().contains("name"), "an empty name is refused");
        s.name = "x".into();
        s.src = "export default function (d: Data) { return [".into();
        assert!(s.compile().is_err(), "a broken source is refused");
    }

    #[test]
    fn file_stems_are_safe() {
        assert_eq!(file_stem("MACD"), "MACD");
        assert_eq!(file_stem("a/b:c"), "a_b_c");
        assert_eq!(file_stem("  . "), "indicator");
    }
}
