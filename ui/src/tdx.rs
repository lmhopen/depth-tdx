//! Tongdaxin (通达信) formula indicators: `.tdx` files in the indicators folder, parsed and evaluated over the
//! chart's bars. The numeric language is the common "分析家 / 麦语法" subset (assignments, expressions, MA / EMA /
//! REF / HHV / CROSS / IF, ...); the drawing statements (DRAWTEXT, DRAWICON, STICKLINE, DRAWBAND, DRAWLINE,
//! POLYLINE, DRAWTEXT_FIX, ...) become `Shape`s the chart paints. Values are whole columns, one per bar, NaN =
//! no value. Cross-period references (`C#WEEK`, `O#MONTH`, `H#QUARTER`, `V#YEAR`, ...) read the value
//! from the bars of that higher period, which is how copied main-chart formulas paint week / month areas.
use std::collections::HashMap;
use std::rc::Rc;
use depth::agg::Bar;
use crate::script::{Out, Plot};

/// A drawing statement's output. Columns have one value per chart bar; a condition is 1.0 (true) or 0.0.
#[derive(Clone)]
pub enum Shape {
    /// STICKLINE(cond, p1, p2, width, empty): a bar from p1 to p2 on the true bars
    Stick { cond: Vec<f64>, p1: Vec<f64>, p2: Vec<f64>, width: f64, empty: bool, color: Option<String> },
    /// DRAWBAND(v1, c1, v2, c2) / FILLRGN(cond, p1, p2): fill between two lines. `color2` is
    /// DRAWBAND's far side (`Some(None)` = DRAWNULL: that side stays unpainted); FILLRGN has none.
    Band { cond: Option<Vec<f64>>, a: Vec<f64>, b: Vec<f64>, color: Option<String>, color2: Option<Option<String>> },
    /// DRAWTEXT(cond, price, text)
    Text { cond: Vec<f64>, at: Vec<f64>, text: String, color: Option<String> },
    /// DRAWNUMBER(cond, price, number): the value formatted per bar
    Number { cond: Vec<f64>, at: Vec<f64>, vals: Vec<f64>, color: Option<String> },
    /// DRAWICON(cond, price, icon): a small glyph at the price
    Icon { cond: Vec<f64>, at: Vec<f64>, icon: i32, color: Option<String> },
    /// DRAWLINE(c1, p1, c2, p2, expand): a segment between the last true c1 and the next true c2
    Segment { c1: Vec<f64>, p1: Vec<f64>, c2: Vec<f64>, p2: Vec<f64>, expand: bool, color: Option<String> },
    /// POLYLINE(cond, price): connect the true bars
    Polyline { cond: Vec<f64>, at: Vec<f64>, color: Option<String> },
    /// DRAWGBK(cond, c1, c2, ...) / DRAWGBK_DIV(cond, c1, c2, ...): the formula's own background over the
    /// visible area, a gradient from `top` to `bottom` (`across` = left to right, else top to bottom);
    /// DRAWGBK's 4th argument asks for across when it is not 0, its 5th splits it into that many segments.
    Backdrop { cond: Vec<f64>, top: Option<String>, bottom: Option<String>, across: bool, div: f64 },
    /// DRAWSL(cond, price, slope, len, direct): a sloped line starting at the triggering bar
    Slope { cond: Vec<f64>, price: Vec<f64>, slope: Vec<f64>, len: Vec<f64>, direct: Vec<f64>, color: Option<String>, width: f64 },
    /// DRAWTEXT_FIX(cond, x, y, type, text): text at a fraction of the pane (x right, y down)
    FixedText { cond: Vec<f64>, x: f64, y: f64, align: u8, text: String, color: Option<String> },
    /// DRAWNUMBER_FIX(cond, x, y, type, number)
    FixedNumber { cond: Vec<f64>, x: f64, y: f64, align: u8, vals: Vec<f64>, color: Option<String> },
    /// DRAWRECTREL(l, t, r, b, color): a filled rectangle in per-mille of the pane
    RectRel { x0: f64, y0: f64, x1: f64, y1: f64, color: Option<String> },
}

/// A drawing statement together with its place in the formula. Tongdaxin paints in statement order, so a
/// STICKLINE written above a line ends up behind it; the chart needs `order` to paint the same way.
#[derive(Clone)]
pub struct Painted { pub order: usize, pub shape: Shape }

/// A parameter of a Tongdaxin formula: a named number the formula reads by name (`MA(CLOSE, N1)`).
/// The editor shows them as a table (name, min, max, default); a formula may have none, and each
/// formula has its own. Stored in one leading comment, `{参数: N1(1,100,5); N2(0.1,2.5,1.5)}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub min: f64,
    pub max: f64,
    /// the value the chart draws with until the parameter is tuned
    pub def: f64,
}

/// Parameters a formula may define (Tongdaxin's table has four pages of four).
pub const MAX_PARAMS: usize = 16;

pub struct Tdx { name: String, overlay: bool, params: Vec<Param>, stmts: Vec<Stmt> }

#[derive(Clone)]
enum Stmt {
    Assign(String, Expr),
    Plot { name: String, e: Expr, color: Option<String>, hist: bool, nodraw: bool, style: crate::script::LineStyle, linethick: f64 },
    /// A drawing statement. `名称:STICKLINE(...)` also leaves the name bound (to a gap, as before), so a
    /// later `DRAWTEXT(名称, ...)` in the same formula keeps running instead of failing on an unknown name.
    Draw(String, Draw),
}

#[derive(Clone)]
enum Draw {
    Text { cond: Expr, at: Expr, text: Expr, color: Option<String> },
    Number { cond: Expr, at: Expr, num: Expr, color: Option<String> },
    Icon { cond: Expr, at: Expr, icon: Expr, color: Option<String> },
    Stick { cond: Expr, p1: Expr, p2: Expr, width: Expr, empty: Expr, color: Option<String> },
    Band { a: Expr, ca: Expr, b: Expr, cb: Expr },
    Fill { cond: Expr, a: Expr, b: Expr, color: Option<String> },
    Line { c1: Expr, p1: Expr, c2: Expr, p2: Expr, expand: Expr, color: Option<String> },
    Polyline { cond: Expr, at: Expr, color: Option<String> },
    Slope { cond: Expr, price: Expr, slope: Expr, len: Expr, direct: Expr, color: Option<String>, width: f64 },
    FixedText { cond: Expr, x: Expr, y: Expr, align: Expr, text: Expr, color: Option<String> },
    FixedNumber { cond: Expr, x: Expr, y: Expr, align: Expr, num: Expr, color: Option<String> },
    RectRel { x0: Expr, y0: Expr, x1: Expr, y1: Expr, color: Option<Expr> },
    /// DRAWGBK / DRAWGBK_DIV: the background colours are expressions (`RGB(33,47,58)`), resolved when run
    Backdrop { cond: Expr, top: Expr, bottom: Expr, across: Expr, div: Expr },
    /// parsed for compatibility, not painted (custom candles)
    Ignore,
}

#[derive(Clone)]
struct Expr { line: usize, k: EK }

#[derive(Clone)]
enum EK {
    Num(f64),
    Str(String),
    Var(String),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(String, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    /// `C#WEEK`: the value of the inner expression on the bars of a higher period
    Period(Box<Expr>, Period),
}

/// A higher period for a cross-period reference (通达信 `#WEEK` / `#MONTH` / `#SEASON` / `#YEAR`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Period { Day, Week, Month, Quarter, Year }

impl Period {
    fn parse(s: &str) -> Option<Period> {
        Some(match s {
            "DAY" => Period::Day,
            "WEEK" => Period::Week,
            "MONTH" => Period::Month,
            "QUARTER" | "SEASON" => Period::Quarter,
            "YEAR" => Period::Year,
            _ => return None,
        })
    }

    /// The higher-period bar a bar at `t` (ms, UTC) belongs to: equal keys are one such bar.
    fn key(self, t: i64) -> i64 {
        let d = t.div_euclid(86_400_000);
        let (y, m, _) = civil_from_days(d);
        let (y, m) = (y, m as i64);
        match self {
            Period::Day => d,
            // 1970-01-01 was a Thursday, so a week runs from the Monday at a multiple of 7 days
            Period::Week => d - (d + 3).rem_euclid(7),
            Period::Month => y * 12 + m - 1,
            Period::Quarter => y * 4 + (m - 1) / 3,
            Period::Year => y,
        }
    }
}

#[derive(Clone, Copy)]
enum Val { Num(f64), Ser(u32) }

impl Tdx {
    /// Parses a formula. `stem` is the file name, used when the source has no `{名称: ...}` header.
    pub fn parse(src: &str, stem: &str) -> Result<Tdx, String> {
        let params = params_src(src)?;
        let toks = lex(src)?;
        let mut p = Parser { t: toks, i: 0 };
        let stmts = p.program()?;
        if stmts.is_empty() { return Err("empty formula".into()); }
        Ok(Tdx { name: meta_name(src).unwrap_or_else(|| stem.to_string()), overlay: overlay_src(src), params, stmts })
    }

    pub fn name(&self) -> &str { &self.name }
    pub fn overlay(&self) -> bool { self.overlay }
    /// The formula's parameter table, in file order.
    pub fn param_list(&self) -> &[Param] { &self.params }

    pub fn run(&self, bars: &[Bar]) -> Out { self.run_with(bars, &Default::default()) }

    /// `run` with tuned parameter values (name -> value); a name not in `values` keeps its default.
    pub fn run_with(&self, bars: &[Bar], values: &std::collections::BTreeMap<String, f64>) -> Out {
        // parameters are constants the formula reads by name, before any assignment
        let params: Vec<(String, f64)> = self.params.iter()
            .map(|p| (p.name.clone(), values.get(&p.name).copied().unwrap_or(p.def))).collect();
        let vars = params.iter().map(|(n, v)| (n.clone(), Val::Num(*v))).collect();
        let mut ev = Ev { bars, n: bars.len(), params, vars, arena: vec![], shapes: vec![], at: 0 };
        match ev.exec(&self.stmts) {
            Ok(plots) => Out { name: self.name.clone(), plots, shapes: ev.shapes, overlay: self.overlay, err: None },
            Err(e) => Out { name: self.name.clone(), plots: vec![], shapes: vec![], overlay: self.overlay, err: Some(e) },
        }
    }
}

/// The display name from a `{名称: ...}` / `{指标名称: ...}` leading comment, if it is short enough to be a
/// title. Overlay markers (`{主图}`) are skipped: the manager prepends one, and it must not become the name.
fn meta_name(src: &str) -> Option<String> {
    let mut rest = src.trim_start();
    while let Some(body) = rest.strip_prefix('{') {
        let end = body.find('}')?;
        let head = body.get(..end)?.trim();
        // parameter and drawing-method comments come before or after the name: neither is a title
        if !is_overlay_word(head) && !is_param_head(head) {
            let name = head.split_once([':', '：']).map(|(k, v)| if k.contains("名称") || k.eq_ignore_ascii_case("name") { v } else { head }).unwrap_or(head);
            let name = name.trim();
            if !name.is_empty() && name.chars().count() <= 40 && !name.contains('\n') { return Some(name.to_string()); }
        }
        rest = body.get(end + 1..)?.trim_start();
    }
    None
}

fn is_overlay_word(s: &str) -> bool {
    s.eq_ignore_ascii_case("主图") || s.eq_ignore_ascii_case("overlay") || s.eq_ignore_ascii_case("主图叠加")
}

/// True when a whole source line is an overlay marker (`{主图}`, `{overlay}`, ...), so `set_overlay` can drop it.
pub fn overlay_line(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('{') && t.ends_with('}') && is_overlay_word(t[1..t.len() - 1].trim())
}

/// `{主图}` or `{OVERLAY}` in a comment: draw this indicator over the candles instead of in its own pane.
pub fn overlay_src(src: &str) -> bool {
    let mut s = src;
    while let Some(a) = s.find('{') {
        let Some(b) = s[a..].find('}') else { break };
        if is_overlay_word(s[a + 1..a + b].trim()) { return true; }
        s = &s[a + b + 1..];
    }
    false
}

/// True when a whole source line is a parameter comment (`{参数: ...}`), so the editor can rewrite it.
pub fn param_line(line: &str) -> bool {
    let t = line.trim();
    t.len() > 2 && t.starts_with('{') && t.ends_with('}') && is_param_head(&t[1..t.len() - 1])
}

/// The parameters a formula defines, in table order (empty when it has none).
pub fn params_src(src: &str) -> Result<Vec<Param>, String> {
    match param_head(src) {
        Some(body) => parse_params(body),
        None => Ok(vec![]),
    }
}

/// The parameter table as it is written into the file: `{参数: N1(1,100,5); N2(0.1,2.5,1.5)}`.
pub fn params_line(params: &[Param]) -> String {
    let one = |p: &Param| format!("{}({},{},{})", p.name, p.min, p.max, p.def);
    format!("{{参数: {}}}", params.iter().map(one).collect::<Vec<_>>().join("; "))
}

/// The body of the first parameter comment in `src`, if it has one.
fn param_head(src: &str) -> Option<&str> {
    let mut s = src;
    while let Some(a) = s.find('{') {
        let b = s[a..].find('}')?;
        let head = s[a + 1..a + b].trim();
        if is_param_head(head) {
            return head.split_once([':', '：']).map(|(_, v)| v.trim());
        }
        s = &s[a + b + 1..];
    }
    None
}

/// `参数: ...` / `PARAM: ...` / `PARAMS: ...` in a comment.
fn is_param_head(head: &str) -> bool {
    head.split_once([':', '：']).is_some_and(|(k, _)| {
        let k = k.trim();
        k == "参数" || k.eq_ignore_ascii_case("param") || k.eq_ignore_ascii_case("params")
    })
}

/// Entries are `NAME(min,max,default)` separated by `;`; each value may be a decimal.
fn parse_params(body: &str) -> Result<Vec<Param>, String> {
    let mut out: Vec<Param> = Vec::new();
    for (i, entry) in body.split([';', '；']).map(str::trim).filter(|e| !e.is_empty()).enumerate() {
        let n = i + 1;
        if out.len() >= MAX_PARAMS { return Err(format!("more than {MAX_PARAMS} parameters")); }
        // `{参数：N=3}` and prose lists are descriptions, not a parameter table: nothing to read
        let Some((name, args)) = entry.split_once('(') else { continue };
        let args = args.trim().strip_suffix(')').ok_or_else(|| format!("parameter {n}: expected ')'"))?;
        let name = name.trim().to_uppercase();
        if !is_param_name(&name) { return Err(format!("parameter {n}: '{name}' is not a name a formula can use")); }
        let vals: Vec<f64> = args.split(',').map(|v| v.trim().parse::<f64>()).collect::<Result<_, _>>()
            .map_err(|_| format!("parameter {n}: min, max and default must be numbers"))?;
        if vals.len() != 3 { return Err(format!("parameter {n}: expected min,max,default")); }
        if !vals.iter().all(|v| v.is_finite()) { return Err(format!("parameter {n}: values must be finite")); }
        let p = Param { name, min: vals[0], max: vals[1], def: vals[2] };
        if p.min > p.max { return Err(format!("parameter {}: min is greater than max", p.name)); }
        if p.def < p.min || p.def > p.max { return Err(format!("parameter {}: default is outside min..max", p.name)); }
        if out.iter().any(|q| q.name == p.name) { return Err(format!("parameter {}: defined twice", p.name)); }
        out.push(p);
    }
    Ok(out)
}

/// A parameter name is an identifier of the formula language (the lexer uppercases it).
pub(crate) fn is_param_name(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '∮' || c == '￥') && c.all(|c| c.is_alphanumeric() || c == '_' || c == '%' || c == '％' || c == '∮' || c == '￥')
}

// ---------------------------------------------------------------------- lexer

#[derive(Clone, Debug, PartialEq)]
enum Tok { Num(f64), Ident(String), Str(String), Op(String), LP, RP, Comma, Semi, Colon, Assign, Hash, Eof }

/// Characters Tongdaxin formulas carry inside a name: `【操盘线】`, `超强▲`, `↑短线突击`, `CYC∞`,
/// `换手率：`. They are punctuation to Unicode, but to a copied formula they are part of the label.
const NAME_PUNCT: &str = "【】〖〗〔〕▲▼●◆○★☆↑↓→←∞|！？：";

fn is_name_start(ch: char) -> bool {
    ch.is_alphabetic() || ch.is_numeric() || ch == '_' || ch == '∮' || ch == '￥' || NAME_PUNCT.contains(ch)
}

fn is_name_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '%' || ch == '％' || ch == '∮' || ch == '￥' || NAME_PUNCT.contains(ch)
}

/// A line of Tongdaxin's export header: `公式名称: ...`, `参数1: ...`, `画线方法: 副图`, ...
fn is_header_key(k: &str) -> bool {
    matches!(k, "公式名称" | "公式描述" | "公式类型" | "公式版本" | "画线方法" | "显示小数"
        | "坐标线位置" | "额外Y轴分界" | "参数精灵" | "参数数量" | "用法注释" | "指标类型"
        | "无参数" | "请设置计算参数")
        || k.strip_prefix("参数").is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
}

/// End of the header block that starts just after a `{`, when that `{` opens Tongdaxin's exported
/// header (`{公式名称: ...`). The block ends at its `公式源码:}` line; the exporter sometimes cuts
/// that line off, and then the header ends after the last metadata line it did write — an unclosed
/// header must never swallow the formula that follows it.
fn header_block_end(c: &[char], start: usize) -> Option<usize> {
    let eol = |from: usize| from + c[from..].iter().position(|x| *x == '\n').unwrap_or(c.len() - from);
    let first: String = c[start..eol(start)].iter().collect();
    let key = first.split([':', '：']).next().unwrap_or("").trim();
    if !is_header_key(key) { return None; }
    let line_at = |i: usize| -> String { c[i..eol(i)].iter().collect() };
    let mut i = eol(start).min(c.len());
    // 1. the exporter's own terminator, `公式源码:}` — usage notes may run over many lines
    let mut j = i;
    while j < c.len() {
        if line_at(j).trim().starts_with("公式源码") { return Some((eol(j) + 1).min(c.len())); }
        j = (eol(j) + 1).min(c.len());
    }
    // 2. a header the exporter cut short: it ends at the first line that is not a field of it
    while i < c.len() {
        let e = eol(i);
        let text = line_at(i);
        let t = text.trim();
        let next = (e + 1).min(c.len());
        let k = t.strip_suffix('}').unwrap_or(t).split([':', '：']).next().unwrap_or("").trim();
        let value = t.split_once([':', '：']).map(|(_, v)| v.trim()).unwrap_or("");
        if t.ends_with('}') { return Some(next); }
        let is_field = t.is_empty() || is_header_key(k) || value == "DRAWNULL";
        if !is_field { return Some(i); }
        i = next;
    }
    Some(i)
}

fn lex(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let c: Vec<char> = src.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    let mut line = 1;
    while i < c.len() {
        let ch = c[i];
        if ch == '\n' { line += 1; i += 1; continue; }
        if ch.is_whitespace() { i += 1; continue; }
        // { ... } comment (may span lines), // to the end of the line
        if ch == '{' {
            // the exported header block, which copied files often leave without its `}`
            if let Some(end) = header_block_end(&c, i + 1) {
                line += c[i..end].iter().filter(|x| **x == '\n').count();
                i = end;
                continue;
            }
            let mut j = i + 1;
            while j < c.len() && c[j] != '}' { if c[j] == '\n' { line += 1; } j += 1; }
            // an unclosed `{` near the end of a copied file is a comment to the end, not a failure
            if j >= c.len() { break; }
            i = j + 1;
            continue;
        }
        if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' { i += 1; }
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|x| x.is_ascii_digit())) {
            let s = i;
            while i < c.len() && c[i].is_ascii_digit() { i += 1; }
            if c.get(i) == Some(&'.') {
                i += 1;
                while i < c.len() && c[i].is_ascii_digit() { i += 1; }
            }
            let text: String = c[s..i].iter().collect();
            // copied formulas sometimes carry a second dot (STICKLINE(...,2.1.1,0)): keep the first
            // number and swallow the rest, so the arguments after it keep their place
            while c.get(i) == Some(&'.') {
                i += 1;
                while i < c.len() && c[i].is_ascii_digit() { i += 1; }
            }
            let n = text.parse::<f64>().map_err(|_| format!("bad number {text} (line {line})"))?;
            out.push((Tok::Num(n), line));
            continue;
        }
        if is_name_start(ch) && !(ch == '|' && c.get(i + 1) == Some(&'|')) {
            let s = i;
            // 全角 `％` and `￥` ride in copied names like 换手％ / ￥①; a name is just a label to the chart
            while i < c.len() && is_name_char(c[i]) {
                if c[i] == '|' && c.get(i + 1) == Some(&'|') { break; }
                i += 1;
            }
            out.push((Tok::Ident(c[s..i].iter().collect::<String>().to_uppercase()), line));
            continue;
        }
        if ch == '\'' || ch == '"' {
            let q = ch;
            i += 1;
            let s = i;
            while i < c.len() && c[i] != q { i += 1; }
            if i >= c.len() { return Err(format!("unclosed string (line {line})")); }
            out.push((Tok::Str(c[s..i].iter().collect()), line));
            i += 1;
            continue;
        }
        let two: String = c[i..(i + 2).min(c.len())].iter().collect();
        if [":=", ">=", "<=", "<>", "!=", "==", "&&", "||"].contains(&two.as_str()) {
            out.push((if two == ":=" { Tok::Assign } else { Tok::Op(two) }, line));
            i += 2;
            continue;
        }
        let t = match ch {
            '(' => Tok::LP, ')' => Tok::RP, ',' => Tok::Comma, ';' => Tok::Semi, ':' => Tok::Colon,
            '#' => Tok::Hash,
            '+' | '-' | '*' | '/' | '^' | '>' | '<' | '=' | '!' => Tok::Op(ch.to_string()),
            _ => return Err(format!("unexpected character '{ch}' (line {line})")),
        };
        out.push((t, line));
        i += 1;
    }
    out.push((Tok::Eof, line));
    Ok(out)
}

// ---------------------------------------------------------------------- parser

struct Parser { t: Vec<(Tok, usize)>, i: usize }

impl Parser {
    fn peek(&self) -> &Tok { &self.t[self.i].0 }
    fn line(&self) -> usize { self.t[self.i].1 }
    fn bump(&mut self) -> Tok { let t = self.t[self.i].0.clone(); self.i += 1; t }
    fn eat(&mut self, t: &Tok) -> bool { if self.peek() == t { self.i += 1; true } else { false } }
    fn expect(&mut self, t: &Tok, what: &str) -> Result<(), String> {
        if self.eat(t) { Ok(()) } else { Err(format!("expected {what} (line {})", self.line())) }
    }
    fn is_op(&self, s: &str) -> bool { matches!(self.peek(), Tok::Op(o) if o == s) }
    /// `AND` / `OR` / `NOT` are words, so the lexer makes them identifiers.
    fn is_kw(&self, s: &str) -> bool { matches!(self.peek(), Tok::Ident(o) if o == s) }

    fn program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut out = vec![];
        loop {
            while self.eat(&Tok::Semi) {}
            if *self.peek() == Tok::Eof { break; }
            out.push(self.stmt()?);
        }
        Ok(out)
    }

    fn stmt(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        // `AUTOFILTER;` is a 交易系统 switch, not a value: a copied formula's line is a no-op here
        if self.is_kw("AUTOFILTER")
            && matches!(self.t.get(self.i + 1).map(|x| &x.0), Some(Tok::Semi) | Some(Tok::Eof))
        {
            self.bump();
            self.eat(&Tok::Semi);
            return Ok(Stmt::Draw(String::new(), Draw::Ignore));
        }
        // `名称:=...` / `名称:...` / `名称(单位):...` are named statements; everything else is a bare
        // expression. Tongdaxin allows a bare expression as a plot statement, e.g. `100,COLORWHITE;`
        // draws a horizontal line at 100.
        let named = match self.peek() {
            Tok::Ident(name) => Some(name.clone()),
            _ => None,
        };
        if let Some(name) = named {
            let next = self.t.get(self.i + 1).map(|x| x.0.clone());
            if next == Some(Tok::Assign) {
                self.bump();
                self.bump();
                let e = self.expr()?;
                let _ = self.mods()?;
                self.eat(&Tok::Semi);
                return Ok(Stmt::Assign(name, e));
            }
            if next == Some(Tok::LP) {
                // TDX lets a plotted name carry a parenthesised unit, e.g. `总资金(万):AMOUNT/10000`.
                // The parens only make it a name when they close onto a `:`, otherwise this is a call
                // and the statement is an expression, e.g. `SUM(V*C,0)/SUM(V,0),COLORYELLOW;`.
                let save = self.i;
                self.bump();
                let args = self.args()?;
                if self.peek() == &Tok::Colon {
                    self.bump();
                    let e = self.expr()?;
                    let m = self.mods()?;
                    self.eat(&Tok::Semi);
                    let label = unit_label(&name, &args);
                    return Ok(Stmt::Plot { name: label, e, color: m.color, hist: m.hist, nodraw: m.nodraw, style: m.style, linethick: m.linethick });
                }
                self.i = save;
            }
            if next == Some(Tok::Colon) {
                self.bump();
                self.bump();
                let e = self.expr()?;
                let m = self.mods()?;
                self.eat(&Tok::Semi);
                // `名称:STICKLINE(...)`: Tongdaxin only uses the name as the drawing's label. Read as a
                // plotted line it would be a gap (STICKLINE has no value), so the bars never showed.
                if let Some(d) = paint_of(&e, &m, line)? { return Ok(Stmt::Draw(name, d)); }
                return Ok(Stmt::Plot { name, e, color: m.color, hist: m.hist, nodraw: m.nodraw, style: m.style, linethick: m.linethick });
            }
        }
        let e = self.expr()?;
        let m = self.mods()?;
        // trailing tokens a copied formula leaves behind (`STICKLINE(...)...;` and similar) stop here
        if !matches!(self.peek(), Tok::Semi | Tok::Eof) { self.skip_stmt(); }
        self.eat(&Tok::Semi);
        if let Some(d) = paint_of(&e, &m, line)? { return Ok(Stmt::Draw(String::new(), d)); }
        // a naked condition line is a leftover stock-picking test, not a line to draw
        if is_logical(&e) { return Ok(Stmt::Draw(String::new(), Draw::Ignore)); }
        Ok(Stmt::Plot { name: String::new(), e, color: m.color, hist: m.hist, nodraw: m.nodraw, style: m.style, linethick: m.linethick })
    }

    /// Drop the rest of the current statement: copied formulas carry tails like `STICKLINE(...)*X`
    /// where the drawing is the statement and the arithmetic around it is noise.
    fn skip_stmt(&mut self) {
        let mut depth = 0i32;
        while !matches!(self.peek(), Tok::Eof) {
            match self.peek() {
                Tok::LP => depth += 1,
                Tok::RP => depth -= 1,
                Tok::Semi if depth <= 0 => return,
                _ => {}
            }
            self.bump();
        }
    }

    /// Drawing / line-style modifiers after a plot: COLORRED, COLORSTICK, LINETHICK2, NODRAW, DOTLINE,
    /// POINTDOT / CIRCLEDOT / CROSSDOT, RGB(...).
    fn mods(&mut self) -> Result<Mods, String> {
        use crate::script::LineStyle;
        let mut m = Mods::default();
        loop {
            match self.peek().clone() {
                Tok::Ident(s) => {
                    self.bump();
                    if let Some(c) = named_color(&s) { m.color = Some(c); }
                    else if s == "COLORSTICK" { m.hist = true; }
                    else if s == "NODRAW" { m.nodraw = true; }
                    else if s == "DOTLINE" { m.style = LineStyle::DotLine; }
                    else if s == "POINTDOT" { m.style = LineStyle::PointDot; }
                    else if s == "CIRCLEDOT" { m.style = LineStyle::CircleDot; }
                    else if s == "CROSSDOT" { m.style = LineStyle::CrossDot; }
                    else if let Some(hex) = s.strip_prefix("COLOR") { if let Some(c) = hex_color(hex) { m.color = Some(c); } }
                    else if let Some(hex) = s.strip_prefix("RGBX") { if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) { m.color = Some(format!("#{}", hex.to_lowercase())); } }
                    else if let Some(rest) = s.strip_prefix("LINETHICK") { if let Ok(n) = rest.parse::<f64>() { m.linethick = n; } }
                    if self.peek() == &Tok::LP && s == "RGB" {
                        let args = self.args()?;
                        if let Some(c) = rgb(&args) { m.color = Some(c); }
                    }
                }
                Tok::Comma => { self.bump(); }
                _ => break,
            }
        }
        Ok(m)
    }

    fn args(&mut self) -> Result<Vec<Expr>, String> {
        self.expect(&Tok::LP, "'('")?;
        let mut v = vec![];
        if self.eat(&Tok::RP) { return Ok(v); }
        loop {
            v.push(self.expr()?);
            if self.eat(&Tok::Comma) { continue; }
            self.expect(&Tok::RP, "')'")?;
            return Ok(v);
        }
    }

    fn expr(&mut self) -> Result<Expr, String> { self.or() }

    fn or(&mut self) -> Result<Expr, String> {
        let mut a = self.and()?;
        while self.is_kw("OR") || self.is_op("||") {
            let line = self.line();
            self.bump();
            let b = self.and()?;
            a = Expr { line, k: EK::Bin("OR".into(), Box::new(a), Box::new(b)) };
        }
        Ok(a)
    }

    fn and(&mut self) -> Result<Expr, String> {
        let mut a = self.cmp()?;
        while self.is_kw("AND") || self.is_op("&&") {
            let line = self.line();
            // `X AND ()` is a copied formula whose operand fell out: false, like an empty call
            if self.empty_call() {
                self.i += 3;
                a = Expr { line, k: EK::Bin("AND".into(), Box::new(a), Box::new(Expr { line, k: EK::Num(0.0) })) };
                continue;
            }
            self.bump();
            let b = self.cmp()?;
            a = Expr { line, k: EK::Bin("AND".into(), Box::new(a), Box::new(b)) };
        }
        Ok(a)
    }

    /// `AND()` / `OR()`: a keyword call left with no arguments.
    fn empty_call(&self) -> bool {
        self.t.get(self.i + 1).map(|x| &x.0) == Some(&Tok::LP)
            && self.t.get(self.i + 2).map(|x| &x.0) == Some(&Tok::RP)
    }

    fn cmp(&mut self) -> Result<Expr, String> {
        let mut a = self.add()?;
        loop {
            let op = match self.peek() { Tok::Op(o) if [">", "<", ">=", "<=", "=", "==", "!=", "<>"].contains(&o.as_str()) => o.clone(), _ => break };
            let line = self.line();
            self.bump();
            let b = self.add()?;
            a = Expr { line, k: EK::Bin(op, Box::new(a), Box::new(b)) };
        }
        Ok(a)
    }

    fn add(&mut self) -> Result<Expr, String> {
        let mut a = self.mul()?;
        loop {
            let op = match self.peek() { Tok::Op(o) if o == "+" || o == "-" => o.clone(), _ => break };
            let line = self.line();
            self.bump();
            let b = self.mul()?;
            a = Expr { line, k: EK::Bin(op, Box::new(a), Box::new(b)) };
        }
        Ok(a)
    }

    fn mul(&mut self) -> Result<Expr, String> {
        let mut a = self.unary()?;
        loop {
            let op = match self.peek() { Tok::Op(o) if o == "*" || o == "/" => o.clone(), _ => break };
            let line = self.line();
            self.bump();
            let b = self.unary()?;
            a = Expr { line, k: EK::Bin(op, Box::new(a), Box::new(b)) };
        }
        Ok(a)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        let line = self.line();
        if self.eat(&Tok::Op("-".into())) { return Ok(Expr { line, k: EK::Neg(Box::new(self.unary()?)) }); }
        if self.eat(&Tok::Op("+".into())) { return self.unary(); }
        if self.is_kw("NOT") || self.is_op("!") {
            self.bump();
            return Ok(Expr { line, k: EK::Not(Box::new(self.unary()?)) });
        }
        self.pow()
    }

    fn pow(&mut self) -> Result<Expr, String> {
        let a = self.primary()?;
        if self.is_op("^") {
            let line = self.line();
            self.bump();
            let b = self.unary()?;
            return Ok(Expr { line, k: EK::Bin("^".into(), Box::new(a), Box::new(b)) });
        }
        Ok(a)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let line = self.line();
        let e = match self.bump() {
            Tok::Num(n) => Expr { line, k: EK::Num(n) },
            Tok::Str(s) => Expr { line, k: EK::Str(s) },
            Tok::Ident(name) => {
                // a copied formula wrapped a name across two lines (`BARSLAST(立桩` / `量)`)
                let mut name = name;
                loop {
                    let Tok::Ident(next) = self.peek().clone() else { break };
                    if self.t[self.i].1 == line || !joins_lines(&name, &next) { break; }
                    name.push_str(&next);
                    self.bump();
                }
                if self.peek() == &Tok::LP {
                    Expr { line, k: EK::Call(name, self.args()?) }
                } else {
                    Expr { line, k: EK::Var(name) }
                }
            }
            Tok::LP => {
                let e = self.expr()?;
                // copied formulas lose the `IF` of a conditional line and keep `(condition, price)`
                // or `(condition, price, gap)`: read it back as IF
                if self.eat(&Tok::Comma) {
                    let y = self.expr()?;
                    let z = if self.eat(&Tok::Comma) {
                        self.expr()?
                    } else {
                        Expr { line, k: EK::Var("DRAWNULL".into()) }
                    };
                    self.expect(&Tok::RP, "')'")?;
                    Expr { line, k: EK::Call("IF".into(), vec![e, y, z]) }
                } else {
                    self.expect(&Tok::RP, "')'")?;
                    e
                }
            }
            t => return Err(format!("unexpected {t:?} (line {line})")),
        };
        self.period_of(e)
    }

    /// The `#WEEK` / `#MONTH` / `#QUARTER` / `#YEAR` suffix of a cross-period reference.
    fn period_of(&mut self, e: Expr) -> Result<Expr, String> {
        if !self.eat(&Tok::Hash) { return Ok(e); }
        let line = self.line();
        let Tok::Ident(name) = self.bump() else { return Err(format!("expected a period after '#' (line {line})")) };
        match Period::parse(&name) {
            Some(p) => Ok(Expr { line, k: EK::Period(Box::new(e), p) }),
            None => Err(format!("'#{name}' is not a period Depth has: use #DAY, #WEEK, #MONTH, #QUARTER or #YEAR (line {line})")),
        }
    }
}

/// The chart label of a plot written `名称(单位): ...`; anything exotic keeps the bare name.
fn unit_label(name: &str, args: &[Expr]) -> String {
    let mut parts = Vec::new();
    for a in args {
        parts.push(match &a.k {
            EK::Num(n) => fmt_num(*n),
            EK::Var(v) => v.clone(),
            EK::Str(s) => s.clone(),
            _ => return name.to_string(),
        });
    }
    format!("{name}({})", parts.join(","))
}

/// Two names on different lines are one name that a copy wrapped: `BARSLAST(立桩` then `量)`.
/// Only Chinese neighbours join, so `AND` / `OR` never swallow the word after them.
fn joins_lines(a: &str, b: &str) -> bool {
    let joint = |c: Option<char>| c.is_some_and(|c| !c.is_ascii() && is_name_char(c));
    joint(a.chars().last()) && joint(b.chars().next())
}

/// The drawing a statement paints, if its expression is (or starts with) a drawing function.
/// `STICKLINE(...)*X` is a drawing in a copied formula: the factor is noise, the bars are the point.
fn paint_of(e: &Expr, m: &Mods, line: usize) -> Result<Option<Draw>, String> {
    let mut e = e;
    loop {
        match &e.k {
            EK::Call(f, args) => return draw(f, args.clone(), m.color.clone(), m.linethick, line),
            EK::Bin(_, a, _) => e = a,
            EK::Neg(x) => e = x,
            _ => return Ok(None),
        }
    }
}

/// A condition read as a whole statement: `MA(C,20)<MA(C,30) AND ...;` is a stock-picking test a
/// copied indicator still carries, not a line anyone wants to see drawn.
fn is_logical(e: &Expr) -> bool {
    match &e.k {
        EK::Not(_) => true,
        EK::Bin(op, _, _) => matches!(op.as_str(), ">" | "<" | ">=" | "<=" | "=" | "==" | "!=" | "<>" | "AND" | "OR" | "&&" | "||"),
        _ => false,
    }
}

struct Mods { color: Option<String>, hist: bool, nodraw: bool, linethick: f64, style: crate::script::LineStyle }

impl Default for Mods {
    fn default() -> Self { Self { color: None, hist: false, nodraw: false, linethick: 1.0, style: crate::script::LineStyle::Line } }
}

fn draw(name: &str, args: Vec<Expr>, color: Option<String>, linethick: f64, line: usize) -> Result<Option<Draw>, String> {
    let a = |i: usize| args.get(i).cloned().ok_or_else(|| format!("{name}: missing argument {} (line {line})", i + 1));
    let num = |i: usize, v: f64| args.get(i).cloned().unwrap_or(Expr { line, k: EK::Num(v) });
    Ok(Some(match name {
        "DRAWTEXT" => Draw::Text { cond: a(0)?, at: a(1)?, text: a(2)?, color },
        "DRAWNUMBER" => Draw::Number { cond: a(0)?, at: a(1)?, num: a(2)?, color },
        "DRAWICON" => Draw::Icon { cond: a(0)?, at: a(1)?, icon: a(2)?, color },
        "STICKLINE" => Draw::Stick { cond: a(0)?, p1: a(1)?, p2: a(2)?, width: num(3, 1.0), empty: num(4, 0.0), color },
        "DRAWBAND" => Draw::Band { a: a(0)?, ca: a(1)?, b: a(2)?, cb: a(3)? },
        "FILLRGN" => Draw::Fill { cond: a(0)?, a: a(1)?, b: a(2)?, color },
        "DRAWLINE" => Draw::Line { c1: a(0)?, p1: a(1)?, c2: a(2)?, p2: a(3)?, expand: num(4, 0.0), color },
        "POLYLINE" | "PLOYLINE" => Draw::Polyline { cond: a(0)?, at: a(1)?, color },
        "DRAWTEXT_FIX" => Draw::FixedText { cond: a(0)?, x: a(1)?, y: a(2)?, align: a(3)?, text: a(4)?, color },
        "DRAWNUMBER_FIX" => Draw::FixedNumber { cond: a(0)?, x: a(1)?, y: a(2)?, align: a(3)?, num: a(4)?, color },
        // DRAWGBK(COND,COLOR1,COLOR2,是否横向渐进,...): Tongdaxin's 4th argument runs the gradient across
        // (left to right) when it is not 0, top to bottom when it is 0; the 5th counts the segments to split
        // it into. A BMP name (argument 6) is ignored.
        "DRAWGBK" | "DRAWGBK_DIV" => Draw::Backdrop {
            cond: a(0)?, top: a(1)?, bottom: a(2)?, across: num(3, 0.0), div: num(4, 0.0),
        },
        // 交易系统 signals: BUY / SELL (and the pasted `BUYSHORT_BUY` / `SELL_SELLSHORT` names) paint
        // an arrow at the price instead of failing as an unknown function
        "BUY" | "BUYSHORT" | "BUY_BUYSHORT" | "BUYSHORT_BUY" => Draw::Icon {
            cond: a(0)?, at: a(1)?, icon: Expr { line, k: EK::Num(1.0) }, color: Some("#ff4d4d".into()),
        },
        "SELL" | "SELLSHORT" | "SELL_BUY" | "SELL_SELLSHORT" => Draw::Icon {
            cond: a(0)?, at: a(1)?, icon: Expr { line, k: EK::Num(2.0) }, color: Some("#26c281".into()),
        },
        // DRAWRECTREL(l, t, r, b, color): a filled rectangle in per-mille of the pane (仓位温度计's thermometer)
        "DRAWRECTREL" => Draw::RectRel { x0: a(0)?, y0: a(1)?, x1: a(2)?, y1: a(3)?, color: args.get(4).cloned() },
        "DRAWKLINE" | "DRAWRECT" => Draw::Ignore,
        "DRAWSL" => Draw::Slope { cond: a(0)?, price: a(1)?, slope: a(2)?, len: a(3)?, direct: a(4)?, color, width: linethick },
        _ => return Ok(None),
    }))
}

// ---------------------------------------------------------------------- values

/// The formula's parameters with the values this run uses, in table order.
struct Ev<'a> {
    bars: &'a [Bar],
    n: usize,
    params: Vec<(String, f64)>,
    vars: HashMap<String, Val>,
    arena: Vec<Rc<Vec<f64>>>,
    shapes: Vec<Painted>,
    /// the statement being executed, its paint order
    at: usize,
}

/// A plotted variable's legend title: its own name plus the values of the formula parameters its
/// expression reads, in first-use order (`MA1(7)`, `X(5,25)`).
fn plot_title(name: &str, e: &Expr, params: &[(String, f64)]) -> String {
    if name.is_empty() || params.is_empty() { return name.to_string(); }
    let mut used: Vec<&str> = vec![];
    fn walk<'a>(e: &'a Expr, params: &[(String, f64)], used: &mut Vec<&'a str>) {
        match &e.k {
            EK::Var(n) => {
                if params.iter().any(|(p, _)| p == n) && !used.contains(&n.as_str()) { used.push(n); }
            }
            EK::Neg(x) | EK::Not(x) | EK::Period(x, _) => walk(x, params, used),
            EK::Bin(_, a, b) => { walk(a, params, used); walk(b, params, used); }
            EK::Call(_, args) => for a in args { walk(a, params, used); },
            EK::Num(_) | EK::Str(_) => {}
        }
    }
    walk(e, params, &mut used);
    if used.is_empty() { return name.to_string(); }
    let fmt = |v: f64| if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v}") };
    let vals: Vec<String> = used.iter().map(|n| {
        let v = params.iter().find(|(p, _)| p == n).map(|(_, v)| *v).unwrap_or(f64::NAN);
        fmt(v)
    }).collect();
    format!("{name}({})", vals.join(","))
}

impl<'a> Ev<'a> {
    fn series(&mut self, v: Vec<f64>) -> Val { self.arena.push(Rc::new(v)); Val::Ser((self.arena.len() - 1) as u32) }
    /// queue one drawing statement for the current statement's place in the formula
    fn paint(&mut self, shape: Shape) { self.shapes.push(Painted { order: self.at, shape }); }
    fn vec(&self, v: Val) -> Vec<f64> { match v { Val::Num(x) => vec![x; self.n], Val::Ser(i) => (*self.arena[i as usize]).clone() } }
    fn num(&self, v: Val) -> f64 { match v { Val::Num(x) => x, Val::Ser(k) => self.arena[k as usize].iter().rev().find(|x| x.is_finite()).copied().unwrap_or(f64::NAN) } }

    fn exec(&mut self, stmts: &[Stmt]) -> Result<Vec<Plot>, String> {
        let mut plots = vec![];
        for (at, s) in stmts.iter().enumerate() {
            self.at = at;
            match s {
                Stmt::Assign(name, e) => { let v = self.eval(e)?; self.vars.insert(name.clone(), v); }
                Stmt::Plot { name, e, color, hist, nodraw, style, linethick } => {
                    let v = self.eval(e)?;
                    self.vars.insert(name.clone(), v);
                    // `控仓(险):...` is also referenced as the call `控仓(险)`: the bare name finds it
                    if let Some((base, unit)) = name.split_once('(') {
                        if unit.ends_with(')') { self.vars.entry(base.to_string()).or_insert(v); }
                    }
                    if plots.len() >= 64 { return Err(format!("more than 64 plots (at {name})")); }
                    // NODRAW keeps its values for the legend, the drawing code skips the line itself;
                    // Tongdaxin's SAR paints itself, so NODRAW written after it does not hide the dots
                    let nodraw = *nodraw && !matches!(&e.k, EK::Call(f, _) if f == "SAR");
                    plots.push(Plot { title: plot_title(name, e, &self.params), color: color.clone(), hist: *hist, nodraw, style: *style, width: *linethick as f32, tag: None, vals: self.vec(v), order: at });
                }
                Stmt::Draw(name, d) => {
                    if !name.is_empty() {
                        let gap = self.series(vec![f64::NAN; self.n]);
                        self.vars.insert(name.clone(), gap);
                    }
                    self.draw(d)?;
                }
            }
        }
        Ok(plots)
    }

    fn eval(&mut self, e: &Expr) -> Result<Val, String> {
        let line = e.line;
        Ok(match &e.k {
            EK::Num(x) => Val::Num(*x),
            EK::Str(_) => Val::Num(f64::NAN),
            EK::Var(name) => {
                if let Some(v) = self.vars.get(name) { *v }
                else if let Some(v) = self.column(name) { v }
                // a name the formula never assigns (a typo, or level-2 data this chart has no feed
                // for): a gap that keeps the rest of the formula drawing, like Tongdaxin's DRAWNULL
                else { self.series(vec![f64::NAN; self.n]) }
            }
            EK::Neg(x) => { let v = self.eval(x)?; self.map1(v, |x| -x) }
            EK::Not(x) => { let v = self.eval(x)?; self.map1(v, |x| if x == 0.0 { 1.0 } else { 0.0 }) }
            EK::Bin(op, a, b) => { let (a, b) = (self.eval(a)?, self.eval(b)?); self.bin(op, a, b, line)? }
            EK::Period(x, p) => self.period(x, *p)?,
            EK::Call(name, args) => {
                let mut v = Vec::with_capacity(args.len());
                for a in args { v.push(self.eval(a)?); }
                self.call(name, &v, line)?
            }
        })
    }

    /// A cross-period reference: the value on the bars of a higher period. Prices take the bucket's
    /// open / highest / lowest / close and volumes its sum; any other expression takes the bucket's
    /// last value, which stands in for recomputing the formula on that period.
    fn period(&mut self, e: &Expr, p: Period) -> Result<Val, String> {
        let v = self.eval(e)?;
        let vals = self.vec(v);
        let keys: Vec<i64> = self.bars.iter().map(|b| p.key(b.t)).collect();
        // per higher-period bar: first, highest, lowest, last, sum
        let mut acc: HashMap<i64, [f64; 5]> = HashMap::new();
        for (i, &k) in keys.iter().enumerate() {
            let x = vals[i];
            let a = acc.entry(k).or_insert([f64::NAN, f64::NAN, f64::NAN, f64::NAN, 0.0]);
            if !x.is_finite() { continue; }
            if !a[0].is_finite() { a[0] = x; }
            a[1] = if a[1].is_finite() { a[1].max(x) } else { x };
            a[2] = if a[2].is_finite() { a[2].min(x) } else { x };
            a[3] = x;
            a[4] += x;
        }
        let col = match &e.k { EK::Var(n) => Some(n.as_str()), _ => None };
        let out: Vec<f64> = keys.iter().map(|k| {
            let Some(a) = acc.get(k) else { return f64::NAN };
            match col {
                Some("O" | "OPEN") => a[0],
                Some("H" | "HIGH") => a[1],
                Some("L" | "LOW") => a[2],
                Some("V" | "VOL" | "VOLUME" | "AMOUNT" | "BUYVOL" | "SELLVOL") => a[4],
                _ => a[3],
            }
        }).collect();
        Ok(self.series(out))
    }

    fn column(&mut self, name: &str) -> Option<Val> {
        let b = self.bars;
        let vals: Vec<f64> = match name {
            "O" | "OPEN" => b.iter().map(|x| x.o).collect(),
            "H" | "HIGH" => b.iter().map(|x| x.h).collect(),
            "L" | "LOW" => b.iter().map(|x| x.l).collect(),
            "C" | "CLOSE" => b.iter().map(|x| x.c).collect(),
            "V" | "VOL" | "VOLUME" => b.iter().map(|x| x.vol).collect(),
            "AMOUNT" => b.iter().map(|x| x.vol * x.c).collect(),
            "BUYVOL" => b.iter().map(|x| x.buy).collect(),
            "SELLVOL" => b.iter().map(|x| x.sell).collect(),
            "CVD" => b.iter().map(|x| x.cvd).collect(),
            "OI" => b.iter().map(|x| x.oi.unwrap_or(f64::NAN)).collect(),
            "LIQLONG" => b.iter().map(|x| x.liq_long).collect(),
            "LIQSHORT" => b.iter().map(|x| x.liq_short).collect(),
            "FUNDING" => b.iter().map(|x| x.funding_h.unwrap_or(f64::NAN)).collect(),
            "YEAR" => b.iter().map(|x| civil_from_days(x.t / 86_400_000).0 as f64).collect(),
            "MONTH" => b.iter().map(|x| civil_from_days(x.t / 86_400_000).1 as f64).collect(),
            "DAY" => b.iter().map(|x| civil_from_days(x.t / 86_400_000).2 as f64).collect(),
            "BASIS" => b.iter().map(|x| x.basis_bps.unwrap_or(f64::NAN)).collect(),
            "DRAWNULL" => vec![f64::NAN; self.n],
            "TOTALBARSCOUNT" => vec![self.n as f64; self.n],
            "CURRBARSCOUNT" => (0..self.n).map(|i| (self.n - i) as f64).collect(),
            "ISLASTBAR" => (0..self.n).map(|i| if i + 1 == self.n { 1.0 } else { 0.0 }).collect(),
            // Tongdaxin's DATE is YYMMDD (the year minus 1900): formulas compare it with 900101..1301231
            "DATE" => b.iter().map(|x| {
                let (y, m, d) = civil_from_days(x.t.div_euclid(86_400_000));
                ((y - 1900) * 10000 + m as i64 * 100 + d as i64) as f64
            }).collect(),
            // Monday is 1, as in Tongdaxin
            "WEEKDAY" => b.iter().map(|x| (x.t.div_euclid(86_400_000) + 3).rem_euclid(7) + 1).map(|x| x as f64).collect(),
            "PERIOD" => vec![period_code(b) as f64; self.n],
            // minutes since the trading day opened; crypto trades around the clock, so from 00:00 UTC
            "FROMOPEN" => b.iter().map(|x| x.t.div_euclid(60_000).rem_euclid(1440) as f64).collect(),
            "HOUR" => b.iter().map(|x| x.t.div_euclid(3_600_000).rem_euclid(24) as f64).collect(),
            "MINUTE" => b.iter().map(|x| x.t.div_euclid(60_000).rem_euclid(60) as f64).collect(),
            "BARSTATUS" => (0..self.n).map(|i| if i == 0 { 1.0 } else if i + 1 == self.n { 2.0 } else { 0.0 }).collect(),
            // nothing goes ex-rights in crypto: the adjusted close and volume are the plain ones
            "DCLOSE" => b.iter().map(|x| x.c).collect(),
            "DVOL" => b.iter().map(|x| x.vol).collect(),
            "AMO" => b.iter().map(|x| x.vol * x.c).collect(),
            "CCI" => {
                let h: Vec<f64> = b.iter().map(|x| x.h).collect();
                let l: Vec<f64> = b.iter().map(|x| x.l).collect();
                let c: Vec<f64> = b.iter().map(|x| x.c).collect();
                cci(&h, &l, &c, 14)
            }
            "RSI" => {
                let c: Vec<f64> = b.iter().map(|x| x.c).collect();
                rsi(&c, 6)
            }
            "KDJ" => {
                let h: Vec<f64> = b.iter().map(|x| x.h).collect();
                let l: Vec<f64> = b.iter().map(|x| x.l).collect();
                let c: Vec<f64> = b.iter().map(|x| x.c).collect();
                kdj(&h, &l, &c, 9)
            }
            "MTM" => {
                let c: Vec<f64> = b.iter().map(|x| x.c).collect();
                c.iter().zip(ref_(&c, 12)).map(|(a, b)| a - b).collect()
            }
            "OBV" => {
                let c: Vec<f64> = b.iter().map(|x| x.c).collect();
                let v: Vec<f64> = b.iter().map(|x| x.vol).collect();
                obv(&c, &v)
            }
            "BBI" => {
                let c: Vec<f64> = b.iter().map(|x| x.c).collect();
                bbi(&c)
            }
            // share counts, board and index membership and level-2 order flow are not in a crypto
            // feed: a gap, never an error in a formula copied from Tongdaxin
            "CAPITAL" | "FINANCE" | "DYNAINFO" | "HYBLOCK" | "DYBLOCK" | "GNBLOCK" | "FGBLOCK"
            | "DDX" | "DDZ" | "TOTALCAPITAL" | "LARGEINTRDVOL" | "INDEXC" | "INDEXO" | "INDEXH"
            | "INDEXL" | "INDEXV" | "INDEXA" | "INDEXADV" | "INDEXDEC" | "HY_INDEXC" | "HY_INDEXO"
            | "HY_INDEXH" | "HY_INDEXL" | "HY_INDEXV" | "HSL" | "CODE" | "TOTALFZNUM" | "ACTINVOL"
            | "LARGEOUTTRDVOL" | "SETCODE" | "HY_INDEXA" | "HY_INDEXADV" | "HY_INDEXDEC"
            | "TRADENUM" | "ACTOUTVOL" | "HSCOL" | "ZSTJJ" => vec![f64::NAN; self.n],
            // a formula may use `MACD` without defining it: Tongdaxin's system MACD output is the
            // histogram (DIF-DEA)*2 with the default 12 / 26 / 9
            "MACD" => {
                let c: Vec<f64> = b.iter().map(|x| x.c).collect();
                let fast = ema(&c, 12);
                let slow = ema(&c, 26);
                let dif: Vec<f64> = fast.iter().zip(&slow).map(|(a, b)| a - b).collect();
                let dea = ema(&dif, 9);
                dif.iter().zip(&dea).map(|(a, b)| (a - b) * 2.0).collect()
            }
            "TR" => (0..self.n).map(|i| {
                let x = &b[i];
                let pc = if i == 0 { x.c } else { b[i - 1].c };
                (x.h - x.l).max((pc - x.h).abs()).max((pc - x.l).abs())
            }).collect(),
            "TIME" => b.iter().map(|x| (x.t / 1000).rem_euclid(86_400) as f64).collect(),
            _ => return None,
        };
        Some(self.series(vals))
    }

    fn map1(&mut self, v: Val, f: impl Fn(f64) -> f64) -> Val {
        match v {
            Val::Num(x) => Val::Num(f(x)),
            Val::Ser(_) => { let s = self.vec(v); self.series(s.into_iter().map(f).collect()) }
        }
    }

    fn map2(&mut self, a: Val, b: Val, f: impl Fn(f64, f64) -> f64) -> Val {
        if let (Val::Num(x), Val::Num(y)) = (a, b) { return Val::Num(f(x, y)); }
        let (x, y) = (self.vec(a), self.vec(b));
        let z: Vec<f64> = x.into_iter().zip(y).map(|(a, b)| f(a, b)).collect();
        self.series(z)
    }

    fn bin(&mut self, op: &str, a: Val, b: Val, line: usize) -> Result<Val, String> {
        let f: fn(f64, f64) -> f64 = match op {
            "+" => |a, b| a + b,
            "-" => |a, b| a - b,
            "*" => |a, b| a * b,
            "/" => |a, b| if b == 0.0 { f64::NAN } else { a / b },
            "^" => |a, b| a.powf(b),
            ">" => |a, b| (a > b) as u8 as f64,
            "<" => |a, b| (a < b) as u8 as f64,
            ">=" => |a, b| (a >= b) as u8 as f64,
            "<=" => |a, b| (a <= b) as u8 as f64,
            "=" | "==" => |a, b| (a == b) as u8 as f64,
            "!=" | "<>" => |a, b| (a != b) as u8 as f64,
            "AND" | "&&" => |a, b| (a != 0.0 && b != 0.0) as u8 as f64,
            "OR" | "||" => |a, b| (a != 0.0 || b != 0.0) as u8 as f64,
            _ => return Err(format!("unknown operator {op} (line {line})")),
        };
        Ok(self.map2(a, b, f))
    }

    fn call(&mut self, name: &str, a: &[Val], line: usize) -> Result<Val, String> {
        let n = self.n;
        // `控仓(险)` is the plot `控仓(险)` used in an expression: when the name is a variable of
        // this formula, the parentheses are a unit, not a call
        if let Some(v) = self.vars.get(name) { return Ok(*v); }
        let need = |k: usize| if a.len() < k { Err(format!("{name}: expects {k} arguments (line {line})")) } else { Ok(()) };
        let arg = |i: usize| a.get(i).copied().unwrap_or(Val::Num(f64::NAN));
        // a period is the latest value of its column: formulas use a constant, as Tongdaxin does
        Ok(match name {
            "MA" => {
                need(2)?;
                let x = self.vec(arg(0));
                // a period that varies bar by bar (`MA(C, BARSCOUNT(C))`) windows each bar by its own value
                self.series(match arg(1) { Val::Num(k) => ma(&x, k as usize), Val::Ser(_) => ma_var(&x, &self.vec(arg(1))) })
            }
            "EMA" | "EXPMA" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => ema(&x, k as usize), Val::Ser(_) => ema_var(&x, &self.vec(arg(1))) })
            }
            "SMA" | "TMA" => {
                need(3)?;
                let x = self.vec(arg(0));
                let (p, m) = (arg(1), arg(2));
                self.series(match (p, m) {
                    (Val::Num(k), Val::Num(w)) => sma(&x, k as usize, w),
                    _ => sma_var(&x, &self.vec(p), &self.vec(m)),
                })
            }
            "WMA" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => wma(&x, k as usize), Val::Ser(_) => wma_var(&x, &self.vec(arg(1))) })
            }
            "DMA" => { need(2)?; let x = self.vec(arg(0)); let y = self.vec(arg(1)); self.series(dma(&x, &y)) }
            // a variable period (`REF(C, BARSCOUNT(C)-ZHOUQI)`) is read bar by bar, like `MA`
            "REF" | "REFX" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => ref_(&x, k as i64), Val::Ser(_) => ref_var(&x, &self.vec(arg(1))) })
            }
            "HHV" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => hhv(&x, k as i64), Val::Ser(_) => hhv_var(&x, &self.vec(arg(1))) })
            }
            "LLV" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => llv(&x, k as i64), Val::Ser(_) => llv_var(&x, &self.vec(arg(1))) })
            }
            "HHVBARS" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => hhvbars(&x, k as i64), Val::Ser(_) => bars_var(&x, &self.vec(arg(1)), true) })
            }
            "LLVBARS" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => llvbars(&x, k as i64), Val::Ser(_) => bars_var(&x, &self.vec(arg(1)), false) })
            }
            "SUM" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => sum(&x, k as i64), Val::Ser(_) => sum_var(&x, &self.vec(arg(1))) })
            }
            "COUNT" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => count(&x, k as i64), Val::Ser(_) => count_var(&x, &self.vec(arg(1))) })
            }
            "EVERY" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => every(&x, k as i64), Val::Ser(_) => every_var(&x, &self.vec(arg(1)), true) })
            }
            "EXIST" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => exist(&x, k as i64), Val::Ser(_) => every_var(&x, &self.vec(arg(1)), false) })
            }
            "STD" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) {
                    Val::Num(k) => stddev(&x, k as usize, true),
                    Val::Ser(_) => stddev_var(&x, &self.vec(arg(1)), true),
                })
            }
            "STDP" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => stddev(&x, k as usize, false), Val::Ser(_) => stddev_var(&x, &self.vec(arg(1)), false) })
            }
            // `VAR` is the square of the sample spread, `VARP` of the population spread
            "VAR" => {
                need(2)?;
                let x = self.vec(arg(0));
                let sd = match arg(1) {
                    Val::Num(k) => stddev(&x, k as usize, true),
                    Val::Ser(_) => stddev_var(&x, &self.vec(arg(1)), true),
                };
                self.series(sd.into_iter().map(|v| v * v).collect())
            }
            "VARP" => {
                need(2)?;
                let x = self.vec(arg(0));
                let sd = match arg(1) {
                    Val::Num(k) => stddev(&x, k as usize, false),
                    Val::Ser(_) => stddev_var(&x, &self.vec(arg(1)), false),
                };
                self.series(sd.into_iter().map(|v| v * v).collect())
            }
            "AVEDEV" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) { Val::Num(k) => avedev(&x, k as usize), Val::Ser(_) => avedev_var(&x, &self.vec(arg(1))) })
            }
            "CROSS" => { need(2)?; let x = self.vec(arg(0)); let y = self.vec(arg(1)); self.series(cross(&x, &y)) }
            "LONGCROSS" => { need(3)?; let (x, y, k) = (self.vec(arg(0)), self.vec(arg(1)), self.num(arg(2))); self.series(longcross(&x, &y, k as usize)) }
            "IF" | "IFF" => { need(3)?; let (c, x, y) = (self.vec(arg(0)), self.vec(arg(1)), self.vec(arg(2))); self.series(c.into_iter().zip(x).zip(y).map(|((c, x), y)| if c != 0.0 { x } else { y }).collect()) }
            "MAX" => { need(2)?; let (x, y) = (arg(0), arg(1)); self.map2(x, y, |a, b| if a.is_finite() && b.is_finite() { a.max(b) } else { f64::NAN }) }
            "MIN" => { need(2)?; let (x, y) = (arg(0), arg(1)); self.map2(x, y, |a, b| if a.is_finite() && b.is_finite() { a.min(b) } else { f64::NAN }) }
            "ABS" => { need(1)?; let x = arg(0); self.map1(x, f64::abs) }
            "SQRT" => { need(1)?; let x = arg(0); self.map1(x, |v| if v < 0.0 { f64::NAN } else { v.sqrt() }) }
            "POW" => { need(2)?; let (x, y) = (arg(0), arg(1)); self.map2(x, y, f64::powf) }
            "LOG" => { need(1)?; let x = arg(0); self.map1(x, |v| if v <= 0.0 { f64::NAN } else { v.log10() }) }
            "LN" => { need(1)?; let x = arg(0); self.map1(x, |v| if v <= 0.0 { f64::NAN } else { v.ln() }) }
            "EXP" => { need(1)?; let x = arg(0); self.map1(x, f64::exp) }
            "SIGN" => { need(1)?; let x = arg(0); self.map1(x, |v| if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { 0.0 }) }
            "INTPART" => { need(1)?; let x = arg(0); self.map1(x, f64::trunc) }
            "CEILING" => { need(1)?; let x = arg(0); self.map1(x, f64::ceil) }
            "FLOOR" => { need(1)?; let x = arg(0); self.map1(x, f64::floor) }
            "ROUND" => { need(1)?; let x = arg(0); self.map1(x, f64::round) }
            "MOD" => { need(2)?; let (x, y) = (arg(0), arg(1)); self.map2(x, y, |a, b| if b == 0.0 { f64::NAN } else { a % b }) }
            "SIN" => { need(1)?; let x = arg(0); self.map1(x, f64::sin) }
            "COS" => { need(1)?; let x = arg(0); self.map1(x, f64::cos) }
            "TAN" => { need(1)?; let x = arg(0); self.map1(x, f64::tan) }
            "BETWEEN" => {
                need(3)?;
                let (x, lo, hi) = (self.vec(arg(0)), self.vec(arg(1)), self.vec(arg(2)));
                self.series((0..n).map(|i| (x[i] >= lo[i] && x[i] <= hi[i]) as u8 as f64).collect())
            }
            "RANGE" => {
                need(3)?;
                let (x, lo, hi) = (self.vec(arg(0)), self.vec(arg(1)), self.vec(arg(2)));
                self.series((0..n).map(|i| (x[i] > lo[i] && x[i] < hi[i]) as u8 as f64).collect())
            }
            "BARSLAST" => { need(1)?; let x = self.vec(arg(0)); self.series(barslast(&x)) }
            "BARSSINCE" => { need(1)?; let x = self.vec(arg(0)); self.series(barssince(&x)) }
            "BARSCOUNT" => { need(1)?; let x = self.vec(arg(0)); self.series(bars_count(&x)) }
            "FILTER" => { need(2)?; let (x, k) = (self.vec(arg(0)), self.num(arg(1))); self.series(filter(&x, k as usize)) }
            "BACKSET" => { need(2)?; let (x, k) = (self.vec(arg(0)), self.num(arg(1))); self.series(backset(&x, k as usize)) }
            "VALUEWHEN" => { need(2)?; let (c, x) = (self.vec(arg(0)), self.vec(arg(1))); self.series(valuewhen(&c, &x)) }
            "CONST" => { need(1)?; let x = self.vec(arg(0)); let v = x.iter().rev().find(|v| v.is_finite()).copied().unwrap_or(f64::NAN); self.series(vec![v; n]) }
            "UPNDAY" => { need(2)?; let (x, k) = (self.vec(arg(0)), self.num(arg(1))); self.series(nday(&x, k as usize, true)) }
            "DOWNNDAY" => { need(2)?; let (x, k) = (self.vec(arg(0)), self.num(arg(1))); self.series(nday(&x, k as usize, false)) }
            "NDAY" => { need(2)?; let (x, k) = (self.vec(arg(0)), self.num(arg(1))); self.series(consecutive(&x, k as usize)) }
            "STKINDI" | "CALLSTOCK" | "CALLSTOCKEX" => return Err(format!("{name}: cross-symbol data is not available (line {line})")),
            // text-only calls, evaluated outside `text()`: no numeric value
            "STRCAT" | "CON2STR" => self.series(vec![f64::NAN; n]),
            // a fixed date is meaningless on a live chart: keep the line as it is
            "REFDATE" => { need(2)?; self.series(self.vec(arg(0))) }
            "SLOPE" => {
                need(2)?;
                let x = self.vec(arg(0));
                self.series(match arg(1) {
                    Val::Num(k) => slope(&x, k as usize),
                    Val::Ser(_) => slope_var(&x, &self.vec(arg(1))),
                })
            }
            // the logic keywords as calls: Tongdaxin accepts both `A AND B` and `AND(A,B)`;
            // a copied formula can also leave the arguments out (`X AND ()`), which is false
            "AND" => {
                if a.len() < 2 { self.series(vec![0.0; n]) }
                else { self.map2(arg(0), arg(1), |a, b| (a != 0.0 && b != 0.0) as u8 as f64) }
            }
            "OR" => {
                if a.len() < 2 { self.series(vec![0.0; n]) }
                else { self.map2(arg(0), arg(1), |a, b| (a != 0.0 || b != 0.0) as u8 as f64) }
            }
            // ROC(X,N) is the percent change over N bars; some copies write ROC(N) for the close
            "ROC" => {
                need(1)?;
                let (x, k): (Vec<f64>, f64) = if a.len() >= 2 {
                    (self.vec(arg(0)), self.num(arg(1)))
                } else {
                    (self.bars.iter().map(|b| b.c).collect(), self.num(arg(0)))
                };
                let step = k as i64;
                self.series((0..x.len()).map(|i| {
                    let j = i as i64 - step;
                    match x.get(j as usize) {
                        Some(&base) if j >= 0 && base != 0.0 => (x[i] - base) / base * 100.0,
                        _ => f64::NAN,
                    }
                }).collect())
            }
            "NOT" => { need(1)?; self.map1(arg(0), |a| (a == 0.0) as u8 as f64) }
            // a colour in a numeric position (DRAWBAND's args are evaluated before `color()`)
            "RGB" => self.series(vec![f64::NAN; n]),
            // XMA / EXPMEMA smooth with the 2/(N+1) weight of an EMA; MEMA is SMA(X,N,1)
            "XMA" | "EXPMEMA" => { need(2)?; let x = self.vec(arg(0)); self.series(ema(&x, self.num(arg(1)) as usize)) }
            "MEMA" => { need(2)?; let x = self.vec(arg(0)); self.series(sma(&x, self.num(arg(1)) as usize, 1.0)) }
            "ATAN" => { need(1)?; let x = self.vec(arg(0)); self.series(x.into_iter().map(f64::atan).collect()) }
            "BARSLASTCOUNT" => { need(1)?; let x = self.vec(arg(0)); self.series(barslastcount(&x)) }
            "SUMBARS" => { need(2)?; let (x, a) = (self.vec(arg(0)), self.num(arg(1))); self.series(sumbars(&x, a)) }
            "FORCAST" => { need(2)?; let x = self.vec(arg(0)); self.series(forcast(&x, self.num(arg(1)) as usize)) }
            "REFXV" => { need(2)?; let (x, k) = (self.vec(arg(0)), self.num(arg(1))); self.series(ref_(&x, k as i64)) }
            // SAR(N,S,M): the parabolic trailing stop; S and M are percentages (2, 20) in a copied formula
            "SAR" => {
                need(3)?;
                let (s, m) = (self.num(arg(1)), self.num(arg(2)));
                let (h, l): (Vec<f64>, Vec<f64>) = (self.bars.iter().map(|b| b.h).collect(), self.bars.iter().map(|b| b.l).collect());
                self.series(sar(&h, &l, s, m))
            }
            // chips, fundamentals, level-2 and board names have no crypto meaning: a gap, not an error
            "WINNER" | "COST" | "L2_AMO" | "L2_VOL" | "FINVALUE" | "FINONE" | "SIGNALS_USER" | "EXTERNSTR"
            | "VARCAT" | "VAR2STR" | "NAMELIKE" | "CODELIKE" | "DATETODAY" | "WEEK" | "ZIG"
            | "TROUGHBARS" | "PEAKBARS" | "TDXDLL1" | "TDXDLL2" | "TDXDLL3" | "TDXDLL4" | "TDXDLL5"
            | "TDXDLL6" | "TDXDLL7" | "TDXDLL8" | "TDXDLL9" | "TESTSKIP"
            // boards, indexes, periods, chips and fundamentals of the stock market
            | "FINANCE" | "DYNAINFO" | "TOTALCAPITAL" | "LARGEINTRDVOL" | "DDX" | "DDZ" | "DVOL"
            | "FROMOPEN" | "PERIOD" | "WEEKDAY" | "DCLOSE" | "INDEXC" | "INDEXO" | "INDEXH" | "INDEXL"
            | "INDEXV" | "INDEXA" | "INDEXADV" | "INDEXDEC" | "HY_INDEXC" | "HY_INDEXO" | "HY_INDEXH"
            | "HY_INDEXL" | "HY_INDEXV" | "BARSNEXT" | "TFILTER" | "LAST" | "INBLOCK" | "FINDHIGH"
            | "FINDLOW" | "FINDHIGHBARS" | "FINDLOWBARS" | "ZTPRICE" | "SETCODE" | "REVERSE"
            | "AMO" | "AMOUNT2" | "CODE" | "BARSTATUS" | "TOTALFZNUM" | "ACTINVOL" | "LARGEOUTTRDVOL"
            | "HY_INDEXA" | "HY_INDEXADV" | "HY_INDEXDEC"
            | "EXTDATA_USER" | "STR2CON" | "NAMEINCLUDE" | "EXTERNVALUE" | "INSUM" | "INSORT"
            | "DTPRICE" | "PEAK" | "TROUGH" | "LOWRANGE"
            | "GPJYVALUE" | "GPONEDAT" | "GPJYVALUE2" | "L2_AMOUNT" => self.series(vec![f64::NAN; n]),
            // pane decorations: no value of their own when used in an expression
            "DRAWRECTREL" | "DRAWRECT" | "DRAWGBK" | "DRAWGBK_DIV" | "DRAWKLINE" | "DRAWICON"
            | "DRAWTEXT" | "DRAWTEXT_FIX" | "DRAWNUMBER" | "DRAWNUMBER_FIX" | "DRAWLINE" | "DRAWSL"
            | "DRAWBAND" | "POLYLINE" | "PLOYLINE" | "STICKLINE" | "FILLRGN" | "VERTLINE" | "HORLINE"
            => self.series(vec![f64::NAN; n]),
            // maths Tongdaxin has and this one can give exactly
            "ASIN" => { need(1)?; let x = self.vec(arg(0)); self.series(x.into_iter().map(f64::asin).collect()) }
            "ACOS" => { need(1)?; let x = self.vec(arg(0)); self.series(x.into_iter().map(f64::acos).collect()) }
            "FRACPART" => { need(1)?; let x = self.vec(arg(0)); self.series(x.into_iter().map(|v| v - v.trunc()).collect()) }
            "ROUND2" => { need(1)?; let x = self.vec(arg(0)); self.series(x.into_iter().map(|v| (v * 100.0).round() / 100.0).collect()) }
            "DEVSQ" => { need(2)?; let x = self.vec(arg(0)); self.series(devsq(&x, self.num(arg(1)) as usize)) }
            // CCI(N) is the system CCI indicator's line, as a formula may call it
            "CCI" => {
                need(1)?;
                let (h, l, c): (Vec<f64>, Vec<f64>, Vec<f64>) = (
                    self.bars.iter().map(|b| b.h).collect(),
                    self.bars.iter().map(|b| b.l).collect(),
                    self.bars.iter().map(|b| b.c).collect(),
                );
                self.series(cci(&h, &l, &c, self.num(arg(0)) as usize))
            }
            "DAYTODATE" | "TOPRANGE" | "PPART" | "PWINNER" | "LWINNER" | "FILTERX"
            => self.series(vec![f64::NAN; n]),
            _ => return Err(format!("unknown function {name} (line {line})")),
        })
    }

    fn draw(&mut self, d: &Draw) -> Result<(), String> {
        match d {
            Draw::Text { cond, at, text, color } => {
                let c = self.eval(cond)?; let c = self.vec(c);
                let a = self.eval(at)?; let a = self.vec(a);
                let t = self.text(text);
                if !t.is_empty() { self.paint(Shape::Text { cond: c, at: a, text: t, color: color.clone() }); }
            }
            Draw::Number { cond, at, num, color } => {
                let c = self.eval(cond)?; let c = self.vec(c);
                let a = self.eval(at)?; let a = self.vec(a);
                let v = self.eval(num)?; let v = self.vec(v);
                self.paint(Shape::Number { cond: c, at: a, vals: v, color: color.clone() });
            }
            Draw::Icon { cond, at, icon, color } => {
                let c = self.eval(cond)?; let c = self.vec(c);
                let a = self.eval(at)?; let a = self.vec(a);
                let i = self.eval(icon)?; let i = self.num(i);
                self.paint(Shape::Icon { cond: c, at: a, icon: i as i32, color: color.clone() });
            }
            Draw::Stick { cond, p1, p2, width, empty, color } => {
                let c = self.eval(cond)?; let c = self.vec(c);
                let x = self.eval(p1)?; let x = self.vec(x);
                let y = self.eval(p2)?; let y = self.vec(y);
                let w = self.eval(width)?; let w = self.num(w);
                let e = self.eval(empty)?; let e = self.num(e);
                self.paint(Shape::Stick { cond: c, p1: x, p2: y, width: if w > 0.0 { w } else { 1.0 }, empty: e != 0.0, color: color.clone() });
            }
            Draw::Band { a, ca, b, cb } => {
                let x = self.eval(a)?; let x = self.vec(x);
                let y = self.eval(b)?; let y = self.vec(y);
                let c1 = self.color(ca);
                let c2 = self.color(cb);
                // each side keeps its own colour; DRAWNULL on one side means that side has none
                self.paint(Shape::Band { cond: None, a: x, b: y, color: c1, color2: Some(c2) });
            }
            Draw::Fill { cond, a, b, color } => {
                let c = self.eval(cond)?; let c = self.vec(c);
                let x = self.eval(a)?; let x = self.vec(x);
                let y = self.eval(b)?; let y = self.vec(y);
                self.paint(Shape::Band { cond: Some(c), a: x, b: y, color: color.clone(), color2: None });
            }
            Draw::Line { c1, p1, c2, p2, expand, color } => {
                let a = self.eval(c1)?; let a = self.vec(a);
                let x = self.eval(p1)?; let x = self.vec(x);
                let b = self.eval(c2)?; let b = self.vec(b);
                let y = self.eval(p2)?; let y = self.vec(y);
                let e = self.eval(expand)?; let e = self.num(e);
                self.paint(Shape::Segment { c1: a, p1: x, c2: b, p2: y, expand: e != 0.0, color: color.clone() });
            }
            Draw::Polyline { cond, at, color } => {
                let c = self.eval(cond)?; let c = self.vec(c);
                let a = self.eval(at)?; let a = self.vec(a);
                self.paint(Shape::Polyline { cond: c, at: a, color: color.clone() });
            }
            Draw::FixedText { cond, x, y, align, text, color } => {
                let c = self.eval(cond)?; let c = self.vec(c);
                let fx = self.eval(x)?; let fx = self.num(fx);
                let fy = self.eval(y)?; let fy = self.num(fy);
                let al = self.eval(align)?; let al = self.num(al);
                let t = self.text(text);
                if !t.is_empty() { self.paint(Shape::FixedText { cond: c, x: fx, y: fy, align: al as u8, text: t, color: color.clone() }); }
            }
            Draw::FixedNumber { cond, x, y, align, num, color } => {
                let c = self.eval(cond)?; let c = self.vec(c);
                let fx = self.eval(x)?; let fx = self.num(fx);
                let fy = self.eval(y)?; let fy = self.num(fy);
                let al = self.eval(align)?; let al = self.num(al);
                let v = self.eval(num)?; let v = self.vec(v);
                self.paint(Shape::FixedNumber { cond: c, x: fx, y: fy, align: al as u8, vals: v, color: color.clone() });
            }
            Draw::RectRel { x0, y0, x1, y1, color } => {
                let (a, b, c, d) = (self.eval(x0)?, self.eval(y0)?, self.eval(x1)?, self.eval(y1)?);
                let (x0, y0, x1, y1) = (self.num(a), self.num(b), self.num(c), self.num(d));
                let c = color.as_ref().and_then(|e| self.color(e));
                // a DRAWNULL corner (an unset reference value) leaves the rectangle unpainted
                if [x0, y0, x1, y1].iter().all(|v| v.is_finite()) { self.paint(Shape::RectRel { x0, y0, x1, y1, color: c }); }
            }
            Draw::Slope { cond, price, slope, len, direct, color, width } => {
                let c = self.eval(cond)?; let c = self.vec(c);
                let p = self.eval(price)?; let p = self.vec(p);
                let s = self.eval(slope)?; let s = self.vec(s);
                let l = self.eval(len)?; let l = self.vec(l);
                let d = self.eval(direct)?; let d = self.vec(d);
                self.paint(Shape::Slope { cond: c, price: p, slope: s, len: l, direct: d, color: color.clone(), width: *width });
            }
            Draw::Backdrop { cond, top, bottom, across, div } => {
                let c = self.eval(cond)?; let c = self.vec(c);
                let t = self.color(top);
                let b = self.color(bottom);
                let ax = self.eval(across)?; let ax = self.num(ax);
                let d = self.eval(div)?; let d = self.num(d);
                // a colourless DRAWGBK has nothing to put behind the chart; 0 = top to bottom, any other = across
                if t.is_some() || b.is_some() { self.paint(Shape::Backdrop { cond: c, top: t, bottom: b, across: ax != 0.0, div: d }); }
            }
            Draw::Ignore => {}
        }
        Ok(())
    }

    fn text(&mut self, e: &Expr) -> String {
        match &e.k {
            EK::Str(s) => s.clone(),
            // a bare name in text position is a variable we have no text for (a board name, a
            // computed string): an empty label, not the identifier itself
            EK::Var(_) => String::new(),
            EK::Num(n) => fmt_num(*n),
            EK::Call(name, args) if name == "STRCAT" => {
                let mut s = String::new();
                for a in args { s.push_str(&self.text(a)); }
                s
            }
            EK::Call(name, args) if name == "CON2STR" => {
                let v = args.first().and_then(|a| self.eval(a).ok()).map(|v| self.num(v)).unwrap_or(f64::NAN);
                fmt_num(v)
            }
            _ => String::new(),
        }
    }

    fn color(&mut self, e: &Expr) -> Option<String> {
        match &e.k {
            EK::Var(s) => named_color(s)
                .or_else(|| s.strip_prefix("COLOR").and_then(hex_color))
                .or_else(|| s.strip_prefix("RGBX").filter(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit())).map(|h| format!("#{}", h.to_lowercase()))),
            EK::Call(name, args) if name == "RGB" => {
                let mut vals = vec![];
                for a in args { if let Ok(v) = self.eval(a) { vals.push(self.num(v)); } }
                (vals.len() >= 3).then(|| format!("#{:02x}{:02x}{:02x}", vals[0] as u8, vals[1] as u8, vals[2] as u8))
            }
            EK::Str(s) => Some(s.clone()),
            _ => None,
        }
    }
}

pub fn fmt_num(v: f64) -> String {
    if !v.is_finite() { String::new() }
    else if v.fract() == 0.0 { format!("{v:.0}") }
    else { format!("{v:.3}") }
}

// ---------------------------------------------------------------------- date helpers

/// Civil date (year, month, day) for a Unix day number (days since 1970-01-01), Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

// ---------------------------------------------------------------------- rolling helpers

/// Least-squares slope of the last `n` values, one per bar (the window moves).
fn slope(x: &[f64], n: usize) -> Vec<f64> {
    let n = n.max(2);
    (0..x.len()).map(|i| {
        if i + 1 < n { return f64::NAN; }
        let (mut sx, mut sy, mut sxx, mut sxy, mut c) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (k, y) in x[i + 1 - n..=i].iter().enumerate() {
            if !y.is_finite() { continue; }
            let k = k as f64;
            sx += k; sy += y; sxx += k * k; sxy += k * y; c += 1.0;
        }
        let den = c * sxx - sx * sx;
        if den == 0.0 { f64::NAN } else { (c * sxy - sx * sy) / den }
    }).collect()
}

/// `slope` with a period per bar (`SLOPE(X, BARSCOUNT(X)-1)`): the window grows with the history,
/// so every bar from the second on gets its own slope.
fn slope_var(x: &[f64], n: &[f64]) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let k = n.get(i).copied().unwrap_or(f64::NAN);
        if !k.is_finite() { continue; }
        let k = (k.max(0.0) as usize).max(2);
        if i + 1 < k { continue; }
        let (mut sx, mut sy, mut sxx, mut sxy, mut c) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (j, y) in x[i + 1 - k..=i].iter().enumerate() {
            if !y.is_finite() { continue; }
            let j = j as f64;
            sx += j; sy += y; sxx += j * j; sxy += j * y; c += 1.0;
        }
        let den = c * sxx - sx * sx;
        if den != 0.0 { o[i] = (c * sxy - sx * sy) / den; }
    }
    o
}

/// Bars in the current run of truth: 1, 2, 3, ... while `x` holds, 0 otherwise.
fn barslastcount(x: &[f64]) -> Vec<f64> {
    let mut o = vec![0.0; x.len()];
    let mut run = 0.0;
    for (i, &v) in x.iter().enumerate() {
        if v != 0.0 { run += 1.0; o[i] = run; } else { run = 0.0; }
    }
    o
}

/// Bars needed for the running sum of `x` to reach `a`, counted back from each bar; 0 if it never does.
fn sumbars(x: &[f64], a: f64) -> Vec<f64> {
    let mut o = vec![0.0; x.len()];
    for i in 0..x.len() {
        let (mut s, mut k) = (0.0, 0usize);
        let mut j = i;
        loop {
            s += x[j];
            k += 1;
            if s >= a || j == 0 { break; }
            j -= 1;
        }
        o[i] = if s >= a { k as f64 } else { 0.0 };
    }
    o
}

/// Least-squares forecast at the last bar of a moving window: like `slope`, but the line's value.
fn forcast(x: &[f64], n: usize) -> Vec<f64> {
    let n = n.max(2);
    (0..x.len()).map(|i| {
        if i + 1 < n { return f64::NAN; }
        let (mut sx, mut sy, mut sxx, mut sxy, mut c) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (k, y) in x[i + 1 - n..=i].iter().enumerate() {
            if !y.is_finite() { continue; }
            let k = k as f64;
            sx += k; sy += y; sxx += k * k; sxy += k * y; c += 1.0;
        }
        let den = c * sxx - sx * sx;
        if den == 0.0 { f64::NAN } else { let b = (c * sxy - sx * sy) / den; (sy - b * sx) / c + b * (c - 1.0) }
    }).collect()
}

/// Deviations from the window mean, squared and summed (DEVSQ).
fn devsq(x: &[f64], n: usize) -> Vec<f64> {
    let n = n.max(1);
    (0..x.len()).map(|i| {
        if i + 1 < n { return f64::NAN; }
        let w = &x[i + 1 - n..=i];
        let m = w.iter().sum::<f64>() / n as f64;
        w.iter().map(|v| (v - m) * (v - m)).sum()
    }).collect()
}

fn ma(x: &[f64], n: usize) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    if n == 0 { return o; }
    for i in n - 1..x.len() {
        let w = &x[i + 1 - n..=i];
        if w.iter().all(|v| v.is_finite()) { o[i] = w.iter().sum::<f64>() / n as f64; }
    }
    o
}

// A period that varies bar by bar (`REF(C, BARSCOUNT(C) - ZHOUQI)`) is read as one period per bar, as
// Tongdaxin does, instead of taking the last bar's value as a constant. The `*_var` helpers below mirror
// their constant-period counterparts, so a series of one constant behaves the same either way.

/// Running sums plus a count of the bars without a value, so a window is checked in O(1).
fn prefix(x: &[f64]) -> (Vec<f64>, Vec<usize>) {
    let mut sum = vec![0.0; x.len() + 1];
    let mut bad = vec![0usize; x.len() + 1];
    for i in 0..x.len() {
        let (v, b) = if x[i].is_finite() { (x[i], 0) } else { (0.0, 1) };
        sum[i + 1] = sum[i] + v;
        bad[i + 1] = bad[i] + b;
    }
    (sum, bad)
}

/// `MA` with a period per bar, so `MA(CLOSE, BARSCOUNT(CLOSE))` is the running average of everything so
/// far, a full line.
fn ma_var(x: &[f64], n: &[f64]) -> Vec<f64> {
    let (sum, bad) = prefix(x);
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let k = n.get(i).copied().unwrap_or(f64::NAN);
        if !k.is_finite() { continue; }
        let k = k as usize;
        if k == 0 || k > i + 1 { continue; }
        let s = i + 1 - k;
        if bad[i + 1] == bad[s] { o[i] = (sum[i + 1] - sum[s]) / k as f64; }
    }
    o
}

fn ref_var(x: &[f64], n: &[f64]) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let k = match n.get(i).copied() { Some(k) if k.is_finite() => k as i64, _ => continue };
        // a negative period looks ahead, as `REF`/`REFX` do with a constant
        if let Some(j) = (i as i64).checked_sub(k) {
            if j >= 0 && (j as usize) < x.len() { o[i] = x[j as usize]; }
        }
    }
    o
}

/// A sparse table of the bar holding the window's highest (or lowest) value, ties to the later bar.
/// Each window is then answered in O(1): a variable period lets the window's start move back and forth,
/// so a running extreme cannot be carried forward.
fn sparse_index(x: &[f64], max: bool) -> Vec<Vec<usize>> {
    let len = x.len();
    let mut levels = vec![(0..len).collect::<Vec<usize>>()];
    let mut width = 1;
    while width * 2 <= len {
        let prev = levels.last().expect("a level just pushed");
        let next: Vec<usize> = (0..=len - width * 2)
            .map(|i| {
                let (a, b) = (prev[i], prev[i + width]);
                let take_b = if max { x[b] >= x[a] } else { x[b] <= x[a] };
                if take_b { b } else { a }
            })
            .collect();
        levels.push(next);
        width *= 2;
    }
    levels
}

/// The bar of the window's extreme, over the window `s..=i`.
fn window_index(table: &[Vec<usize>], x: &[f64], s: usize, i: usize, max: bool) -> usize {
    let size = i + 1 - s;
    let level = (usize::BITS - 1 - size.leading_zeros()) as usize;
    let width = 1usize << level;
    let (a, b) = (table[level][s], table[level][i + 1 - width]);
    let take_b = if max { x[b] >= x[a] } else { x[b] <= x[a] };
    if take_b { b } else { a }
}

/// The window each bar reads: its own period, clamped to the bars it has. A period of 0 or less covers
/// every bar so far, as the constant forms do. `None` where the window holds a bar without a value.
fn window_bounds(bad: &[usize], n: &[f64], i: usize) -> Option<(usize, usize)> {
    let k = n.get(i).copied().unwrap_or(f64::NAN);
    if !k.is_finite() { return None; }
    let size = if k < 1.0 { i + 1 } else { (k as usize).min(i + 1) };
    let s = i + 1 - size;
    (bad[i + 1] == bad[s]).then_some((s, size))
}

/// Max (or min) of the window ending at each bar, with that bar's own period.
fn window_var(x: &[f64], n: &[f64], max: bool) -> Vec<f64> {
    let len = x.len();
    let mut o = vec![f64::NAN; len];
    if len == 0 { return o; }
    let (_, bad) = prefix(x);
    let table = sparse_index(x, max);
    for i in 0..len {
        if let Some((s, _)) = window_bounds(&bad, n, i) { o[i] = x[window_index(&table, x, s, i, max)]; }
    }
    o
}

/// `HHVBARS` / `LLVBARS`: how many bars back the window's high (or low) sits.
fn bars_var(x: &[f64], n: &[f64], max: bool) -> Vec<f64> {
    let len = x.len();
    let mut o = vec![f64::NAN; len];
    if len == 0 { return o; }
    let (_, bad) = prefix(x);
    let table = sparse_index(x, max);
    for i in 0..len {
        if let Some((s, _)) = window_bounds(&bad, n, i) {
            o[i] = (i - window_index(&table, x, s, i, max)) as f64;
        }
    }
    o
}

fn hhv_var(x: &[f64], n: &[f64]) -> Vec<f64> { window_var(x, n, true) }

fn llv_var(x: &[f64], n: &[f64]) -> Vec<f64> { window_var(x, n, false) }

fn sum_var(x: &[f64], n: &[f64]) -> Vec<f64> {
    let (sum, bad) = prefix(x);
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let k = n.get(i).copied().unwrap_or(f64::NAN);
        if !k.is_finite() { continue; }
        // a period of 0 or less totals every bar so far; a longer window than the history stays empty
        let size = if k < 1.0 { i + 1 } else { k as usize };
        if size > i + 1 { continue; }
        let s = i + 1 - size;
        if bad[i + 1] == bad[s] { o[i] = sum[i + 1] - sum[s]; }
    }
    o
}

fn stddev_var(x: &[f64], n: &[f64], sample: bool) -> Vec<f64> {
    let (sum, bad) = prefix(x);
    let mut sq = vec![0.0; x.len() + 1];
    for i in 0..x.len() {
        sq[i + 1] = sq[i] + if x[i].is_finite() { x[i] * x[i] } else { 0.0 };
    }
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let k = n.get(i).copied().unwrap_or(f64::NAN);
        if !k.is_finite() { continue; }
        let size = k as usize;
        if size == 0 || size > i + 1 { continue; }
        let s = i + 1 - size;
        if bad[i + 1] != bad[s] { continue; }
        let m = (sum[i + 1] - sum[s]) / size as f64;
        let v = ((sq[i + 1] - sq[s]) - size as f64 * m * m).max(0.0);
        let d = if sample { size.saturating_sub(1) } else { size };
        o[i] = if d > 0 { (v / d as f64).sqrt() } else { 0.0 };
    }
    o
}

fn ema_var(x: &[f64], n: &[f64]) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    let mut e = f64::NAN;
    for i in 0..x.len() {
        let k = n.get(i).copied().unwrap_or(f64::NAN);
        if !x[i].is_finite() || !k.is_finite() || k < 1.0 { continue; }
        let a = 2.0 / (k + 1.0);
        e = if e.is_nan() { x[i] } else { e + a * (x[i] - e) };
        o[i] = e;
    }
    o
}

fn sma_var(x: &[f64], n: &[f64], m: &[f64]) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    let mut y = f64::NAN;
    for i in 0..x.len() {
        let k = n.get(i).copied().unwrap_or(f64::NAN);
        let w = m.get(i).copied().unwrap_or(f64::NAN);
        if !x[i].is_finite() || !k.is_finite() || !w.is_finite() || k < 1.0 { continue; }
        y = if y.is_nan() { x[i] } else { (w * x[i] + (k - w) * y) / k };
        o[i] = y;
    }
    o
}

fn wma_var(x: &[f64], n: &[f64]) -> Vec<f64> {
    let (sum, bad) = prefix(x);
    // Σ (bar + 1) * value, so the oldest bar of a window can carry weight 1 wherever the window starts
    let mut weighted = vec![0.0; x.len() + 1];
    for i in 0..x.len() {
        weighted[i + 1] = weighted[i] + if x[i].is_finite() { (i + 1) as f64 * x[i] } else { 0.0 };
    }
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let k = n.get(i).copied().unwrap_or(f64::NAN);
        if !k.is_finite() { continue; }
        let size = k as usize;
        if size == 0 || size > i + 1 { continue; }
        let s = i + 1 - size;
        if bad[i + 1] != bad[s] { continue; }
        let den = (size * (size + 1) / 2) as f64;
        o[i] = ((weighted[i + 1] - weighted[s]) - s as f64 * (sum[i + 1] - sum[s])) / den;
    }
    o
}

fn ema(x: &[f64], n: usize) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    if n == 0 { return o; }
    let k = 2.0 / (n as f64 + 1.0);
    let mut e = f64::NAN;
    for (i, &v) in x.iter().enumerate() {
        if !v.is_finite() { continue; }
        e = if e.is_nan() { v } else { e + k * (v - e) };
        o[i] = e;
    }
    o
}

fn sma(x: &[f64], n: usize, m: f64) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    if n == 0 { return o; }
    let mut y = f64::NAN;
    for (i, &v) in x.iter().enumerate() {
        if !v.is_finite() { continue; }
        y = if y.is_nan() { v } else { (m * v + (n as f64 - m) * y) / n as f64 };
        o[i] = y;
    }
    o
}

/// The `PERIOD` code of the bars on screen: 0/1/2/3/4 for 1/5/15/30/60 minutes, 5 daily, 6 weekly,
/// 7 monthly, and 8 for any other intraday span (Tongdaxin's "multi-minute").
fn period_code(b: &[Bar]) -> u8 {
    let mut gaps: Vec<i64> = b.windows(2).map(|w| (w[1].t - w[0].t) / 60_000).filter(|d| *d > 0).collect();
    gaps.sort_unstable();
    let m = gaps.get(gaps.len() / 2).copied().unwrap_or(1440);
    match m {
        0..=1 => 0,
        2..=5 => 1,
        6..=15 => 2,
        16..=30 => 3,
        31..=60 => 4,
        1440 => 5,
        10080 => 6,
        43_200..=44_640 => 7,
        _ => 8,
    }
}

/// CCI(N), the typical price's distance from its mean in mean deviations.
fn cci(h: &[f64], l: &[f64], c: &[f64], n: usize) -> Vec<f64> {
    let typ: Vec<f64> = h.iter().zip(l).zip(c).map(|((h, l), c)| (h + l + c) / 3.0).collect();
    let (avg, dev) = (ma(&typ, n), avedev(&typ, n));
    typ.iter().zip(&avg).zip(&dev)
        .map(|((t, a), d)| if *d > 0.0 { (t - a) / (0.015 * d) } else { f64::NAN })
        .collect()
}

/// The RSI of `n` bars: the share of the moves that were up, smoothed with SMA(…, n, 1).
fn rsi(c: &[f64], n: usize) -> Vec<f64> {
    let ch: Vec<f64> = c.iter().zip(ref_(c, 1)).map(|(a, b)| a - b).collect();
    let up: Vec<f64> = ch.iter().map(|d| if d.is_finite() && *d > 0.0 { *d } else if d.is_finite() { 0.0 } else { f64::NAN }).collect();
    let abs: Vec<f64> = ch.iter().map(|d| d.abs()).collect();
    let (u, a) = (sma(&up, n, 1.0), sma(&abs, n, 1.0));
    u.iter().zip(&a).map(|(u, a)| if *a > 0.0 { u / a * 100.0 } else { f64::NAN }).collect()
}

/// The K line of KDJ(N,3,3); its D and J lines are SMA(K,3,1) and 3K-2D.
fn kdj(h: &[f64], l: &[f64], c: &[f64], n: usize) -> Vec<f64> {
    let (hh, ll) = (hhv(h, n as i64), llv(l, n as i64));
    let rsv: Vec<f64> = c.iter().zip(&hh).zip(&ll)
        .map(|((c, h), l)| if h > l { (c - l) / (h - l) * 100.0 } else { f64::NAN })
        .collect();
    sma(&rsv, 3, 1.0)
}

/// OBV: running volume, added on up bars and subtracted on down bars.
fn obv(c: &[f64], v: &[f64]) -> Vec<f64> {
    let mut o = vec![f64::NAN; c.len()];
    let mut run = 0.0;
    for i in 0..c.len() {
        if !c[i].is_finite() || !v[i].is_finite() { continue; }
        if i > 0 && c[i - 1].is_finite() {
            if c[i] > c[i - 1] { run += v[i]; } else if c[i] < c[i - 1] { run -= v[i]; }
        }
        o[i] = run;
    }
    o
}

/// BBI: the average of the 3, 6, 12 and 24 bar moving averages.
fn bbi(c: &[f64]) -> Vec<f64> {
    let (m3, m6, m12, m24) = (ma(c, 3), ma(c, 6), ma(c, 12), ma(c, 24));
    (0..c.len()).map(|i| (m3[i] + m6[i] + m12[i] + m24[i]) / 4.0).collect()
}

fn wma(x: &[f64], n: usize) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    if n == 0 { return o; }
    let den = (n * (n + 1) / 2) as f64;
    for i in n - 1..x.len() {
        let w = &x[i + 1 - n..=i];
        if w.iter().all(|v| v.is_finite()) { o[i] = w.iter().enumerate().map(|(j, v)| v * (j + 1) as f64).sum::<f64>() / den; }
    }
    o
}

fn dma(x: &[f64], a: &[f64]) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    let mut y = f64::NAN;
    for i in 0..x.len() {
        if !x[i].is_finite() || !a[i].is_finite() { continue; }
        y = if y.is_nan() { x[i] } else { a[i] * x[i] + (1.0 - a[i]) * y };
        o[i] = y;
    }
    o
}

/// SAR(N,S,M): the parabolic stop and reverse. S and M are the step and the ceiling of the
/// acceleration factor, in percent (2, 20); N does not change a value the chart can see.
fn sar(h: &[f64], l: &[f64], s: f64, m: f64) -> Vec<f64> {
    let mut o = vec![f64::NAN; h.len()];
    let step = (s / 100.0).max(0.0);
    let cap = (m / 100.0).max(step);
    let (mut up, mut af) = (true, step);
    let (mut ep, mut cur) = (f64::NAN, f64::NAN);
    for i in 0..h.len() {
        if !h[i].is_finite() || !l[i].is_finite() { continue; }
        if ep.is_nan() { ep = h[i]; cur = l[i]; o[i] = cur; continue; }
        let prev = |k: usize| i.saturating_sub(k);
        let mut next = cur + af * (ep - cur);
        if up {
            next = next.min(l[prev(1)]).min(l[prev(2)]);
            if l[i] < next {
                up = false;
                next = ep;
                ep = l[i];
                af = step;
            } else if h[i] > ep {
                ep = h[i];
                af = (af + step).min(cap);
            }
        } else {
            next = next.max(h[prev(1)]).max(h[prev(2)]);
            if h[i] > next {
                up = true;
                next = ep;
                ep = h[i];
                af = step;
            } else if l[i] < ep {
                ep = l[i];
                af = (af + step).min(cap);
            }
        }
        cur = next;
        o[i] = cur;
    }
    o
}

fn ref_(x: &[f64], n: i64) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let j = i as i64 - n;
        if j >= 0 && (j as usize) < x.len() { o[i] = x[j as usize]; }
    }
    o
}

fn hhv(x: &[f64], n: i64) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let s = if n <= 0 { 0 } else { (i as i64 - n + 1).max(0) as usize };
        let w = &x[s..=i];
        if w.iter().all(|v| v.is_finite()) { o[i] = w.iter().copied().fold(f64::MIN, f64::max); }
    }
    o
}

fn llv(x: &[f64], n: i64) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let s = if n <= 0 { 0 } else { (i as i64 - n + 1).max(0) as usize };
        let w = &x[s..=i];
        if w.iter().all(|v| v.is_finite()) { o[i] = w.iter().copied().fold(f64::MAX, f64::min); }
    }
    o
}

fn hhvbars(x: &[f64], n: i64) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let s = if n <= 0 { 0 } else { (i as i64 - n + 1).max(0) as usize };
        let w = &x[s..=i];
        if w.iter().all(|v| v.is_finite()) {
            let m = w.iter().copied().fold(f64::MIN, f64::max);
            // how many bars back the window's high sits, as Tongdaxin reads it
            o[i] = (i - s) as f64 - w.iter().rposition(|v| *v == m).unwrap_or(0) as f64;
        }
    }
    o
}

fn llvbars(x: &[f64], n: i64) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let s = if n <= 0 { 0 } else { (i as i64 - n + 1).max(0) as usize };
        let w = &x[s..=i];
        if w.iter().all(|v| v.is_finite()) {
            let m = w.iter().copied().fold(f64::MAX, f64::min);
            // how many bars back the window's low sits, as Tongdaxin reads it
            o[i] = (i - s) as f64 - w.iter().rposition(|v| *v == m).unwrap_or(0) as f64;
        }
    }
    o
}

fn sum(x: &[f64], n: i64) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    let mut run = 0.0;
    for i in 0..x.len() {
        if n <= 0 {
            if x[i].is_finite() { run += x[i]; }
            o[i] = run;
        } else {
            let s = (i as i64 - n + 1).max(0) as usize;
            let w = &x[s..=i];
            if i + 1 >= n as usize && w.iter().all(|v| v.is_finite()) { o[i] = w.iter().sum(); }
        }
    }
    o
}

fn count(x: &[f64], n: i64) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    let mut run = 0.0;
    for i in 0..x.len() {
        if n <= 0 {
            if x[i] != 0.0 { run += 1.0; }
            o[i] = run;
        } else {
            let s = (i as i64 - n + 1).max(0) as usize;
            if i + 1 >= n as usize { o[i] = x[s..=i].iter().filter(|v| **v != 0.0).count() as f64; }
        }
    }
    o
}

fn every(x: &[f64], n: i64) -> Vec<f64> {
    let mut o = vec![0.0; x.len()];
    if n <= 0 { return o; }
    for i in (n as usize - 1)..x.len() {
        o[i] = x[i + 1 - n as usize..=i].iter().all(|v| *v != 0.0) as u8 as f64;
    }
    o
}

fn exist(x: &[f64], n: i64) -> Vec<f64> {
    let mut o = vec![0.0; x.len()];
    if n <= 0 { return o; }
    for i in (n as usize - 1)..x.len() {
        o[i] = x[i + 1 - n as usize..=i].iter().any(|v| *v != 0.0) as u8 as f64;
    }
    o
}

fn stddev(x: &[f64], n: usize, sample: bool) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    if n == 0 { return o; }
    for i in n - 1..x.len() {
        let w = &x[i + 1 - n..=i];
        if !w.iter().all(|v| v.is_finite()) { continue; }
        let m = w.iter().sum::<f64>() / n as f64;
        let v = w.iter().map(|v| (v - m).powi(2)).sum::<f64>();
        // a one-bar window has no sample spread: Tongdaxin gives 0 (not a missing value), so
        // `STD(X,1)` in a formula with default parameters still draws instead of leaving a gap
        let d = if sample { n.saturating_sub(1) } else { n };
        o[i] = if d > 0 { (v / d as f64).sqrt() } else { 0.0 };
    }
    o
}

fn avedev(x: &[f64], n: usize) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    if n == 0 { return o; }
    for i in n - 1..x.len() {
        let w = &x[i + 1 - n..=i];
        if !w.iter().all(|v| v.is_finite()) { continue; }
        let m = w.iter().sum::<f64>() / n as f64;
        o[i] = w.iter().map(|v| (v - m).abs()).sum::<f64>() / n as f64;
    }
    o
}

/// Running count of the bars that are not zero, for `COUNT` / `EVERY` / `EXIST` windows that vary.
fn prefix_true(x: &[f64]) -> Vec<usize> {
    let mut c = vec![0usize; x.len() + 1];
    for i in 0..x.len() { c[i + 1] = c[i] + (x[i] != 0.0) as usize; }
    c
}

fn count_var(x: &[f64], n: &[f64]) -> Vec<f64> {
    let c = prefix_true(x);
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let k = n.get(i).copied().unwrap_or(f64::NAN);
        if !k.is_finite() { continue; }
        // a period of 0 or less counts every bar so far; a longer window than the history stays empty
        let size = if k < 1.0 { i + 1 } else { k as usize };
        if size > i + 1 { continue; }
        o[i] = (c[i + 1] - c[i + 1 - size]) as f64;
    }
    o
}

fn every_var(x: &[f64], n: &[f64], every: bool) -> Vec<f64> {
    let c = prefix_true(x);
    let mut o = vec![0.0; x.len()];
    for i in 0..x.len() {
        let k = n.get(i).copied().unwrap_or(f64::NAN);
        if !k.is_finite() || k < 1.0 { continue; }
        let size = k as usize;
        if size > i + 1 { continue; }
        let t = c[i + 1] - c[i + 1 - size];
        o[i] = if every { t == size } else { t > 0 } as u8 as f64;
    }
    o
}

fn avedev_var(x: &[f64], n: &[f64]) -> Vec<f64> {
    let mut o = vec![f64::NAN; x.len()];
    for i in 0..x.len() {
        let k = n.get(i).copied().unwrap_or(f64::NAN);
        if !k.is_finite() { continue; }
        let size = k as usize;
        if size == 0 || size > i + 1 { continue; }
        let w = &x[i + 1 - size..=i];
        if !w.iter().all(|v| v.is_finite()) { continue; }
        let m = w.iter().sum::<f64>() / size as f64;
        o[i] = w.iter().map(|v| (v - m).abs()).sum::<f64>() / size as f64;
    }
    o
}

fn cross(a: &[f64], b: &[f64]) -> Vec<f64> {
    let mut o = vec![0.0; a.len()];
    for i in 1..a.len() {
        o[i] = (a[i - 1] <= b[i - 1] && a[i] > b[i]) as u8 as f64;
    }
    o
}

fn longcross(a: &[f64], b: &[f64], n: usize) -> Vec<f64> {
    let mut o = vec![0.0; a.len()];
    for i in 1..a.len() {
        let below = i >= n && (i - n..i).all(|j| a[j] < b[j]);
        o[i] = (below && a[i] > b[i]) as u8 as f64;
    }
    o
}

fn barslast(c: &[f64]) -> Vec<f64> {
    let mut o = vec![0.0; c.len()];
    let mut last: Option<usize> = None;
    for i in 0..c.len() {
        if c[i] != 0.0 { last = Some(i); }
        o[i] = last.map_or(0.0, |j| (i - j) as f64);
    }
    o
}

fn barssince(c: &[f64]) -> Vec<f64> {
    let mut o = vec![0.0; c.len()];
    let mut first: Option<usize> = None;
    for i in 0..c.len() {
        if first.is_none() && c[i] != 0.0 { first = Some(i); }
        o[i] = first.map_or(0.0, |j| (i - j) as f64);
    }
    o
}

fn bars_count(x: &[f64]) -> Vec<f64> {
    let mut o = vec![0.0; x.len()];
    let mut first: Option<usize> = None;
    for i in 0..x.len() {
        if first.is_none() && x[i].is_finite() { first = Some(i); }
        o[i] = first.map_or(0.0, |j| (i - j + 1) as f64);
    }
    o
}

fn filter(c: &[f64], n: usize) -> Vec<f64> {
    let mut o = vec![0.0; c.len()];
    let mut last: Option<usize> = None;
    for i in 0..c.len() {
        if c[i] != 0.0 && last.is_none_or(|j| i - j >= n) { o[i] = 1.0; last = Some(i); }
    }
    o
}

fn backset(c: &[f64], n: usize) -> Vec<f64> {
    let mut o = vec![0.0; c.len()];
    for i in 0..c.len() {
        if c[i] != 0.0 {
            let s = i.saturating_sub(n.saturating_sub(1));
            for x in &mut o[s..=i] { *x = 1.0; }
        }
    }
    o
}

fn valuewhen(c: &[f64], x: &[f64]) -> Vec<f64> {
    let mut o = vec![f64::NAN; c.len()];
    let mut v = f64::NAN;
    for i in 0..c.len() {
        if c[i] != 0.0 && x[i].is_finite() { v = x[i]; }
        o[i] = v;
    }
    o
}

fn nday(x: &[f64], n: usize, up: bool) -> Vec<f64> {
    let mut o = vec![0.0; x.len()];
    if n == 0 { return o; }
    let mut run = 0;
    for i in 0..x.len() {
        let ok = i > 0 && x[i].is_finite() && x[i - 1].is_finite() && if up { x[i] > x[i - 1] } else { x[i] < x[i - 1] };
        run = if ok { run + 1 } else { 0 };
        o[i] = (run >= n) as u8 as f64;
    }
    o
}

fn consecutive(c: &[f64], n: usize) -> Vec<f64> {
    let mut o = vec![0.0; c.len()];
    if n == 0 { return o; }
    let mut run = 0;
    for i in 0..c.len() {
        run = if c[i] != 0.0 { run + 1 } else { 0 };
        o[i] = (run >= n) as u8 as f64;
    }
    o
}

// ---------------------------------------------------------------------- colors

fn named_color(s: &str) -> Option<String> {
    Some(match s {
        "COLORRED" => "#ff4d4d", "COLORGREEN" => "#26c281", "COLORBLUE" => "#4d79ff",
        "COLORWHITE" => "#ffffff", "COLORYELLOW" => "#ffd54d", "COLORMAGENTA" => "#ff4dff",
        "COLORCYAN" => "#4dffff", "COLORORANGE" => "#ff9f40", "COLORBROWN" => "#a0522d",
        "COLORGRAY" => "#808080", "COLORLIGRAY" | "COLORLIGHTGRAY" => "#b0b0b0",
        "COLORLIRED" => "#ff9999", "COLORLIBLUE" => "#99b3ff", "COLORLIGREEN" => "#99e6c8",
        "COLORLIGYELLOW" => "#ffe680", "COLORLIGWHITE" => "#f2f2f2",
        _ => return None,
    }.to_string())
}

/// `COLOR00FF00`: six hex digits, BBGGRR as Tongdaxin writes them.
fn hex_color(s: &str) -> Option<String> {
    if s.len() != 6 { return None; }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(format!("#{:02x}{:02x}{:02x}", v & 0xff, (v >> 8) & 0xff, (v >> 16) & 0xff))
}

fn rgb(args: &[Expr]) -> Option<String> {
    let mut v = [0u8; 3];
    for (i, a) in args.iter().take(3).enumerate() {
        let EK::Num(n) = &a.k else { return None };
        v[i] = n.clamp(0.0, 255.0) as u8;
    }
    Some(format!("#{:02x}{:02x}{:02x}", v[0], v[1], v[2]))
}

impl Shape {
    /// The price values a shape draws at, for a pane's auto-scale. Fixed text / numbers do not set the scale.
    pub fn values(&self, out: &mut Vec<f64>) {
        let add = |v: &[f64], out: &mut Vec<f64>| out.extend(v.iter().copied().filter(|v| v.is_finite()));
        match self {
            Shape::Stick { p1, p2, .. } | Shape::Segment { p1, p2, .. } => { add(p1, out); add(p2, out); }
            Shape::Band { a, b, .. } => { add(a, out); add(b, out); }
            Shape::Text { at, .. } | Shape::Number { at, .. } | Shape::Icon { at, .. } | Shape::Polyline { at, .. } => add(at, out),
            Shape::Slope { price, .. } => add(price, out),
            Shape::FixedText { .. } | Shape::FixedNumber { .. } | Shape::Backdrop { .. } | Shape::RectRel { .. } => {}
        }
    }
}

// ---------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(n: usize) -> Vec<Bar> {
        (0..n).map(|i| {
            let x = i as f64;
            Bar { t: i as i64 * 60_000, o: 100.0 + x, h: 101.0 + x, l: 99.0 + x, c: 100.0 + x, vol: 2.0, ..Default::default() }
        }).collect()
    }

    fn run(src: &str, n: usize) -> Out {
        Tdx::parse(src, "x").unwrap().run(&bars(n))
    }

    #[test]
    fn a_cross_period_reference_reads_the_higher_period_bars() {
        // 1970-01-05 was a Monday: two full weeks, one bar a day, all in January
        let day = 86_400_000i64;
        let bars: Vec<Bar> = (0..14).map(|i| {
            let x = i as f64;
            Bar { t: (4 + i) * day, o: 100.0 + x, h: 101.0 + x, l: 99.0 + x, c: 100.0 + x, vol: 2.0, ..Default::default() }
        }).collect();
        let o = Tdx::parse("WO:O#WEEK;\nWH:H#WEEK;\nWL:L#WEEK;\nWC:C#WEEK;\nWV:V#WEEK;\nMO:O#MONTH;", "x").unwrap().run(&bars);
        assert_eq!(o.err, None);
        let v = |k: usize, i: usize| o.plots[k].vals[i];
        assert_eq!((v(0, 0), v(0, 6), v(0, 7)), (100.0, 100.0, 107.0), "weekly open is the week's first bar");
        assert_eq!((v(1, 3), v(1, 13)), (107.0, 114.0), "weekly high is the week's highest high");
        assert_eq!((v(2, 0), v(2, 13)), (99.0, 106.0), "weekly low is the week's lowest low");
        assert_eq!((v(3, 2), v(3, 9)), (106.0, 113.0), "weekly close is the week's last bar");
        assert_eq!(v(4, 0), 14.0, "weekly volume sums the week's bars");
        assert_eq!(v(5, 12), 100.0, "one month covers the whole window, so every bar reads its open");
        assert!(Tdx::parse("A:C#FORTNIGHT;", "x").is_err(), "an unknown period is an error, not silently nothing");
    }

    #[test]
    fn copied_formula_helpers_and_missing_crypto_data() {
        // AND/OR/NOT as calls, XMA, a chips gap, a rectangle, FORCAST/SUMBARS/BARSLASTCOUNT
        let o = run("A:AND(C>O, V>0);\nB:OR(A, NOT(A));\nX:XMA(C,5);\nW:WINNER(C);\nDRAWRECTREL(0,0,100,100);\nF:FORCAST(C,5);\nS:SUMBARS(V,1000);\nBC:BARSLASTCOUNT(C>O);", 30);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 7, "the rectangle paints nothing");
        assert!(o.shapes.iter().any(|s| matches!(s.shape, Shape::RectRel { .. })), "DRAWRECTREL paints a rectangle");
        assert!(o.plots.iter().all(|p| !p.title.is_empty()));
        assert_eq!(o.plots[1].vals[29], 1.0, "OR(A,NOT(A)) is always true");
        assert!(o.plots[3].vals[29].is_nan(), "WINNER has no crypto value");
    }

    #[test]
    fn a_copied_tongdaxin_main_formula_runs() {
        // board names, REFDATE, SLOPE, the PLOYLINE spelling and DRAWSL: none may stop the formula
        let o = run("Z:=STRCAT(HYBLOCK,' ');\nM:=MA(C,5);\nS:SLOPE(M,3);\nR:REFDATE(M,DATE);\nPLOYLINE(1,M);\nDRAWSL(ISLASTBAR,M,1,10,1);", 30);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 2);
        assert!(o.plots[0].vals[29].is_finite(), "SLOPE over 3 bars");
        assert!(o.plots[1].vals[29].is_finite() && o.plots[1].vals[28].is_finite(), "REFDATE keeps the line");
        assert_eq!(o.shapes.len(), 2, "the polyline plus the DRAWSL slope line");
    }

    #[track_caller]
    fn near(got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-9 || (g.is_nan() && w.is_nan()), "{g} vs {w}");
        }
    }


    #[test]
    fn slope_takes_a_per_bar_period() {
        // `SLOPE(C, BARSCOUNT(C)-1)` grows its window with the history: every bar after the first has
        // a slope, not just the last two where a constant (last-bar) window happens to fit
        let o = run("A:SLOPE(C,BARSCOUNT(C)-1);", 10);
        assert_eq!(o.err, None);
        let v = &o.plots[0].vals;
        assert!(v[0].is_nan(), "one bar has no spread to fit a line through");
        assert!(v[1..].iter().all(|x| x.is_finite()), "{v:?}");
    }

    #[test]
    fn the_linear_regression_deviation_line_covers_every_bar() {
        // the bundled 线性回归偏离 formula: N grows with the bars, so the deviation must exist on every
        // bar after the first two (one bar has no slope, two have no sample deviation)
        let src = "N:=BARSCOUNT(C)-1;\nOHLC4:=(O+H+L+C)/4;\nSL:=SLOPE(OHLC4,N);\nAVG:=MA(OHLC4,N);\nB:=(N+1)/2;\nREG:=AVG+(N-B)*SL;\nVSTD:=STD(OHLC4,N);\nDEV:(C-REG)/VSTD;";
        let o = run(src, 40);
        assert_eq!(o.err, None);
        let v = &o.plots[0].vals;
        assert_eq!(v.iter().filter(|x| x.is_nan()).count(), 2, "{v:?}");
        assert!(v[2..].iter().all(|x| x.is_finite()), "{v:?}");
    }

    #[test]
    fn ma_takes_a_per_bar_period() {
        // `MA(C, BARSCOUNT(C))` averages everything so far: the running average, valid from the first bar
        let o = run("B:BARSCOUNT(C);\nA:MA(C,B);", 4);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[1].vals, [100.0, 100.5, 101.0, 101.5]);
        // a window that does not reach back far enough yet stays empty, like the constant-period form
        let o = run("A:MA(C,BARSCOUNT(C)-2);", 4);
        assert!(o.plots[0].vals[..2].iter().all(|v| v.is_nan()));
        assert_eq!(o.plots[0].vals[2..], [102.0, 102.5]);
    }

    #[test]
    fn window_functions_take_a_per_bar_period() {
        // closes are 100..104, highs 101..105, lows 99..103; `BARSCOUNT(C)` is 1..n
        let o = run("A:HHV(H,BARSCOUNT(C));\nB:LLV(L,BARSCOUNT(C));", 5);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].vals, [101.0, 102.0, 103.0, 104.0, 105.0]);
        assert_eq!(o.plots[1].vals, [99.0, 99.0, 99.0, 99.0, 99.0]);
        // REF with the bar's own offset reads a fixed bar back
        let o = run("A:REF(C,BARSCOUNT(C)-1);", 4);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].vals, [100.0, 100.0, 100.0, 100.0]);
        // SUM totals everything so far when the period is the bar count
        let o = run("A:SUM(C,BARSCOUNT(C));", 5);
        assert_eq!(o.plots[0].vals, [100.0, 201.0, 303.0, 406.0, 510.0]);
        // STD over everything so far: one bar has no sample spread, which Tongdaxin reads as 0
        let o = run("A:STD(C,BARSCOUNT(C));", 4);
        assert_eq!(o.plots[0].vals[0], 0.0);
        let want = [0.5f64.sqrt(), 1.0, (5.0f64 / 3.0).sqrt()];
        for (got, want) in o.plots[0].vals[1..].iter().zip(want) { assert!((got - want).abs() < 1e-12, "{got} vs {want}"); }
        // a window longer than the history still has no value, as with a constant period
        let o = run("K:SUM(C,BARSCOUNT(C)+1);\nL:STD(C,BARSCOUNT(C)+1);\nM:MA(C,BARSCOUNT(C)+1);", 4);
        for p in &o.plots { assert!(p.vals.iter().all(|v| v.is_nan()), "{}", p.title); }
    }

    #[test]
    fn more_window_functions_take_a_per_bar_period() {
        // closes are 100..104, highs 101..105, lows 99..103
        let o = run("A:COUNT(C>102,BARSCOUNT(C));\nB:EVERY(C>99,BARSCOUNT(C));\nD:EXIST(C>102,BARSCOUNT(C));", 5);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].vals, [0.0, 0.0, 0.0, 1.0, 2.0]);
        assert_eq!(o.plots[1].vals, [1.0; 5]);
        assert_eq!(o.plots[2].vals, [0.0, 0.0, 0.0, 1.0, 1.0]);
        // HHVBARS / LLVBARS count the bars back to the window's extreme
        let o = run("A:HHVBARS(H,BARSCOUNT(C));\nB:LLVBARS(L,BARSCOUNT(C));", 5);
        assert_eq!(o.plots[0].vals, [0.0; 5]);
        assert_eq!(o.plots[1].vals, [0.0, 1.0, 2.0, 3.0, 4.0]);
        // a constant period reads the same way: a rising low waits at the window's first bar
        let o = run("A:LLVBARS(L,4);", 4);
        assert_eq!(o.plots[0].vals, [0.0, 1.0, 2.0, 3.0]);
        // spread and deviation over everything so far
        let o = run("A:STDP(C,BARSCOUNT(C));\nB:VAR(C,BARSCOUNT(C));\nD:VARP(C,BARSCOUNT(C));\nE:AVEDEV(C,BARSCOUNT(C));", 4);
        near(&o.plots[0].vals, &[0.0, 0.5, (2.0f64 / 3.0).sqrt(), 1.118033988749895]);
        near(&o.plots[1].vals, &[0.0, 0.5, 1.0, 5.0 / 3.0]);
        near(&o.plots[2].vals, &[0.0, 0.25, 2.0 / 3.0, 1.25]);
        near(&o.plots[3].vals, &[0.0, 0.5, 2.0 / 3.0, 1.0]);
        // averages whose smoothing follows the bar count
        let o = run("A:EMA(C,BARSCOUNT(C));\nB:SMA(C,BARSCOUNT(C),1);\nD:WMA(C,BARSCOUNT(C));", 4);
        near(&o.plots[0].vals, &[100.0, 302.0 / 3.0, 304.0 / 3.0, 102.0]);
        near(&o.plots[1].vals, &[100.0, 100.5, 101.0, 101.5]);
        near(&o.plots[2].vals, &[100.0, 302.0 / 3.0, 608.0 / 6.0, 102.0]);
    }

    #[test]
    fn assignment_accepts_line_modifiers() {
        // Tongdaxin allows `X:=(A+B)/2,LINETHICK3;`; the modifiers are dropped, not a syntax error.
        let o = run("A:=(C+H)/2,LINETHICK3;
B:A,COLORRED;", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 1, "an assignment draws nothing; only B is a plot");
        assert_eq!(o.plots[0].vals[5], 105.5, "A=(C+H)/2 at bar 5");
    }

    #[test]
    fn ma_ref_and_output() {
        let o = run("A:MA(C,3);\nB:REF(C,2);", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 2);
        assert!(o.plots[0].vals[..2].iter().all(|v| v.is_nan()));
        assert_eq!(o.plots[0].vals[2..], [101.0, 102.0, 103.0, 104.0]);
        assert_eq!(o.plots[1].vals[2..], [100.0, 101.0, 102.0, 103.0]);
    }

    #[test]
    fn a_full_width_percent_rides_in_a_plot_name() {
        // copied formulas name a line 换手％: the full-width sign is part of the label, not an operator
        let o = run("换手％: VOL/CAPITAL*100,COLORGREEN,NODRAW;", 8);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].title, "换手％");
        assert!(o.plots[0].nodraw);
    }

    #[test]
    fn a_full_width_yen_rides_in_a_plot_name() {
        // copied formulas use ￥① as a variable: the full-width currency sign belongs to the name
        let o = run("￥①:IF(C>O,60,0),LINETHICK3,COLORGRAY;", 8);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].title, "￥①");
    }

    #[test]
    fn line_thickness_rides_on_the_plot() {
        // the last line of 新主力露底答: LINETHICK4 must reach the painter, not stop at the parser
        let o = run("背离强度底:IF(VALUEWHEN(MACD<0,ABS(MACD)*1000/C)>100,100,VALUEWHEN(MACD<0,ABS(MACD)*1000/C)),COLORGREEN,LINETHICK4;", 12);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 1);
        assert_eq!(o.plots[0].width, 4.0);
        assert_eq!(o.plots[0].color.as_deref(), Some("#26c281"));
        // bare plots stay the thin default; each LINETHICKn lands on its own line
        let o = run("A:MA(C,5);\nB:MA(C,10),LINETHICK2;\nC:MA(C,20),LINETHICK7;", 8);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.iter().map(|p| p.width).collect::<Vec<_>>(), [1.0, 2.0, 7.0]);
    }

    #[test]
    fn a_bare_function_call_draws_a_line() {
        // Tongdaxin plots a bare call: IF(cond, value, DRAWNULL) is a two-colour line
        let o = run("PMA:MA(C,5),NODRAW;\nIF(PMA>REF(PMA,1),PMA,DRAWNULL),COLORRED;\nIF(PMA<REF(PMA,1),PMA,DRAWNULL),COLORGREEN;", 8);
        assert_eq!(o.err, None);
        // NODRAW draws nothing but keeps its name and values for the legend
        assert_eq!(o.plots.len(), 3);
        assert!(o.plots[0].nodraw && o.plots[0].title == "PMA" && o.plots[0].vals[7].is_finite());
        assert!(!o.plots[1].nodraw && !o.plots[2].nodraw);
        assert_eq!(o.plots[1].color.as_deref(), Some("#ff4d4d"));
        assert_eq!(o.plots[2].color.as_deref(), Some("#26c281"));
        // the two drawn lines never light up on the same bar
        let both = o.plots[1].vals.iter().zip(&o.plots[2].vals).filter(|(a, b)| a.is_finite() && b.is_finite()).count();
        assert_eq!(both, 0);
    }

    #[test]
    fn macd_kdj_boll_parse_and_run() {
        for (name, src) in [
            ("MACD", "DIF:EMA(CLOSE,12)-EMA(CLOSE,26);\nDEA:EMA(DIF,9);\nMACD:(DIF-DEA)*2,COLORSTICK;"),
            ("KDJ", "RSV:=(CLOSE-LLV(LOW,9))/(HHV(HIGH,9)-LLV(LOW,9))*100;\nK:SMA(RSV,3,1);\nD:SMA(K,3,1);\nJ:3*K-2*D;"),
            ("BOLL", "MID:=MA(CLOSE,20);\nUPPER:MID+2*STD(CLOSE,20);\nLOWER:MID-2*STD(CLOSE,20);"),
            ("RSI", "LC:=REF(CLOSE,1);\nRSI1:SMA(MAX(CLOSE-LC,0),6,1)/SMA(ABS(CLOSE-LC),6,1)*100;"),
        ] {
            let o = run(src, 300);
            assert_eq!(o.err, None, "{name}");
            assert!(!o.plots.is_empty(), "{name}");
            assert!(o.plots.iter().all(|p| p.vals.len() == 300), "{name}");
            assert!(o.plots.iter().any(|p| p.vals.iter().any(|v| v.is_finite())), "{name}: all empty");
        }
    }

    #[test]
    fn system_indicator_names_compute_instead_of_staying_nan() {
        // a copied formula refers to these without defining them; they must be the system values
        let o = run("A:CCI;
B:RSI;
C2:KDJ;
D:MTM;
E:OBV;
F:BBI;
G:DATE;
H:WEEKDAY;
I:PERIOD;
J:FROMOPEN;
K:DCLOSE;
L:DVOL;
M:AMO;
N:BARSTATUS;
P:CCI(14);", 40);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 15);
        for p in &o.plots {
            assert!(p.vals.iter().any(|v| v.is_finite()), "{} is still empty", p.title);
        }
        // 40 one-minute bars from the epoch: 1970-01-01 was a Thursday, DATE is YYMMDD (year - 1900)
        assert_eq!(o.plots[6].vals[0], 70_0101.0);
        assert_eq!(o.plots[7].vals[0], 4.0);
        assert_eq!(o.plots[8].vals[0], 0.0);
        assert_eq!((o.plots[13].vals[0], o.plots[13].vals[39]), (1.0, 2.0));
        // a monotone climb is a full RSI and a K near the top of its range
        assert!(o.plots[1].vals[39] > 99.0);
        assert!(o.plots[2].vals[39] > 80.0);
        assert!(o.plots[14].vals[39].is_finite(), "CCI(14) as a call");
    }

    #[test]
    fn the_liquidation_heatmap_paints_bands_and_real_liquidations() {
        // 加密独有的清算热力图：成本锚 + 杠杆清算带，强平数据点亮对应带
        let mut b = bars(200);
        for (i, x) in b.iter_mut().enumerate() {
            x.liq_long = if i == 150 { 5_000.0 } else { 0.0 };
            x.liq_short = if i == 160 { 4_000.0 } else { 0.0 };
        }
        let src = include_str!("../../assets/tdx_library/TDX技术_清算热力图.tdx");
        let o = Tdx::parse(src, "x").unwrap().run(&b);
        assert_eq!(o.err, None);
        // ten leverage bands and two real-liquidation sticks
        assert_eq!(o.shapes.len(), 12);
        assert!(matches!(&o.shapes[0].shape, Shape::Band { .. }));
        // the anchor is the volume-weighted average price: finite once its window fills
        assert_eq!(o.plots[0].title, "锚(120)");
        assert!(o.plots[0].vals[150..].iter().all(|v| v.is_finite()));
        // the 100x long band sits 1 % under the anchor
        let Shape::Band { a, b, .. } = &o.shapes[0].shape else { panic!("a band") };
        assert!((b[150] / a[150] - 0.99).abs() < 1e-9, "{} vs {}", b[150], a[150]);
        // the real-liquidation sticks fire only on their bars
        let Shape::Stick { cond, .. } = &o.shapes[10].shape else { panic!("a stick") };
        assert_eq!((cond[150], cond[151], cond[160]), (1.0, 0.0, 0.0));
        let Shape::Stick { cond, .. } = &o.shapes[11].shape else { panic!("a stick") };
        assert_eq!((cond[160], cond[150]), (1.0, 0.0));
    }

    #[test]
    fn date_uses_tongdaxins_seven_digits_so_date_guards_open() {
        // 2026-12-09: DATE is 1261209, inside the 900101..1301231 window copied formulas guard with
        // (超级龙脉太极 reads VAR1 from it; with an 8-digit DATE the guard closed, 乾A/坤A flattened and
        // the green sticks vanished)
        let day = 86_400_000i64;
        let bars: Vec<Bar> = (0..10).map(|i| Bar { t: 1_796_774_400_000 + i * day, o: 100.0, h: 101.0, l: 99.0, c: 100.0, vol: 1.0, ..Default::default() }).collect();
        let o = Tdx::parse("G:DATE;\nV1:=IF(DATE<1301231 AND DATE>900101,1,0);\nY:V1*10+40;", "x").unwrap().run(&bars);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].vals[0], 1_261_209.0);
        assert_eq!(o.plots[1].vals[0], 50.0);
    }

    #[test]
    fn point_dot_and_friends_set_the_line_style() {
        use crate::script::LineStyle::*;
        // 龙潭股穴副图 asks for POINTDOT: without it the line came out solid
        for (src, want) in [
            ("A:MA(C,5),POINTDOT;", PointDot),
            ("A:MA(C,5),DOTLINE;", DotLine),
            ("A:MA(C,5),CIRCLEDOT;", CircleDot),
            ("A:MA(C,5),CROSSDOT;", CrossDot),
            ("A:MA(C,5),COLORWHITE;", Line),
        ] {
            let o = run(src, 10);
            assert_eq!(o.err, None, "{src}");
            assert!(o.plots[0].style == want, "{src}");
        }
    }

    #[test]
    fn a_bare_macd_is_the_system_histogram() {
        // `TDX技术_新主力露底答` ends with `背离强度底:IF(VALUEWHEN(MACD<0,...))` and never defines
        // MACD, so it means the system MACD output; it used to be an all-NaN placeholder and the
        // whole line stayed empty.
        let mut b = bars(60);
        for (i, x) in b.iter_mut().enumerate() {
            x.c = 100.0 + (i as f64 * 0.7).sin() * 6.0;
            x.h = x.c + 1.0;
            x.l = x.c - 1.0;
        }
        let c: Vec<f64> = b.iter().map(|x| x.c).collect();
        let (fast, slow) = (ema(&c, 12), ema(&c, 26));
        let dif: Vec<f64> = fast.iter().zip(&slow).map(|(a, b)| a - b).collect();
        let dea = ema(&dif, 9);
        let want: Vec<f64> = dif.iter().zip(&dea).map(|(a, b)| (a - b) * 2.0).collect();
        let o = Tdx::parse("M:MACD;", "x").unwrap().run(&b);
        assert_eq!(o.err, None);
        assert!(o.plots[0].vals.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-9));
        assert!(want.iter().any(|v| *v < 0.0), "the test bars swing both ways");

        let src = "背离强度底:IF(VALUEWHEN(MACD<0,ABS(MACD)*1000/C)>100,100,VALUEWHEN(MACD<0,ABS(MACD)*1000/C)),COLORGREEN;";
        let o = Tdx::parse(src, "x").unwrap().run(&b);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 1);
        assert!(o.plots[0].vals.iter().any(|v| v.is_finite() && *v > 0.0), "the line has values");
    }

    #[test]
    fn logic_and_cross() {
        let src = "X:IF(CROSS(C,REF(C,1)),1,0);\nY:IF(C>REF(C,1) AND C>100,1,0);";
        // the test bars only rise, so C never crosses above its previous close
        let o = run(src, 5);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].vals[1..], [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(o.plots[1].vals[1..], [1.0, 1.0, 1.0, 1.0]);
        // a dip then a recovery: one cross, on the bar that rises back over the previous close
        let mut b = bars(5);
        b[2].c = 100.5;
        let o = Tdx::parse(src, "x").unwrap().run(&b);
        assert_eq!(o.plots[0].vals, [0.0, 0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn a_pasted_conditional_pair_reads_as_a_conditional_value() {
        // 增强版MACD's line lost its `IF` and kept only `(condition, price)`: it still has to load,
        // as IF(condition, price, DRAWNULL), with the NODRAW line drawing nothing
        let o = run("(C>101, H*1.3),COLOR000080,NODRAW;", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 1);
        assert!(o.plots[0].nodraw);
        assert!(o.plots[0].vals[..2].iter().all(|v| v.is_nan()), "{:?}", o.plots[0].vals);
        assert!((o.plots[0].vals[5] - 106.0 * 1.3).abs() < 1e-9);
        // a plain parenthesised expression still groups
        let o = run("A:(C+1)*2;", 3);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].vals, [202.0, 204.0, 206.0]);
    }

    #[test]
    fn a_plot_name_may_carry_a_paren_unit() {
        // TDX技术_不赚钱你找我 has `总资金(万):AMOUNT/10000`: the parens name the line, not a call
        let o = run("总资金(万):AMOUNT/10000,COLORFF00FF,NODRAW;", 3);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 1);
        assert_eq!(o.plots[0].title, "总资金(万)");
        assert!(o.plots[0].nodraw);
        // a real call still draws as before
        let o = run("DRAWICON(C>101, L, 1);", 4);
        assert_eq!(o.err, None);
        assert_eq!(o.shapes.len(), 1);
    }

    #[test]
    fn trade_signal_lines_paint_arrows_instead_of_failing() {
        // 唐奇安通道: the channel lines have to draw, so the 交易系统 signal lines and AUTOFILTER
        // must not abort the run
        let src = "{主图}\n周期高点:REF(HHV(H,3),1);\n周期低点:REF(LLV(L,3),1);\n平空开多:=HIGH>=周期高点;\n平多开空:=LOW<=周期低点;\nBUYSHORT_BUY(平空开多,LOW);\nSELL_SELLSHORT(平多开空,HIGH);\nAUTOFILTER;";
        let o = run(src, 8);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 2);
        assert!(o.plots.iter().all(|p| p.vals[3..].iter().all(|v| v.is_finite())));
        assert_eq!(o.shapes.len(), 2);
        assert!(matches!(&o.shapes[0].shape, Shape::Icon { icon: 1, color: Some(c), .. } if c == "#ff4d4d"));
        assert!(matches!(&o.shapes[1].shape, Shape::Icon { icon: 2, color: Some(c), .. } if c == "#26c281"));
        // plain BUY / SELL names work the same way
        let o = run("BUY(C>100, L);\nSELL(C>100, H);", 4);
        assert_eq!(o.err, None);
        assert_eq!(o.shapes.len(), 2);
    }

    #[test]
    fn drawings_become_shapes() {
        let o = run("DRAWTEXT(C>101, H, '买入'),COLORRED;\nSTICKLINE(C>101, O, C, 1, 0),COLORSTICK;\nDRAWICON(C>101, L, 1);\nDRAWBAND(C, RGB(255,0,0), REF(C,1), RGB(0,255,0));", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.shapes.len(), 4);
        assert!(matches!(&o.shapes[0].shape, Shape::Text { text, color, .. } if text == "买入" && color.as_deref() == Some("#ff4d4d")));
        assert!(matches!(&o.shapes[1].shape, Shape::Stick { .. }));
        assert!(matches!(&o.shapes[2].shape, Shape::Icon { icon: 1, .. }));
        assert!(matches!(&o.shapes[3].shape, Shape::Band { color: Some(c), color2: Some(Some(c2)), .. } if c == "#ff0000" && c2 == "#00ff00"));
    }

    #[test]
    fn a_named_drawing_statement_still_paints() {
        // `运钞吸筹1:STICKLINE(...)` names a drawing, it does not plot a line: the bars have to be painted
        // (this formula's gradient bars never appeared before because the name turned them into a gap)
        let o = run("V7:=H-L;
运钞吸筹1:STICKLINE(V7,0,V7,6,0),COLOR0000FF;
运钞吸筹7:STICKLINE(V7,0,V7,0,0),COLORFF99FF;", 6);
        assert_eq!(o.err, None);
        assert!(o.plots.is_empty(), "a named drawing paints, it is not a plot");
        assert_eq!(o.shapes.len(), 2);
        // COLOR0000FF is 0xBBGGRR in Tongdaxin, so that is red
        assert!(matches!(&o.shapes[0].shape, Shape::Stick { width: 6.0, color: Some(c), .. } if c == "#ff0000"));
        assert!(matches!(&o.shapes[1].shape, Shape::Stick { color: Some(c), .. } if c == "#ff99ff"));
        // the name stays bound (a gap, as it always was), so a formula that reads it later still runs
        let o = run("A:STICKLINE(C>101,0,10,3,0),COLORRED;
B:A*2;", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.shapes.len(), 1);
        assert_eq!(o.plots.len(), 1, "B is still a plot");
    }

    #[test]
    fn drawings_keep_their_place_among_the_lines() {
        // Tongdaxin paints in statement order: the chart needs every plot and drawing's position, so a
        // STICKLINE above a line is painted first (behind that line)
        let o = run("STICKLINE(C>0, 0, 10, 4, 0),COLORRED;\nA:MA(C,5);\nSTICKLINE(C>0, 5, 15, 4, 0),COLORBLUE;", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.shapes.len(), 2);
        assert_eq!((o.shapes[0].order, o.plots[0].order, o.shapes[1].order), (0, 1, 2));
    }

    #[test]
    fn a_second_dot_in_a_number_does_not_stop_the_formula() {
        // a copied formula writes STICKLINE(..., 2.1.1, 0): the width reads 2.1 and the stray .1 is
        // swallowed, so the next argument stays the fifth one (0 = solid)
        let o = run("A:MA(C,5);\nSTICKLINE(A>0,50,45,2.1.1,0),COLORCYAN;", 8);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].vals.len(), 8);
        assert!(matches!(&o.shapes[0].shape, Shape::Stick { empty: false, .. }));
    }

    #[test]
    fn a_draw_null_band_side_stays_unpainted() {
        // DRAWBAND(A, red, B, DRAWNULL): only the A > B side is filled; the other side has no colour
        let o = run("DRAWBAND(C, RGB(100,0,0), REF(C,1), DRAWNULL);", 6);
        assert_eq!(o.err, None);
        assert!(matches!(&o.shapes[0].shape, Shape::Band { color: Some(c), color2: Some(None), .. } if c == "#640000"));
    }

    #[test]
    fn a_draw_null_condition_leaves_the_stick_line_empty() {
        // 持币:(IF(C>105,C,DRAWNULL)); STICKLINE(持币,...): the gap bars carry no value and draw nothing
        let o = run("A:(IF(C>105,C,DRAWNULL))*1;\nSTICKLINE(A,50,45,2,0),COLORCYAN;", 10);
        assert_eq!(o.err, None);
        let Shape::Stick { cond, .. } = &o.shapes[0].shape else { panic!("expected a stick line") };
        assert!(cond[2].is_nan(), "a bar with no value is not drawn");
        assert_eq!(cond[6], 106.0, "a bar with a value keeps it");
    }

    #[test]
    fn sar_follows_the_trend_and_flips_on_a_break() {
        // a steady climb keeps SAR under the bars; a crash under the trend flips it above them
        let mut all: Vec<Bar> = (0..10).map(|i| {
            let x = i as f64;
            Bar { t: i as i64 * 60_000, o: 100.0 + x, h: 101.0 + x, l: 99.0 + x, c: 100.0 + x, vol: 2.0, ..Default::default() }
        }).collect();
        for i in 0..5 {
            let p = 110.0 - i as f64 * 4.0;
            all.push(Bar { t: (10 + i) as i64 * 60_000, o: p + 1.0, h: p + 1.0, l: p - 1.0, c: p, vol: 2.0, ..Default::default() });
        }
        let o = Tdx::parse("S:SAR(10,2,20);", "x").unwrap().run(&all);
        assert_eq!(o.err, None);
        let s = &o.plots[0].vals;
        assert!(s[5] < all[5].l, "a rising trend keeps SAR below the low");
        assert!(s[14] > all[14].h, "a break turns the trend and lifts SAR above the high");
    }

    #[test]
    fn a_sar_plot_draws_even_under_nodraw() {
        // NOTEXTWAVE:SAR(...),NODRAW still shows the parabolic dots in Tongdaxin
        let src = "{参数: 天数参数(2,120,4); 加速因子参数(1,120,2); 反向临界参数(1,120,20)}\nNOTEXTWAVE:SAR(天数参数,加速因子参数,反向临界参数),NODRAW;";
        let o = run(src, 12);
        assert_eq!(o.err, None);
        assert!(!o.plots[0].nodraw);
    }

    /// A plotted variable carries the values of the parameters its expression reads; hidden
    /// assignments never show, and fixed numbers or unrelated variables add no parentheses.
    #[test]
    fn plotted_variables_show_the_parameter_values_they_use() {
        let src = "{参数: N1(1,100,7); N2(1,100,25)}\nMA1:MA(CLOSE,N1);\nH:=MA(CLOSE,N2);\nBOTH:MA(CLOSE,N1)+MA(CLOSE,N2);\nFIXED:MA(CLOSE,5);\nUNUSED:MA(CLOSE,N2);";
        let t = Tdx::parse(src, "x").unwrap();
        let o = t.run(&bars(30));
        assert_eq!(o.err, None);
        assert_eq!(o.plots.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["MA1(7)", "BOTH(7,25)", "FIXED", "UNUSED(25)"]);
        // tuned values replace the defaults in the title
        let vals = std::collections::BTreeMap::from([("N1".to_string(), 10.0), ("N2".to_string(), 12.5)]);
        let o = t.run_with(&bars(30), &vals);
        assert_eq!(o.plots.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["MA1(10)", "BOTH(10,12.5)", "FIXED", "UNUSED(12.5)"]);
    }

    #[test]
    fn overlay_and_name_meta() {
        let t = Tdx::parse("{名称: 我的主图}\n{主图}\nMA5:MA(C,5);", "x").unwrap();
        assert_eq!(t.name(), "我的主图");
        assert!(t.overlay());
        let o = t.run(&bars(10));
        assert!(o.overlay);
        assert_eq!(o.name, "我的主图");
        // the manager prepends {主图}: it must not become the name
        let t = Tdx::parse("{主图}\n{名称: MACD}\nDIF:EMA(C,12);", "x").unwrap();
        assert_eq!((t.name(), t.overlay()), ("MACD", true));
        let t = Tdx::parse("{主图叠加}\nA:MA(C,5);", "x").unwrap();
        assert_eq!((t.name(), t.overlay()), ("x", true));
        assert!(overlay_line("{主图}") && overlay_line("  { overlay }  ") && !overlay_line("{名称: X}"));
    }

    #[test]
    fn errors_name_the_line() {
        let e = Tdx::parse("A:=NOPE(C,3);", "x").unwrap().run(&bars(3)).err.unwrap();
        assert!(e.contains("NOPE") && e.contains("line 1"), "{e}");
        let e = Tdx::parse("A:=MA(C;", "x").err().unwrap();
        assert!(e.contains("line 1"), "{e}");
    }

    #[test]
    fn no_future_peeking_in_ref() {
        let o = run("X:REF(C,1);", 3);
        assert!(o.plots[0].vals[0].is_nan());
        assert_eq!(o.plots[0].vals[1..], [100.0, 101.0]);
    }

    #[test]
    fn parameters_are_read_by_name() {
        // the default value is a constant the formula reads, here as the MA period
        let o = run("{参数: N1(1,10,3)}\nA:MA(C,N1);", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].vals[2..], [101.0, 102.0, 103.0, 104.0]);
        // a decimal parameter scales a plot
        let o = run("{参数: K(0.1,2.5,1.5)}\nA:C*K;", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].vals[5], 105.0 * 1.5);
        // a name written in lower case in the formula finds the upper-case parameter
        let o = run("{参数: N1(1,10,3)}\nA:MA(C,n1);", 6);
        assert_eq!(o.err, None);
    }

    #[test]
    fn tuned_parameters_override_the_defaults() {
        let t = Tdx::parse("{参数: N1(1,10,3)}\nA:MA(C,N1);", "x").unwrap();
        let b = bars(6);
        let mut v = std::collections::BTreeMap::new();
        v.insert("N1".to_string(), 5.0);
        let o = t.run_with(&b, &v);
        assert_eq!(o.err, None);
        assert!(o.plots[0].vals[..4].iter().all(|x| x.is_nan()));
        assert_eq!(o.plots[0].vals[4..], [102.0, 103.0]);
        // a name left out keeps its default
        let o = t.run_with(&b, &Default::default());
        assert_eq!(o.plots[0].vals[5], 104.0);
    }

    #[test]
    fn parameter_headers_round_trip() {
        let p = vec![
            Param { name: "N1".into(), min: 1.0, max: 10.0, def: 3.0 },
            Param { name: "N2".into(), min: 0.1, max: 2.5, def: 1.5 },
        ];
        let line = params_line(&p);
        assert_eq!(line, "{参数: N1(1,10,3); N2(0.1,2.5,1.5)}");
        assert_eq!(params_src(&format!("{line}\nA:MA(C,N1);")), Ok(p));
        assert!(param_line(&line) && param_line("  {PARAMS: N(1,2,1)}  ") && !param_line("{名称: X}"));
        assert_eq!(params_src("A:C;"), Ok(vec![]));
    }

    #[test]
    fn parameter_headers_are_not_the_name() {
        let t = Tdx::parse("{参数: N1(1,10,3)}\nA:MA(C,N1);", "x").unwrap();
        assert_eq!((t.name(), t.overlay()), ("x", false));
        let t = Tdx::parse("{主图}\n{参数: N1(1,10,3)}\n{名称: MINE}\nA:MA(C,N1);", "x").unwrap();
        assert_eq!((t.name(), t.overlay()), ("MINE", true));
    }

    #[test]
    fn bad_parameters_are_errors() {
        for (src, want) in [
            ("{参数: N1(9,1,5)}\nA:C;", "min is greater"),
            ("{参数: N1(1,10,20)}\nA:C;", "outside min..max"),
            ("{参数: N1(1,10,5); N1(1,10,5)}\nA:C;", "defined twice"),
            ("{参数: 1N(1,10,5)}\nA:C;", "not a name"),
            ("{参数: N1(1,10)}\nA:C;", "min,max,default"),
            ("{参数: N1(a,10,5)}\nA:C;", "must be numbers"),
        ] {
            let e = Tdx::parse(src, "x").err().unwrap_or_default();
            assert!(e.contains(want), "{src} -> {e}");
        }
    }

    /// The bundled Tongdaxin library: every formula parses and most of them draw on 50 bars.
    #[test]
    fn the_oi_vs_price_formula_reads_the_open_interest_column() {
        // 附加指标「OI对比价格」是 assets/indicators/oi_vs_price.ts 的通达信版：第二条线读 OI 列
        let mut b = bars(40);
        for (i, x) in b.iter_mut().enumerate() { x.oi = Some(1_000.0 + i as f64 * 10.0); }
        let src = include_str!("../../assets/tdx_library/TDX技术_OI对比价格.tdx");
        let o = Tdx::parse(src, "x").unwrap().run(&b);
        assert_eq!(o.err, None);
        let price = o.plots.iter().find(|p| p.title == "价格涨幅(24)").expect("price change line");
        let oi = o.plots.iter().find(|p| p.title == "持仓涨幅(24)").expect("open interest change line");
        // 前 24 根没有参照点，与 JS 版一样留空
        assert!(price.vals[..24].iter().all(|v| v.is_nan()) && oi.vals[..24].iter().all(|v| v.is_nan()));
        assert!((price.vals[39] - (139.0 - 115.0) / 115.0 * 100.0).abs() < 1e-9);
        assert!((oi.vals[39] - (1390.0 - 1150.0) / 1150.0 * 100.0).abs() < 1e-9);
    }

    #[test]
    fn bundled_library_mostly_runs() {
        let b = bars(50);
        let mut ok = 0;
        for (f, src) in crate::tdx_library::LIBRARY {
            if let Ok(t) = Tdx::parse(src, f) {
                if t.run(&b).err.is_none() { ok += 1; }
            }
        }
        let n = crate::tdx_library::LIBRARY.len();
        assert!(ok * 10 >= n * 9, "{ok}/{n} bundled formulas run");
    }

    /// The personal formulas synced into the bundle all parse and run; a broken file would show
    /// as an empty pane on every install after the release.
    #[test]
    fn the_personal_formulas_in_the_library_parse_and_run() {
        let b = bars(50);
        for name in ["ATR.tdx", "GMMA.tdx", "MA总均线.tdx", "TBP-STD.tdx", "TDXWAVE.tdx", "mike.tdx",
                     "三色K线黄金分.tdx", "价格百分位.tdx", "振幅.tdx", "操盘BS点.tdx", "滚动四季收益.tdx", "滚动四季阈值.tdx"] {
            let (_, src) = crate::tdx_library::LIBRARY.iter().find(|(f, _)| *f == name).unwrap_or_else(|| panic!("{name} is in the library"));
            let t = Tdx::parse(src, name).unwrap_or_else(|e| panic!("{name}: {e}"));
            let o = t.run(&b);
            assert!(o.err.is_none(), "{name}: {:?}", o.err);
        }
    }

    #[test]
    fn drawgbk_paints_a_background_instead_of_nothing() {
        let o = run("DRAWGBK(O>0,RGB(33,47,58),RGB(33,47,58),0,0,0);", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.shapes.len(), 1);
        let Shape::Backdrop { cond, top, bottom, across, div } = &o.shapes[0].shape else { panic!("DRAWGBK is a backdrop") };
        assert!(cond.iter().all(|v| *v == 1.0));
        assert_eq!((top.as_deref(), bottom.as_deref()), (Some("#212f3a"), Some("#212f3a")));
        assert!(!*across && *div == 0.0, "argument 4 = 0 runs the gradient top to bottom");
        // a background is no data value: it must not stretch the pane's scale
        let mut vals = vec![];
        o.shapes[0].shape.values(&mut vals);
        assert!(vals.is_empty());
        // the condition is kept per bar: the painter fills only the stretches where it holds
        let off = run("DRAWGBK(C>1000,RGB(1,2,3),RGB(1,2,3),0,0,0);", 6);
        let Shape::Backdrop { cond, .. } = &off.shapes[0].shape else { panic!("DRAWGBK is a backdrop") };
        assert!(cond.iter().all(|v| *v == 0.0));
        // argument 4 != 0 runs it across; DRAWGBK_DIV's 5th argument counts the segments
        let o = run("DRAWGBK_DIV(C>0,RGB(255,0,0),RGB(0,255,0),1,2);", 6);
        let Shape::Backdrop { top, bottom, across, div, .. } = &o.shapes[0].shape else { panic!("DRAWGBK_DIV is a backdrop") };
        assert_eq!((top.as_deref(), bottom.as_deref()), (Some("#ff0000"), Some("#00ff00")));
        assert!(*across && *div == 2.0, "argument 4 != 0 runs it across, argument 5 counts the segments");
    }

    /// A drawing statement never becomes a plotted line: `名称:STICKLINE(...)` in the library used to be read
    /// as a value line, so its bars were a gap and never appeared on the chart.
    #[test]
    fn no_bundled_drawing_is_read_as_a_line() {
        for (f, src) in crate::tdx_library::LIBRARY {
            let Ok(t) = Tdx::parse(src, f) else { continue };
            for st in &t.stmts {
                let Stmt::Plot { e, .. } = st else { continue };
                let EK::Call(name, args) = &e.k else { continue };
                let drawn = draw(name, args.clone(), None, 0.0, 0).ok().flatten().is_some();
                assert!(!drawn, "{f}: {name} paints, it must not be read as a line");
            }
        }
    }

    #[test]
    fn an_export_header_without_its_closing_brace_keeps_the_formula() {
        // the exporter cut `公式源码:}` off, and a `}` further down must not make the body a comment
        let o = run("{名称: HEADER}\n{公式名称: HEADER\n公式类型: 技术指标公式-其他类型\n画线方法: 副图\n\n参数精灵:无\n\nA:C;\nB:MA(C,3);", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 2, "the body after a truncated header still parses");
        // a complete header swallows its usage notes, not the code after `公式源码:}`
        let o = run("{公式名称: X\n用法注释:\n1.一条注释\n公式源码:}\nA:C;\nB:=1;{}", 6);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 1);
    }

    #[test]
    fn names_may_carry_full_width_brackets_and_symbols() {
        let o = run("【操盘线】:EMA(C,5);\n超强▲:=C>0;\n↑买:IF(超强▲,【操盘线】,DRAWNULL);", 20);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].title, "【操盘线】");
        assert_eq!(o.plots[1].title, "↑买");
        assert!(o.plots[1].vals[19].is_finite());
    }

    #[test]
    fn a_bare_condition_draws_nothing_and_a_multiplied_draw_still_paints() {
        let o = run("MA(C,5)<MA(C,10) AND C<O;\nSTICKLINE(C>O,0,C,2,0)*1,COLORRED;\nCROSS(80,RSI)*40,LINETHICK3;", 20);
        assert_eq!(o.err, None);
        assert_eq!(o.plots.len(), 1, "only the unnamed CROSS line is drawn");
        assert_eq!(o.shapes.len(), 1, "the multiplier around STICKLINE is noise");
    }

    #[test]
    fn a_name_wrapped_across_two_lines_is_one_name() {
        let o = run("立桩量:=V>REF(V,1);\nX:=IF(BARSLAST(立桩\n量)=0,1,0);", 10);
        assert_eq!(o.err, None);
        assert!(o.plots.is_empty(), "assignments only");
    }

    #[test]
    fn a_paren_pair_or_triple_reads_as_if() {
        let o = run("A:=1;\nB:(A,2,3);\nC:(A>0,C,DRAWNULL);", 4);
        assert_eq!(o.err, None);
        assert_eq!(o.plots[0].vals[3], 2.0, "(cond, x, y) is IF(cond, x, y)");
        assert_eq!(o.plots[1].vals[3], 103.0, "(cond, x) keeps the gap when the condition fails nowhere");
    }

    #[test]
    fn an_undefined_name_is_a_gap_and_a_unit_name_can_be_a_condition() {
        let o = run("X:UNKNOWNNAME+0;\n控仓(险):C>O,NODRAW;\nSTICKLINE(控仓(险),C,C+1,1,0);", 6);
        assert_eq!(o.err, None);
        assert!(o.plots[0].vals.iter().all(|v| v.is_nan()), "an unassigned name is a gap");
        assert_eq!(o.plots[1].title, "控仓(险)");
        assert_eq!(o.shapes.len(), 1, "the labelled name works as a condition");
    }

    #[test]
    fn an_empty_keyword_call_and_prose_parameters_are_tolerated() {
        let o = run("A:=COUNT(C>O,1) AND();\nH:HOUR;\nM:MINUTE;", 4);
        assert_eq!(o.err, None);
        assert!(o.plots[0].vals.iter().all(|v| *v == 0.0), "AND() with no operand is false");
        assert_eq!(o.plots[0].vals[2], 0.0, "00:02 is hour 0");
        assert_eq!(o.plots[1].vals[2], 2.0);
        let t = Tdx::parse("{参数：N=3}\nA:C;", "x").unwrap();
        assert!(t.param_list().is_empty(), "prose in a parameter comment is not a table");
    }

    /// Bulk check of a folder of copied Tongdaxin formulas: `TDX_BULK_DIR=... cargo test ... -- --ignored --nocapture`
    #[test]
    #[ignore = "needs TDX_BULK_DIR"]
    fn copied_corpus_parses_and_runs() {
        let Ok(dir) = std::env::var("TDX_BULK_DIR") else { return };
        let (mut ok, mut parse_fail, mut run_fail, mut empty) = (0, vec![], vec![], vec![]);
        let mut paths: Vec<std::path::PathBuf> = vec![];
        for e in std::fs::read_dir(&dir).expect("bulk dir").flatten() {
            let p = e.path();
            if p.is_dir() {
                paths.extend(std::fs::read_dir(&p).into_iter().flatten().flatten()
                    .map(|e| e.path()).filter(|p| p.extension().and_then(|s| s.to_str()) == Some("tdx")));
            } else if p.extension().and_then(|s| s.to_str()) == Some("tdx") {
                paths.push(p);
            }
        }
        for p in paths {
            if p.extension().and_then(|s| s.to_str()) != Some("tdx") { continue; }
            let name = p.file_stem().unwrap().to_string_lossy().to_string();
            let sub = p.parent().and_then(|x| x.file_name()).and_then(|x| x.to_str()).unwrap_or("");
            let label = format!("{sub}/{name}");
            let src = std::fs::read_to_string(&p).unwrap_or_default();
            match Tdx::parse(&src, &name) {
                Err(err) => parse_fail.push(format!("{label}\t{err}")),
                Ok(t) => {
                    let o = t.run(&bars(300));
                    match o.err {
                        Some(err) => run_fail.push(format!("{label}\t{err}")),
                        None if o.plots.is_empty() && o.shapes.is_empty() => empty.push(label),
                        None => ok += 1,
                    }
                }
            }
        }
        let total = ok + parse_fail.len() + run_fail.len() + empty.len();
        let mut report = format!(
            "TOTAL {total}  OK {ok}  PARSE_FAIL {}  RUN_FAIL {}  NOTHING_DRAWN {}\n",
            parse_fail.len(), run_fail.len(), empty.len());
        for (label, list) in [("PARSE_FAIL", &parse_fail), ("RUN_FAIL", &run_fail)] {
            for line in list { report.push_str(&format!("{label}\t{line}\n")); }
        }
        report.push_str("NOTHING_DRAWN\n");
        for name in &empty { report.push_str(&format!("  {name}\n")); }
        let path = std::env::var("TDX_BULK_REPORT").unwrap_or_default();
        if !path.is_empty() { std::fs::write(&path, &report).expect("report"); }
        print!("{report}");
        assert_eq!(ok + parse_fail.len() + run_fail.len() + empty.len(), total);
    }

    #[test]
    fn a_one_bar_std_has_no_spread_instead_of_a_gap() {
        // `TDX技术_MA2560波动率` keeps NN=1 in its parameter table: the band used to be all NaN, so
        // UPR/DWN (the whole formula) drew nothing. A one-bar window now reads as 0 and the band
        // closes onto its moving average instead of vanishing.
        let o = run("V:=C;\nUPR:MA(C,1)+STD(V,1);\nDWN:MA(C,1)-STD(V,1);", 5);
        assert_eq!(o.err, None);
        near(&o.plots[0].vals, &[100.0, 101.0, 102.0, 103.0, 104.0]);
        near(&o.plots[1].vals, &[100.0, 101.0, 102.0, 103.0, 104.0]);
        // a per-bar period of one behaves the same way
        let o = run("A:STD(C,BARSCOUNT(C)-BARSCOUNT(C)+1);", 4);
        assert_eq!(o.plots[0].vals, [0.0; 4]);
    }

}
