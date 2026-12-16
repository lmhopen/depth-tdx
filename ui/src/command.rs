//! Command bar (hotkey, default "/"): one line of words, each switching one thing, applied together
//! on Enter: a coin ("eth", "ethusdt"), a market ("perp", "spot", "margin", "opt"), an interval
//! ("1m" .. "1d"), a trading venue ("bybit"), or a page ("keys", "hotkeys", "settings").
//! Live preview under the line; an unknown word keeps the bar open and is named.
//! Words match loosely (prefix, contains, letters in order, one typo); the word being typed lists
//! what it can mean (coins with price, 24h change and volume), arrows pick, Enter or a click applies.
use super::hotkeys::{self, Act, Binding};
use super::{fmt_px, kit, l, theme::*, top::big};
use crate::engine::Ticker;
use depth::{Exchange, Market};
use eframe::egui::{self, pos2, vec2, Align2, Key, Modifiers, Rect, RichText, Sense};
use pinyin::ToPinyin;

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd { Base(String), Mode(Market), Tf(i64), Venue(Exchange), Settings(u8),
    /// a custom indicator of the indicators folder, by file stem; choosing it shows it on the chart
    Indicator { stem: String, name: String },
    /// an index of the 指数 page (Nasdaq, Hang Seng, ...), by its place there
    Index(usize) }

impl Cmd {
    fn label(&self) -> String {
        match self {
            Cmd::Base(b) => format!("{b}/USDT"),
            Cmd::Mode(m) => format!("{m:?}"),
            Cmd::Tf(tf) => TFS.iter().find(|t| t.1 == *tf).map_or(String::new(), |t| t.0.to_uppercase()),
            Cmd::Venue(e) => match e { Exchange::Okx => "OKX".into(), Exchange::Mexc => "MEXC".into(), _ => format!("{e:?}") },
            Cmd::Settings(n) => l(["General", "Appearance", "Trading", "API Keys", "Hotkeys", "About"][*n as usize]).to_string(),
            Cmd::Indicator { name, .. } => name.clone(),
            Cmd::Index(i) => crate::indices::title(*i).to_string(),
        }
    }
}

/// The pinyin initials of a display name, upper case: `MA总均线` → `MAZJX`. Latin letters and digits are
/// kept as they are, so a mostly-English name stays typeable.
fn initials(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() { out.push(c.to_ascii_uppercase()); }
        else if let Some(p) = c.to_pinyin() { out.extend(p.plain().chars().next().map(|i| i.to_ascii_uppercase())); }
    }
    out
}

/// Custom indicators answering to `w` (upper case): the letters of the name, or the pinyin initials of its
/// Chinese characters (`MA总均线` answers to `MAZJX`, `ZJX` and `MA`). Tier 1 puts them beside coins.
fn indicators(w: &str, list: &[(String, String)]) -> Vec<(u8, u8, f64, Cmd)> {
    list.iter().filter_map(|(stem, name)| {
        let s = score(w, &name.to_uppercase()).into_iter().chain(score(w, &initials(name))).min()?;
        Some((s, 1, 0.0, Cmd::Indicator { stem: stem.clone(), name: name.clone() }))
    }).collect()
}

/// The indicators the command bar can offer, by (stem, display name): the built-in main-chart overlays
/// (`sys:MA`, typed as "ma") and the files of the indicators folder.
fn indicator_list() -> Vec<(String, String)> {
    let scripts = if crate::script::on() { crate::script::list() } else { vec![] };
    // an edited built-in's copy supersedes the built-in of the same name, so "ma" never lists two MAs
    let mut v: Vec<(String, String)> = crate::builtin::MAIN.iter()
        .filter(|b| !scripts.iter().any(|(stem, ..)| stem.eq_ignore_ascii_case(&b.stem())))
        .map(|b| (b.key(), b.name.to_string())).collect();
    v.extend(scripts.into_iter().map(|(stem, name, _)| (stem, name)));
    v
}

/// The chart's intervals (chart.rs TFS).
const TFS: [(&str, i64); 16] = [("1m", 1), ("3m", 3), ("5m", 5), ("15m", 15), ("30m", 30), ("1h", 60), ("2h", 120),
    ("4h", 240), ("6h", 360), ("12h", 720), ("1d", 1440), ("1w", 10080), ("1mo", 43200), ("3mo", 129600),
    ("6mo", 259200), ("1y", 525600)];

/// Every word besides coins, in the order an exact match wins: interval, market, venue, page.
fn keywords() -> Vec<(String, Cmd)> {
    let mut k: Vec<(String, Cmd)> = TFS.iter().map(|t| (t.0.to_uppercase(), Cmd::Tf(t.1))).collect();
    for (w, m) in [("spot", Market::Spot), ("margin", Market::Margin), ("perp", Market::Perp), ("option", Market::Option), ("opt", Market::Option), ("opts", Market::Option),
        ("options", Market::Option), ("perps", Market::Perp), ("swap", Market::Perp), ("futures", Market::Perp)] { k.push((w.to_uppercase(), Cmd::Mode(m))); }
    // trading venues only: the word sets the order panel's venue
    k.extend(depth::trade::TRADABLE.map(|e| (format!("{e:?}").to_uppercase(), Cmd::Venue(e))));
    for (w, n) in [("settings", 0), ("prefs", 0), ("appearance", 1), ("theme", 1), ("trading", 2), ("routing", 2), ("demo", 2), ("keys", 3), ("api", 3), ("hotkeys", 4), ("shortcuts", 4), ("scripts", 5), ("indicators", 5)] {
        k.push((w.to_uppercase(), Cmd::Settings(n)));
    }
    k
}

/// How `w` matches `name` (both upper case): 0 exact, 1 prefix, 2 contains, 3 its letters in order,
/// 4 one typo (a letter wrong, missing, extra or swapped); None = no match.
fn score(w: &str, name: &str) -> Option<u8> {
    let (a, b) = (w.as_bytes(), name.as_bytes());
    if a == b { return Some(0); }
    if b.starts_with(a) { return Some(1); }
    if a.len() < 2 { return None; }
    if name.contains(w) { return Some(2); }
    let mut it = b.iter();
    if a.iter().all(|c| it.any(|n| n == c)) { return Some(3); }
    (a.len() >= 3 && one_typo(a, b)).then_some(4)
}

fn one_typo(a: &[u8], b: &[u8]) -> bool {
    let p = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[p..], &b[p..]);
    !(a.is_empty() && b.is_empty())
        && (a.get(1..) == b.get(1..) || a.get(1..) == Some(b) || Some(a) == b.get(1..)
            || (a.len() >= 2 && b.len() >= 2 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..]))
}

/// Rows listed for the word being typed: enough for a broad search (every MACD formula fits, with
/// the list scrolling past the bar), capped so one stray letter does not paint thousands of rows.
const MAX_ROWS: usize = 200;

/// What one word can mean, best first (at most MAX_ROWS): by `score`, keywords before coins, coins by
/// 24h volume. A keyword needs three letters unless exact, so a stray key never switches the venue,
/// and a venue that is only a partial match follows the coins of its tier ("hyp" is HYPE, not Hyperliquid).
fn candidates_with(word: &str, tickers: &[Ticker], inds: &[(String, String)]) -> Vec<Cmd> {
    let w = word.to_uppercase();
    let coin = w.strip_suffix("/USDT").or(w.strip_suffix("USDT")).filter(|c| !c.is_empty()).unwrap_or(&w);
    let mut c: Vec<(u8, u8, f64, Cmd)> = keywords().into_iter()
        .filter_map(|(k, cmd)| score(&w, &k).filter(|s| *s == 0 || w.len() >= 3).map(|s| (s, if s > 0 && matches!(cmd, Cmd::Venue(_)) { 2 } else { 0 }, 0.0, cmd)))
        .chain(tickers.iter().filter_map(|t| score(coin, &t.base).map(|s| (s, 1, -t.quote_vol, Cmd::Base(t.base.clone())))))
        .chain(crate::indices::matches(coin).into_iter().map(|(s, i)| (s, 1, 0.0, Cmd::Index(i))))
        .chain(indicators(&w, inds))
        .collect();
    c.sort_by(|x, y| (x.0, x.1).cmp(&(y.0, y.1)).then(x.2.total_cmp(&y.2)));
    let mut out: Vec<Cmd> = Vec::with_capacity(MAX_ROWS.min(c.len()));
    for (.., cmd) in c {
        if out.len() == MAX_ROWS { break; }
        if !out.contains(&cmd) { out.push(cmd); }
    }
    out
}

/// Words to commands: each word takes its best candidate, the word being typed (no space after it)
/// its `pick`-th, the row selected under the line. Err names the first word nothing matches.
fn parse_with(text: &str, tickers: &[Ticker], pick: usize, inds: &[(String, String)]) -> Result<Vec<Cmd>, String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let typing = !text.ends_with(char::is_whitespace);
    words.iter().enumerate().map(|(i, w)| {
        let c = candidates_with(w, tickers, inds);
        let k = if typing && i + 1 == words.len() { pick } else { 0 };
        c.get(k).or(c.first()).cloned().ok_or_else(|| w.to_string())
    }).collect()
}

const ROW_H: f32 = 28.0;

/// One candidate row: icon and name; a coin adds its last price, 24h change and 24h volume.
fn row(ui: &mut egui::Ui, c: &Cmd, sel: bool, tickers: &[Ticker]) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let hv = ui.ctx().animate_bool_with_time(resp.id.with("hv"), resp.hovered(), 0.1);
    if sel { ui.painter().rect_filled(r, kit::rad(), hl()); } else if hv > 0.0 { ui.painter().rect_filled(r, kit::rad(), hl().gamma_multiply(0.6 * hv)); }
    let y = r.center().y;
    let ic = Rect::from_center_size(pos2(r.left() + 16.0, y), vec2(18.0, 18.0));
    let name = if sel { fg_strong() } else { fg() };
    match c {
        Cmd::Base(b) => {
            coin_icon(ui, b, ic);
            let p = ui.painter();
            let x = p.text(pos2(r.left() + 34.0, y), Align2::LEFT_CENTER, b, prop_m(12.5), name).right();
            p.text(pos2(x + 1.0, y), Align2::LEFT_CENTER, "/USDT", prop(12.0), dim());
            if let Some(t) = tickers.iter().find(|t| &t.base == b) {
                p.text(pos2(r.left() + 290.0, y), Align2::RIGHT_CENTER, fmt_px(t.last), mono_m(12.5), fg());
                p.text(pos2(r.left() + 370.0, y), Align2::RIGHT_CENTER, format!("{:+.2}%", t.chg_pct), mono_m(12.5), if t.chg_pct >= 0.0 { up() } else { dn() });
                p.text(pos2(r.right() - 8.0, y), Align2::RIGHT_CENTER, big(t.quote_vol), mono(12.0), mu());
            }
        }
        Cmd::Indicator { name: title, .. } => {
            // a small chart glyph, then the indicator's own name (Chinese ones answer to their initials)
            let p = ui.painter();
            p.rect_stroke(ic, 3.0, egui::Stroke::new(1.0, mu()), egui::StrokeKind::Inside);
            p.add(egui::Shape::line(vec![ic.left_center() + vec2(3.0, 1.5), ic.center() + vec2(-1.5, -3.0), ic.center() + vec2(1.5, 0.5), ic.right_center() + vec2(-3.0, -3.0)],
                egui::Stroke::new(1.2, accent())));
            p.text(pos2(r.left() + 34.0, y), Align2::LEFT_CENTER, title, prop_m(12.5), name);
            p.text(pos2(r.right() - 8.0, y), Align2::RIGHT_CENTER, l("Indicators"), prop(11.0), mu());
        }
        Cmd::Index(i) => {
            // a small chart glyph with its name, the index code, and the page it opens
            let p = ui.painter();
            p.rect_stroke(ic, 3.0, egui::Stroke::new(1.0, mu()), egui::StrokeKind::Inside);
            p.add(egui::Shape::line(vec![ic.left_center() + vec2(3.0, 3.0), ic.center() + vec2(1.0, -2.0), ic.center() + vec2(4.0, 1.0), ic.right_center() + vec2(-2.0, -3.0)],
                egui::Stroke::new(1.2, accent())));
            p.text(pos2(r.left() + 34.0, y), Align2::LEFT_CENTER, crate::indices::title(*i), prop_m(12.5), name);
            p.text(pos2(r.left() + 196.0, y), Align2::LEFT_CENTER, crate::indices::code(*i), prop(11.5), mu());
            p.text(pos2(r.right() - 8.0, y), Align2::RIGHT_CENTER, crate::t("mode.indices"), prop(11.0), mu());
        }
        _ => {
            if let Cmd::Venue(e) = c { icon(ui.painter(), *e, ic, false); }
            ui.painter().text(pos2(r.left() + 34.0, y), Align2::LEFT_CENTER, c.label(), prop_m(12.5), name);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Default)]
pub struct CommandBar { pub open: bool, text: String,
    /// selected row, and the text it was chosen for (a new text selects the first row)
    sel: usize, seen: String }

impl CommandBar {
    /// Opens the bar with `text` typed (T1_COMMAND screenshots).
    pub fn open_with(&mut self, text: &str) { self.open = true; self.text = text.to_string(); }

    /// What `text` means, with the bar closed (the T1_COMMAND_APPLY screenshot hook).
    pub fn parse_text(text: &str, tickers: &[Ticker]) -> Result<Vec<Cmd>, String> {
        parse_with(text, tickers, 0, &indicator_list())
    }

    /// The bar while open; the commands once Enter (GO) or a market key is pressed on a line that
    /// parses. A market key finishes the line like Bloomberg's yellow sector keys: `eth` + PERP.
    pub fn show(&mut self, ctx: &egui::Context, tickers: &[Ticker], binds: &[Binding]) -> Option<Vec<Cmd>> {
        if !self.open { return None; }
        let mut out = None;
        let inds = indicator_list();
        let markets: Vec<Binding> = binds.iter().filter(|b| matches!(b.act, Act::Spot | Act::Margin | Act::Perp | Act::Option)).cloned().collect();
        let market = hotkeys::pressed(ctx, &markets).first().map(|a| match a { Act::Spot => Market::Spot, Act::Margin => Market::Margin, Act::Perp => Market::Perp, _ => Market::Option });
        // pinned near the top like a launcher: the line stays put and the rows only grow downwards
        // (a centred modal re-centres as rows come and go, so the line jumped up)
        let id = egui::Id::new("command_bar");
        let top = ctx.content_rect().height() * 0.18;
        let m = egui::Modal::new(id).area(egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, top))).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            // arrows move the row selection, taken before the line sees them
            let (down, up_k) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::ArrowUp)));
            let id = egui::Id::new("command_text");
            let r = ui.add(egui::TextEdit::singleline(&mut self.text).id(id).font(mono_m(15.0)).desired_width(f32::INFINITY)
                .hint_text(RichText::new("eth perp 1h bybit").color(dim())).margin(egui::vec2(10.0, 8.0)));
            r.request_focus();
            let word = if self.text.ends_with(char::is_whitespace) { None } else { self.text.split_whitespace().last() };
            let rows = word.map_or(vec![], |w| candidates_with(w, tickers, &inds));
            if self.text != self.seen { self.seen = self.text.clone(); self.sel = 0; }
            if !rows.is_empty() {
                if down { self.sel = (self.sel + 1).min(rows.len() - 1); }
                if up_k { self.sel = self.sel.saturating_sub(1); }
            }
            let mut clicked = None;
            if !rows.is_empty() {
                // a long list (a search for "macd" runs past forty rows) scrolls inside the bar,
                // with the bar's own height rather than the screen's: the list is capped, not clipped
                let nav = down || up_k;
                let list_h = (ctx.content_rect().height() * 0.55).clamp(120.0, 390.0);
                egui::ScrollArea::vertical().id_salt("cmd-rows").max_height(list_h)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, c) in rows.iter().enumerate() {
                            let r = row(ui, c, i == self.sel, tickers);
                            // arrows reach rows below the fold: keep the selected one in view
                            if nav && i == self.sel { r.scroll_to_me(Some(egui::Align::Center)); }
                            if r.clicked() { clicked = Some(i); }
                        }
                    });
            }
            let parsed = parse_with(&self.text, tickers, clicked.unwrap_or(self.sel), &inds);
            match &parsed {
                Ok(cs) if cs.is_empty() => kit::note(ui, l("A coin, a market (perp, spot, margin, opt), an interval (1m … 1d), a venue, or keys / hotkeys / settings. Enter applies, Escape closes."), mu()),
                Ok(cs) => kit::note(ui, &cs.iter().map(Cmd::label).collect::<Vec<_>>().join("  ·  "), accent()),
                Err(w) => kit::note(ui, &format!("{}: {w}", l("Unknown")), dn()),
            }
            if let (Some(m), Ok(mut cs)) = (market, parsed.clone()) {
                cs.retain(|c| !matches!(c, Cmd::Mode(_)));
                cs.push(Cmd::Mode(m));
                out = Some(cs);
            } else if clicked.is_some() || ui.input(|i| i.key_pressed(Key::Enter)) {
                if let Ok(cs) = parsed { if !cs.is_empty() { out = Some(cs); } }
            }
        });
        if out.is_some() || m.should_close() { self.open = false; self.text.clear(); }
        out
    }
}

/// HELP: every key binding and the command words, in one sheet.
pub fn help(ctx: &egui::Context, open: &mut bool, binds: &[Binding]) {
    if !*open { return; }
    let m = egui::Modal::new(egui::Id::new("help_sheet")).show(ctx, |ui| {
        ui.set_width(560.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        kit::title(ui, l("Keys and commands"));
        kit::note(ui, l("Type a coin and press GO (Enter) or a market key: eth PERP. A line can also carry a market, an interval (1m … 1d), a venue, or keys / hotkeys / settings. Escape closes."), mu());
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            egui::Grid::new("help_grid").num_columns(2).spacing([24.0, 6.0]).striped(false).show(ui, |ui| {
                for b in binds.iter().filter(|b| b.key.is_some()) {
                    ui.label(RichText::new(l(b.act.name())).font(prop(12.5)).color(fg()));
                    ui.label(RichText::new(b.key.as_ref().map_or(String::new(), |c| c.label())).font(mono_m(12.5)).color(accent()));
                    ui.end_row();
                }
            });
        });
    });
    if m.should_close() { *open = false; }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tk(b: &str, v: f64) -> Ticker { Ticker { base: b.into(), last: 1.0, chg_pct: 0.0, quote_vol: v, high: 0.0, low: 0.0, base_vol: 0.0, per: vec![], oi_usd: 0.0, funding_h: None } }
    fn base(b: &str) -> Cmd { Cmd::Base(b.into()) }
    // the command bar's matches without user indicators (the files on disk are not a test's business)
    fn candidates(w: &str, t: &[Ticker]) -> Vec<Cmd> { candidates_with(w, t, &[]) }
    fn parse(text: &str, t: &[Ticker], pick: usize) -> Result<Vec<Cmd>, String> { parse_with(text, t, pick, &[]) }

    #[test]
    fn words_become_commands() {
        let t = vec![tk("BTC", 9.0), tk("ETH", 5.0), tk("1INCH", 1.0)];
        assert_eq!(parse("eth perp 1h bybit", &t, 0), Ok(vec![base("ETH"), Cmd::Mode(Market::Perp), Cmd::Tf(60), Cmd::Venue(Exchange::Bybit)]));
        assert_eq!(parse("ETHUSDT opt", &t, 0), Ok(vec![base("ETH"), Cmd::Mode(Market::Option)]));
        assert_eq!(parse("1inch 1d", &t, 0), Ok(vec![base("1INCH"), Cmd::Tf(1440)]));
        assert_eq!(parse("keys", &t, 0), Ok(vec![Cmd::Settings(3)]));
        assert_eq!(parse("scripts", &t, 0), Ok(vec![Cmd::Settings(5)]));
        assert_eq!(parse("demo", &t, 0), Ok(vec![Cmd::Settings(2)]));
        assert_eq!(parse("eth nope", &t, 0), Err("nope".into()));
        assert_eq!(parse("  ", &t, 0), Ok(vec![]));
        assert_eq!(parse("30m 1mo", &t, 0), Ok(vec![Cmd::Tf(30), Cmd::Tf(43200)]));
        assert_eq!(parse("1y", &t, 0), Ok(vec![Cmd::Tf(525600)]));
        assert_eq!(parse("mexc", &t, 0), Err("mexc".into()));
        // index aliases: "hszs" is the Hang Seng, "nsdk" the Nasdaq
        assert_eq!(parse("hszs", &t, 0), Ok(vec![Cmd::Index(1)]));
        assert_eq!(parse("nsdk 1d", &t, 0), Ok(vec![Cmd::Index(0), Cmd::Tf(1440)]));
    }

    #[test]
    fn loose_matches() {
        let t = vec![tk("SOXL", 2.0), tk("SOL", 9.0), tk("SOLV", 1.0), tk("BTC", 10.0), tk("ETH", 5.0), tk("WETH", 7.0), tk("PERP", 3.0), tk("OP", 4.0)];
        // exact, then prefix by volume, then contains; keywords need three letters unless exact
        assert_eq!(candidates("so", &t), vec![base("SOL"), base("SOXL"), base("SOLV")]);
        assert_eq!(candidates("eth", &t), vec![base("ETH"), base("WETH")]);
        assert_eq!(candidates("sox", &t), vec![base("SOXL"), base("SOL")]);
        assert_eq!(candidates("b", &t), vec![base("BTC")]);
        // letters in order, one typo (wrong, missing, extra, swapped)
        assert_eq!(candidates("sxl", &t)[0], base("SOXL"));
        assert_eq!(candidates("btx", &t)[0], base("BTC"));
        assert_eq!(candidates("bt", &t)[0], base("BTC"));
        assert_eq!(candidates("eht", &t)[0], base("ETH"));
        assert_eq!(candidates("btcc", &t)[0], base("BTC"));
        // keywords: exact beats a same-name coin; a prefix of three letters; a typo
        assert_eq!(candidates("perp", &t)[0], Cmd::Mode(Market::Perp));
        assert_eq!(candidates("op", &t)[0], base("OP"));
        assert_eq!(candidates("byb", &t), vec![Cmd::Venue(Exchange::Bybit)]);
        assert_eq!(candidates("bybt", &t)[0], Cmd::Venue(Exchange::Bybit));
        assert_eq!(candidates("hyper", &t), vec![Cmd::Venue(Exchange::Hyperliquid)]);
        // a partial coin word that prefixes a venue is the coin; the venue follows it, and an exact venue word still wins
        let mut t2 = t.clone();
        t2.extend([tk("HYPE", 6.0), tk("OKX", 1.0)]);
        assert_eq!(candidates("hyp", &t2), vec![base("HYPE"), Cmd::Venue(Exchange::Hyperliquid)]);
        assert_eq!(parse("hyp", &t2, 0), Ok(vec![base("HYPE")]));
        assert_eq!(candidates("hyper", &t2)[0], Cmd::Venue(Exchange::Hyperliquid));
        assert_eq!(candidates("okx", &t2)[0], Cmd::Venue(Exchange::Okx));
        // the word being typed takes the picked row; finished words their best match
        assert_eq!(parse("so", &t, 1), Ok(vec![base("SOXL")]));
        assert_eq!(parse("so ", &t, 1), Ok(vec![base("SOL")]));
        assert_eq!(parse("sox perp", &t, 0), Ok(vec![base("SOXL"), Cmd::Mode(Market::Perp)]));
        assert_eq!(parse("so", &t, 7), Ok(vec![base("SOL")]));
        assert!(!one_typo(b"BTC", b"BTC"));
        assert!(!one_typo(b"BTC", b"ETH"));
    }

    #[test]
    fn indicators_answer_to_names_and_pinyin_initials() {
        assert_eq!(initials("MA总均线"), "MAZJX");
        assert_eq!(initials("VWAP bands"), "VWAPBANDS");
        let inds = vec![("zz".to_string(), "MA总均线".to_string()), ("vw".to_string(), "VWAP bands".to_string())];
        let stems = |r: Vec<Cmd>| r.into_iter().filter_map(|c| match c { Cmd::Indicator { stem, .. } => Some(stem), _ => None }).collect::<Vec<_>>();
        let t = vec![tk("BTC", 9.0)];
        // the Latin part, the initials of the Chinese part, and initials alone
        assert_eq!(stems(candidates_with("MAZJX", &t, &inds)), ["zz"]);
        assert_eq!(stems(candidates_with("mazjx", &t, &inds)), ["zz"]);
        assert_eq!(stems(candidates_with("MA", &t, &inds)), ["zz"]);
        assert_eq!(stems(candidates_with("ZJX", &t, &inds)), ["zz"]);
        assert_eq!(stems(candidates_with("vwap", &t, &inds)), ["vw"]);
        assert!(stems(candidates_with("zzzz", &t, &inds)).is_empty());
        // choosing one parses to the indicator command
        assert_eq!(parse_with("MAZJX", &t, 0, &inds), Ok(vec![Cmd::Indicator { stem: "zz".into(), name: "MA总均线".into() }]));
        // coins at the same rank stay ahead of indicators
        assert_eq!(candidates_with("BTC", &t, &inds)[0], base("BTC"));
    }

    #[test]
    fn a_search_lists_every_matching_indicator() {
        // the built-in library has over forty MACD formulas; the bar used to stop at eight
        let inds: Vec<(String, String)> = (0..45).map(|i| (format!("m{i}"), format!("MACD公式{i}"))).collect();
        let got = candidates_with("macd", &[], &inds);
        assert_eq!(got.len(), 45, "all matching indicators are candidates for the list");
        assert!(got.iter().all(|c| matches!(c, Cmd::Indicator { .. })));
        // the cap still bounds a broad search
        assert_eq!(candidates_with("mac", &[], &inds).len(), 45.min(MAX_ROWS));
    }
}
