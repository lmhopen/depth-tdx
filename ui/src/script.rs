//! Custom indicators: TypeScript (or JavaScript) files in `<data dir>/indicators`, edited in any editor (`depth.d.ts`
//! beside them gives the types) and reloaded on save. oxc strips the types, QuickJS runs the module: its default export
//! gets the chart's bars as whole columns (Float64Array, NaN = missing) and returns plots. One call per chart update,
//! never one per bar, so the interpreter is not the bottleneck.
use std::{cell::RefCell, collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::{Duration, Instant, SystemTime}};
use depth::agg::Bar;
use rquickjs::{Array, Context, Ctx, Function, Module, Object, Runtime, TypedArray, Value};

/// One run (and one load) may take this long before QuickJS interrupts it: a script never freezes the chart.
const BUDGET: Duration = Duration::from_millis(50);
const MEM: usize = 64 << 20;
/// Deep recursion throws in JS instead of overflowing the app's native stack.
const STACK: usize = 512 << 10;
/// Plots a script may return; more are an error, not a frozen chart.
const MAX_PLOTS: usize = 16;
/// The forming bar re-runs the scripts at most this often; a new bar runs them at once.
const LIVE_EVERY: Duration = Duration::from_secs(1);
const SCAN_EVERY: Duration = Duration::from_secs(1);

/// One line of a script: `nodraw` is a Tongdaxin `NODRAW` line — it draws nothing, but its name and
/// value stay in the legend. `style` is the line style its formula asked for (`POINTDOT` and friends);
/// `width` its `LINETHICKn` (1 = the thin default, 4 four times as heavy).
pub struct Plot { pub title: String, pub color: Option<String>, pub hist: bool, pub nodraw: bool, pub style: LineStyle, pub width: f32, pub tag: Option<String>, pub vals: Vec<f64>, pub order: usize }

/// Tongdaxin line styles: plain, dashed (`DOTLINE`), a dot at each bar (`POINTDOT`), a small ring
/// (`CIRCLEDOT`) or a small cross (`CROSSDOT`).
#[derive(Clone, Copy, PartialEq, Default)]
pub enum LineStyle { #[default] Line, DotLine, PointDot, CircleDot, CrossDot }

/// A script's output for one chart: one value per chart bar in every plot, plus the drawing statements a
/// Tongdaxin formula produced (empty for a JS script). `overlay`: draw on the price plot, not in a pane.
pub struct Out { pub name: String, pub plots: Vec<Plot>, pub shapes: Vec<crate::tdx::Painted>, pub overlay: bool, pub err: Option<String> }

enum Kind { Js { _rt: Runtime, ctx: Context }, Tdx(crate::tdx::Tdx) }

struct Script { mtime: SystemTime, ver: u64, name: String, tdx: bool, overlay: bool, kind: Result<Kind, String>, deadline: Arc<Mutex<Instant>> }

#[derive(Default)]
struct Engine {
    scripts: HashMap<String, Script>,
    scanned: Option<Instant>,
    ver: u64,
    /// (script, chart key) -> (script ver, bars signature, run at, output)
    cache: HashMap<(String, String), (u64, (usize, i64, i64), u64, Instant, Arc<Out>)>,
}

thread_local! { static ENGINE: RefCell<Engine> = RefCell::default(); }
/// Settings > Scripts > Run scripts: off, `run` executes nothing and every script pane is hidden.
static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub fn set_on(on: bool) { ON.store(on, std::sync::atomic::Ordering::Relaxed); }
pub fn on() -> bool { ON.load(std::sync::atomic::Ordering::Relaxed) }

/// Writes the examples missing from the indicators folder (an edited or renamed one is left alone); how many.
pub fn restore_examples() -> usize {
    let Some(d) = dir() else { return 0 };
    let mut n = 0;
    for &(f, src) in EXAMPLES {
        if !d.join(f).exists() && std::fs::write(d.join(f), src).is_ok() { n += 1; }
    }
    n + write_missing_library(&d)
}

/// The bundled Tongdaxin formulas, only the ones no file of that name exists for.
fn write_missing_library(d: &Path) -> usize {
    let mut n = 0;
    for &(f, src) in crate::tdx_library::LIBRARY {
        if !d.join(f).exists() && std::fs::write(d.join(f), src).is_ok() { n += 1; }
    }
    n
}

/// Whether this build carries formulas the folder's marker has not seen yet (a fresh folder counts
/// as stale, and so does a marker from a smaller library: an upgrade then adds only what is missing).
fn library_stale(seen: usize) -> bool { seen < crate::tdx_library::LIBRARY.len() }

/// Installs the bundled library, and again after an upgrade brings more formulas; missing names only,
/// so a file the user deleted (or edited) is left alone until the library grows.
fn install_library(d: &Path) {
    let marker = d.join(".tdx_library");
    let seen = std::fs::read_to_string(&marker).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    if !library_stale(seen) { return; }
    write_missing_library(d);
    let _ = std::fs::write(marker, crate::tdx_library::LIBRARY.len().to_string());
}

/// Writes the bundled example scripts an older install does not have: a newer template pack names
/// them (OBV, the volume profile) and a folder created by an older build lacks the files.
pub fn install_examples(d: &Path) {
    for &(f, src) in EXAMPLES {
        let p = d.join(f);
        if !p.exists() { let _ = std::fs::write(p, src); }
    }
}

/// Puts the `{主图}` marker back on installed Tongdaxin formulas the bundle draws over the candles:
/// older installs wrote these files without it, so templates opened their main indicator as a sub-pane.
pub fn mark_overlays(d: &Path) {
    for (f, src) in crate::tdx_library::LIBRARY {
        if !crate::tdx::overlay_src(src) { continue; }
        let p = d.join(f);
        let Ok(cur) = std::fs::read_to_string(&p) else { continue };
        if crate::tdx::overlay_src(&cur) { continue; }
        let _ = std::fs::write(&p, format!("{{主图}}\n{cur}"));
    }
}

/// The indicators folder; created on first use with the type declarations and one example.
pub fn dir() -> Option<PathBuf> {
    let d = depth::sys::data_dir()?.join("indicators");
    if !d.exists() {
        std::fs::create_dir_all(&d).ok()?;
        for &(f, src) in EXAMPLES { let _ = std::fs::write(d.join(f), src); }
    }
    install_library(&d);
    // always ours: a newer build's types replace the old ones
    if std::fs::read_to_string(d.join("depth.d.ts")).ok().as_deref() != Some(DTS) { let _ = std::fs::write(d.join("depth.d.ts"), DTS); }
    Some(d)
}

/// The scripts found (file stem, display name, load error), by name.
pub fn list() -> Vec<(String, String, Option<String>)> {
    ENGINE.with_borrow_mut(|e| { e.scan(); listing(e, false) })
}

/// The Tongdaxin formulas only (stem, name, error, overlays the candles), for the indicator manager.
pub fn tdx_list() -> Vec<(String, String, Option<String>, bool)> {
    ENGINE.with_borrow_mut(|e| {
        e.scan();
        let ran = |k: &str| e.cache.iter().filter(|((s, _), _)| s == k).max_by_key(|(_, c)| c.3).and_then(|(_, c)| c.4.err.clone());
        let mut v: Vec<_> = e.scripts.iter().filter(|(_, s)| s.tdx).map(|(k, s)| {
            (k.clone(), s.name.clone(), s.kind.as_ref().err().cloned().or_else(|| ran(k)), s.overlay)
        }).collect();
        v.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        v
    })
}

fn listing(e: &Engine, only_tdx: bool) -> Vec<(String, String, Option<String>)> {
    // a load error, else the last run's (a script can compile and still throw on the chart's data)
    let ran = |k: &str| e.cache.iter().filter(|((s, _), _)| s == k).max_by_key(|(_, c)| c.3).and_then(|(_, c)| c.4.err.clone());
    let mut v: Vec<_> = e.scripts.iter().filter(|(_, s)| !only_tdx || s.tdx)
        .map(|(k, s)| (k.clone(), s.name.clone(), s.kind.as_ref().err().cloned().or_else(|| ran(k)))).collect();
    v.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    v
}

/// Drops the scan throttle so a save, create or delete shows at once.
pub fn refresh() { ENGINE.with_borrow_mut(|e| e.scanned = None); }

/// The parameter table of a Tongdaxin script (empty for JS scripts, unknown files and load errors).
pub fn params(stem: &str) -> Vec<crate::tdx::Param> {
    ENGINE.with_borrow_mut(|e| {
        e.scan();
        match e.scripts.get(stem).map(|s| &s.kind) {
            Some(Ok(Kind::Tdx(t))) => t.param_list().to_vec(),
            _ => vec![],
        }
    })
}

/// Adds or removes the `{主图}` marker in a Tongdaxin formula (overlay on the candles).
pub fn set_overlay(stem: &str, on: bool) -> Result<(), String> {
    let p = dir().ok_or("no indicators folder")?.join(format!("{stem}.tdx"));
    let src = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
    if crate::tdx::overlay_src(&src) == on { return Ok(()); }
    let out = if on { format!("{{主图}}\n{src}") }
        else { src.lines().filter(|l| !crate::tdx::overlay_line(l)).collect::<Vec<_>>().join("\n") };
    std::fs::write(&p, out).map_err(|e| e.to_string())?;
    refresh();
    Ok(())
}

/// Whether `stem` draws over the candles (`{主图}`): it takes the main-chart slot's place on screen, so the
/// template manager lists it as the template's main indicator.
pub fn draws_on_main(stem: &str) -> bool {
    ENGINE.with_borrow_mut(|e| {
        e.scan();
        e.scripts.get(stem).is_some_and(|s| s.overlay)
    })
}

/// Script `stem` over `bars` (the chart's, oldest first); `key` names the chart's data (base, interval, source, market)
/// so the same bars are not recomputed every frame. `params` are the tuned parameter values of a Tongdaxin
/// formula (empty for the defaults); `key` must also change with them, or the cache would hand back the
/// previous run. None when the file is gone.
pub fn run_with(stem: &str, key: &str, bars: &[Bar], params: &std::collections::BTreeMap<String, f64>) -> Option<Arc<Out>> {
    if !on() { return None; }
    ENGINE.with_borrow_mut(|e| {
        e.scan();
        let s = e.scripts.get(stem)?;
        let (Some(first), Some(last)) = (bars.first(), bars.last()) else { return None };
        let sig = (bars.len(), first.t, last.t);
        let live = last.c.to_bits() ^ last.vol.to_bits() ^ last.flow.ofi.to_bits();
        let ck = (stem.to_string(), key.to_string());
        if let Some((ver, sg, lv, at, out)) = e.cache.get(&ck) {
            if *ver == s.ver && *sg == sig && (*lv == live || at.elapsed() < LIVE_EVERY) { return Some(out.clone()); }
        }
        let out = Arc::new(match &s.kind {
            Err(err) => Out { name: s.name.clone(), plots: vec![], shapes: vec![], overlay: false, err: Some(err.clone()) },
            Ok(Kind::Tdx(t)) if params.is_empty() => t.run(bars),
            Ok(Kind::Tdx(t)) => t.run_with(bars, params),
            Ok(Kind::Js { ctx, .. }) => {
                *s.deadline.lock().unwrap() = Instant::now() + BUDGET;
                match ctx.with(|ctx| call(&ctx, bars).map_err(|x| describe(&ctx, x))) {
                    Ok(plots) => Out { name: s.name.clone(), plots, shapes: vec![], overlay: s.overlay, err: None },
                    Err(err) => Out { name: s.name.clone(), plots: vec![], shapes: vec![], overlay: s.overlay, err: Some(err) },
                }
            }
        });
        e.cache.insert(ck, (s.ver, sig, live, Instant::now(), out.clone()));
        Some(out)
    })
}

impl Engine {
    /// Picks up new, changed and deleted files, at most once a second.
    fn scan(&mut self) {
        if self.scanned.is_some_and(|t| t.elapsed() < SCAN_EVERY) { return; }
        self.scanned = Some(Instant::now());
        let Some(d) = dir() else { return };
        let mut seen = vec![];
        for p in std::fs::read_dir(&d).into_iter().flatten().flatten().map(|f| f.path()) {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let tdx = n.ends_with(".tdx");
            if n.ends_with(".d.ts") || !(n.ends_with(".ts") || n.ends_with(".js") || tdx) { continue; }
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
            let mtime = std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            seen.push(stem.clone());
            if self.scripts.get(&stem).is_some_and(|s| s.mtime == mtime) { continue; }
            self.ver += 1;
            self.scripts.insert(stem.clone(), load(&p, &stem, mtime, self.ver));
        }
        self.scripts.retain(|k, _| seen.contains(k));
        self.cache.retain(|(k, _), _| seen.contains(k));
    }
}

fn load(path: &Path, stem: &str, mtime: SystemTime, ver: u64) -> Script {
    let deadline = Arc::new(Mutex::new(Instant::now() + BUDGET));
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tdx")) {
        let (name, overlay, kind) = match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|src| crate::tdx::Tdx::parse(&src, stem)) {
            Ok(t) => { let (n, ov) = (t.name().to_string(), t.overlay()); (n, ov, Ok(Kind::Tdx(t))) }
            Err(e) => (stem.to_string(), false, Err(e)),
        };
        return Script { mtime, ver, name, tdx: true, overlay, kind, deadline };
    }
    let mut name = stem.to_string();
    let mut overlay = false;
    let mut dl = deadline.clone();
    let kind = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|src| {
        let (rt, ctx, d, n, ov) = prepare_js(stem, &src, deadline.clone())?;
        dl = d;
        if let Some(n) = n { name = n; }
        overlay = ov;
        Ok(Kind::Js { _rt: rt, ctx })
    });
    Script { mtime, ver, name, tdx: false, overlay, kind, deadline: dl }
}

/// Runs the TypeScript/JavaScript module in a fresh sandbox: type stripping, module evaluation,
/// `meta` (name, overlay) and the default export stored as `__main` for `call`.
fn prepare_js(stem: &str, src: &str, deadline: Arc<Mutex<Instant>>) -> Result<(Runtime, Context, Arc<Mutex<Instant>>, Option<String>, bool), String> {
    let path = PathBuf::from(format!("{stem}.ts"));
    let js = strip(src, &path)?;
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(MEM);
    rt.set_max_stack_size(STACK);
    let d = deadline.clone();
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > *d.lock().unwrap())));
    let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
    let (name, overlay) = ctx.with(|ctx| {
        let r = (|| -> rquickjs::Result<(Option<String>, bool)> {
            ctx.eval::<(), _>(PRELUDE)?;
            let (m, p) = Module::declare(ctx.clone(), stem, js)?.eval()?;
            p.finish::<()>()?;
            let ns = m.namespace()?;
            let f: Function = ns.get("default")?;
            ctx.globals().set("__main", f)?;
            // meta.name is the display name, meta.overlay puts the script over the candles
            let meta = ns.get::<_, Option<Object>>("meta")?;
            let name = meta.as_ref().and_then(|m| m.get::<_, Option<String>>("name").ok().flatten());
            let overlay = meta.as_ref().and_then(|m| m.get::<_, Option<bool>>("overlay").ok().flatten()).unwrap_or(false);
            Ok((name, overlay))
        })();
        r.map_err(|x| describe(&ctx, x))
    })?;
    Ok((rt, ctx, deadline, name, overlay))
}

/// Checks a TypeScript/JavaScript indicator source and reads its `meta` without touching the files:
/// syntax (types stripped), module evaluation and the default export.
pub fn probe_meta(stem: &str, src: &str) -> Result<(Option<String>, bool), String> {
    let deadline = Arc::new(Mutex::new(Instant::now() + BUDGET));
    let (_rt, _ctx, _d, name, overlay) = prepare_js(stem, src, deadline)?;
    Ok((name, overlay))
}

/// Test button of the TradingView editor: compiles the source and runs it over 300 synthetic bars,
/// returning the plot titles (or the first error).
pub fn test_source(stem: &str, src: &str) -> Result<Vec<String>, String> {
    let deadline = Arc::new(Mutex::new(Instant::now() + BUDGET));
    let (_rt, ctx, d, _name, _overlay) = prepare_js(stem, src, deadline)?;
    *d.lock().unwrap() = Instant::now() + BUDGET;
    let bars = sample_bars(300);
    let plots = ctx.with(|ctx| call(&ctx, &bars).map_err(|x| describe(&ctx, x)))?;
    Ok(plots.into_iter().map(|p| p.title).collect())
}

/// Bars for the editor's Test button: enough data for any window, every column finite and varying.
fn sample_bars(n: usize) -> Vec<Bar> {
    (0..n).map(|i| {
        let x = i as f64;
        let c = 100.0 + (x * 0.07).sin() * 5.0 + x * 0.05;
        Bar {
            t: i as i64 * 60_000, o: c - 0.2, h: c + 0.5, l: c - 0.5, c, vol: 10.0 + (x % 7.0),
            oi: Some(1000.0 + (x * 0.7).sin() * 50.0), funding_h: Some(1e-5 * (x * 0.3).cos()),
            funding_settled: Some(1e-5 * ((i / 8) as f64).sin()), basis_bps: Some((x * 0.2).sin()),
            ls: Some(1.0 + (x * 0.1).cos() * 0.2),
            liq_long: (i % 3) as f64, liq_short: (i % 5) as f64,
            flow: depth::agg::Flow { ofi: if i % 2 == 0 { 1.0 } else { -3.0 }, add_bid: 5.0 + x % 4.0, rm_bid: 3.0, add_ask: 4.0, rm_ask: 2.0 + x % 3.0 },
            ..Default::default()
        }
    }).collect()
}

/// TypeScript -> JavaScript: types stripped, nothing else lowered (QuickJS runs ES2023).
fn strip(src: &str, path: &Path) -> Result<String, String> {
    use oxc::{allocator::Allocator, codegen::Codegen, parser::Parser, semantic::SemanticBuilder, span::SourceType, transformer::{TransformOptions, Transformer}};
    let alloc = Allocator::default();
    let ret = Parser::new(&alloc, src, SourceType::ts()).parse();
    if let Some(e) = ret.diagnostics.into_iter().next() { return Err(diag(src, &e)); }
    let mut program = ret.program;
    let scoping = SemanticBuilder::new().build(&program).semantic.into_scoping();
    let t = Transformer::new(&alloc, path, &TransformOptions::default()).build_with_scoping(scoping, &mut program);
    if let Some(e) = t.diagnostics.into_iter().next() { return Err(e.to_string()); }
    Ok(Codegen::new().build(&program).code)
}

/// A diagnostic as "message (line n)".
fn diag(src: &str, e: &oxc::diagnostics::OxcDiagnostic) -> String {
    let at = e.labels.as_ref().first().map(|l| src[..(l.offset() as usize).min(src.len())].lines().count().max(1));
    match at { Some(n) => format!("{} (line {n})", e.message), None => e.message.to_string() }
}

/// The columns the script sees, in `depth.d.ts` order.
const COLS: [(&str, fn(&Bar) -> f64); 21] = [
    ("t", |b| b.t as f64), ("open", |b| b.o), ("high", |b| b.h), ("low", |b| b.l), ("close", |b| b.c),
    ("vol", |b| b.vol), ("buy", |b| b.buy), ("sell", |b| b.sell), ("cvd", |b| b.cvd),
    ("oi", |b| b.oi.unwrap_or(f64::NAN)), ("funding", |b| b.funding_h.unwrap_or(f64::NAN)),
    ("funding_settled", |b| b.funding_settled.unwrap_or(f64::NAN)), ("basis", |b| b.basis_bps.unwrap_or(f64::NAN)),
    ("ls", |b| b.ls.unwrap_or(f64::NAN)), ("ofi", |b| b.flow.ofi), ("add_bid", |b| b.flow.add_bid),
    ("add_ask", |b| b.flow.add_ask), ("rm_bid", |b| b.flow.rm_bid), ("rm_ask", |b| b.flow.rm_ask),
    ("liq_long", |b| b.liq_long), ("liq_short", |b| b.liq_short),
];

fn call<'js>(ctx: &Ctx<'js>, bars: &[Bar]) -> rquickjs::Result<Vec<Plot>> {
    let d = Object::new(ctx.clone())?;
    for (k, f) in COLS { d.set(k, TypedArray::<f64>::new(ctx.clone(), bars.iter().map(f).collect::<Vec<_>>())?)?; }
    let main: Function = ctx.globals().get("__main")?;
    let r: Value = main.call((d,))?;
    // one plot or a list of them
    let list: Vec<Object> = match r.as_array() { Some(a) => a.iter::<Object>().collect::<rquickjs::Result<_>>()?, None => vec![Object::from_value(r)?] };
    if list.len() > MAX_PLOTS { return Err(rquickjs::Exception::throw_range(ctx, &format!("{} plots, at most {MAX_PLOTS}", list.len()))); }
    list.into_iter().enumerate().map(|(i, p)| {
        let mut vals = numbers(p.get("values")?)?;
        // a shorter series ends at the last bar
        if vals.len() < bars.len() { let mut v = vec![f64::NAN; bars.len() - vals.len()]; v.append(&mut vals); vals = v; }
        vals.drain(..vals.len() - bars.len());
        Ok(Plot { title: p.get::<_, Option<String>>("title")?.unwrap_or_else(|| if i == 0 { String::new() } else { format!("#{}", i + 1) }),
            color: p.get("color")?, hist: p.get::<_, Option<String>>("style")?.as_deref() == Some("hist"), nodraw: p.get::<_, Option<bool>>("nodraw")?.unwrap_or(false),
            style: match p.get::<_, Option<String>>("style")?.as_deref() {
                Some("dash" | "dashed") => LineStyle::DotLine,
                Some("dot" | "dotted") => LineStyle::PointDot,
                Some("circle") => LineStyle::CircleDot,
                Some("cross") => LineStyle::CrossDot,
                _ => LineStyle::default(),
            },
            width: p.get::<_, Option<f64>>("width")?.unwrap_or(1.0).clamp(1.0, 4.0) as f32,
            // `tag`: the line is named at its right end on the price plot
            tag: p.get::<_, Option<String>>("tag")?, vals, order: i })
    }).collect()
}

/// A plain array, or anything `Array.from` takes (typed arrays); non-numbers are NaN.
fn numbers(v: Value) -> rquickjs::Result<Vec<f64>> {
    let a: Array = Array::from_value(v.clone()).or_else(|_| v.ctx().globals().get::<_, Object>("Array")?.get::<_, Function>("from")?.call((v,)))?;
    Ok(a.iter::<Value>().map(|x| x.ok().and_then(|x| x.as_number()).unwrap_or(f64::NAN)).collect())
}

/// An error as one readable line: the JS exception's message and where it was thrown.
fn describe(ctx: &Ctx, e: rquickjs::Error) -> String {
    if !e.is_exception() { return e.to_string(); }
    let v = ctx.catch();
    match v.as_exception() {
        Some(x) => {
            let at = x.stack().and_then(|s| s.lines().find(|l| l.contains(':')).map(|l| l.trim().to_string()));
            let msg = x.message().unwrap_or_else(|| "error".into());
            if msg == "interrupted" { return format!("stopped: over {} ms", BUDGET.as_millis()); }
            match at { Some(a) => format!("{msg} {a}"), None => msg }
        }
        None => format!("{:?}", v),
    }
}

// The helpers every script sees. Plain JS over whole columns: an EMA of 10,000 bars is well under a millisecond here.
// ponytail: ta.* in JS; move the hot ones to Rust functions if a profile ever shows them
const PRELUDE: &str = r#"
const out = n => new Float64Array(n).fill(NaN);
const fin = Number.isFinite;
function ewm(a, k) { const o = out(a.length); let e = NaN; for (let i = 0; i < a.length; i++) { const x = a[i]; if (!fin(x)) continue; e = Number.isNaN(e) ? x : e + k * (x - e); o[i] = e; } return o; }
function roll(a, n, f) { const o = out(a.length); for (let i = n - 1; i < a.length; i++) { let ok = true; for (let j = i - n + 1; j <= i; j++) if (!fin(a[j])) { ok = false; break; } if (ok) o[i] = f(a, i - n + 1, i); } return o; }
globalThis.ta = {
  sma(a, n) { return roll(a, n, (a, s, e) => { let t = 0; for (let j = s; j <= e; j++) t += a[j]; return t / n; }); },
  ema(a, n) { return ewm(a, 2 / (n + 1)); },
  rma(a, n) { return ewm(a, 1 / n); },
  stdev(a, n) { return roll(a, n, (a, s, e) => { let m = 0; for (let j = s; j <= e; j++) m += a[j]; m /= n; let v = 0; for (let j = s; j <= e; j++) v += (a[j] - m) ** 2; return Math.sqrt(v / n); }); },
  highest(a, n) { return roll(a, n, (a, s, e) => { let m = -Infinity; for (let j = s; j <= e; j++) m = Math.max(m, a[j]); return m; }); },
  lowest(a, n) { return roll(a, n, (a, s, e) => { let m = Infinity; for (let j = s; j <= e; j++) m = Math.min(m, a[j]); return m; }); },
  change(a, n = 1) { const o = out(a.length); for (let i = n; i < a.length; i++) o[i] = a[i] - a[i - n]; return o; },
  cum(a) { const o = out(a.length); let s = 0; for (let i = 0; i < a.length; i++) { if (fin(a[i])) s += a[i]; o[i] = s; } return o; },
  rsi(a, n) {
    const d = this.change(a), u = this.rma(d.map(x => fin(x) ? Math.max(x, 0) : NaN), n), w = this.rma(d.map(x => fin(x) ? Math.max(-x, 0) : NaN), n);
    return u.map((x, i) => w[i] === 0 ? 100 : 100 - 100 / (1 + x / w[i]));
  },
  zscore(a, n) { const m = this.sma(a, n), s = this.stdev(a, n); return a.map((x, i) => s[i] > 0 ? (x - m[i]) / s[i] : NaN); },
};
globalThis.plot = (values, opts = {}) => ({ ...opts, values });
"#;

const DTS: &str = include_str!("../../assets/indicators/depth.d.ts");

/// Written into a new indicators folder (sources in assets/indicators): one per kind of data only Depth has,
/// plus Tongdaxin formulas, the drawings included.
const EXAMPLES: &[(&str, &str)] = &[
    ("ofi_strength.ts", include_str!("../../assets/indicators/ofi_strength.ts")),
    ("funding_zscore.ts", include_str!("../../assets/indicators/funding_zscore.ts")),
    ("oi_vs_price.ts", include_str!("../../assets/indicators/oi_vs_price.ts")),
    ("liquidation_skew.ts", include_str!("../../assets/indicators/liquidation_skew.ts")),
    ("book_pressure.ts", include_str!("../../assets/indicators/book_pressure.ts")),
    ("vp_poc.ts", include_str!("../../assets/indicators/vp_poc.ts")),
    ("obv_st.ts", include_str!("../../assets/indicators/obv_st.ts")),
    ("delta_and_cvd.ts", include_str!("../../assets/indicators/delta_and_cvd.ts")),
    ("cvd_chart.ts", include_str!("../../assets/indicators/cvd_chart.ts")),
    ("tdx_macd.tdx", include_str!("../../assets/indicators/tdx_macd.tdx")),
    ("tdx_boll.tdx", include_str!("../../assets/indicators/tdx_boll.tdx")),
    ("tdx_buy_sell.tdx", include_str!("../../assets/indicators/tdx_buy_sell.tdx")),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The bundled library lands in a fresh folder once, and a deleted file stays deleted.
    #[test]
    fn bundled_library_installs_once() {
        let d = std::env::temp_dir().join(format!("depth_lib_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        install_library(&d);
        let first = crate::tdx_library::LIBRARY[0].0;
        assert!(d.join(first).exists());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), crate::tdx_library::LIBRARY.len() + 1);
        std::fs::remove_file(d.join(first)).unwrap();
        install_library(&d);
        assert!(!d.join(first).exists(), "the marker keeps a deleted formula deleted");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A build that carries more formulas than the marker knows adds them to an old folder.
    #[test]
    fn a_newer_build_adds_its_formulas() {
        let d = std::env::temp_dir().join(format!("depth_lib_upgrade_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let all = crate::tdx_library::LIBRARY.len();
        let last = crate::tdx_library::LIBRARY[all - 1].0;
        std::fs::write(d.join(".tdx_library"), (all - 1).to_string()).unwrap();
        install_library(&d);
        assert!(d.join(last).exists(), "the formula this build added lands in the old folder");
        assert_eq!(std::fs::read_to_string(d.join(".tdx_library")).unwrap().trim(), all.to_string());
        let _ = std::fs::remove_dir_all(&d);
    }

    fn bars(n: usize) -> Vec<Bar> {
        (0..n).map(|i| {
            let x = i as f64;
            Bar { t: i as i64 * 60_000, o: 100.0 + x, h: 101.0 + x, l: 99.0 + x, c: 100.0 + x, vol: 2.0, buy: 1.4, sell: 0.6, oi: Some(1_000.0 + (x * 0.7).sin() * 50.0), funding_h: (i > 250).then(|| 1e-5 * (x * 0.3).cos()), funding_settled: Some(1e-5 * ((i / 8) as f64).sin()),
                  liq_long: (i % 3) as f64, liq_short: (i % 5) as f64,
                  flow: depth::agg::Flow { ofi: if i % 2 == 0 { 1.0 } else { -3.0 }, add_bid: 5.0 + x % 4.0, rm_bid: 3.0, add_ask: 4.0, rm_ask: 2.0 + x % 3.0 },
                  ..Default::default() }
        }).collect()
    }

    fn eval(src: &str, b: &[Bar]) -> Out {
        // one folder per call: tests run in parallel and several load the same example
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("depth-script-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("x.ts");
        std::fs::write(&p, src).unwrap();
        let s = load(&p, "x", SystemTime::UNIX_EPOCH, 1);
        let _ = std::fs::remove_dir_all(&d);
        match &s.kind {
            Err(e) => Out { name: s.name.clone(), plots: vec![], shapes: vec![], overlay: s.overlay, err: Some(e.clone()) },
            Ok(Kind::Tdx(t)) => t.run(b),
            Ok(Kind::Js { ctx, .. }) => {
                *s.deadline.lock().unwrap() = Instant::now() + BUDGET;
                match ctx.with(|ctx| call(&ctx, b).map_err(|x| describe(&ctx, x))) {
                    Ok(plots) => Out { name: s.name.clone(), plots, shapes: vec![], overlay: s.overlay, err: None },
                    Err(e) => Out { name: s.name.clone(), plots: vec![], shapes: vec![], overlay: s.overlay, err: Some(e) },
                }
            }
        }
    }

    #[test]
    fn typescript_runs_over_columns() {
        let o = eval(EXAMPLES[0].1, &bars(50));
        assert_eq!((o.name.as_str(), o.err.as_deref(), o.plots.len()), ("OFI strength", None, 1));
        let p = &o.plots[0];
        assert!(p.hist && p.vals.len() == 50 && p.title == "OFI / vol");
        // ofi alternates +1 / -3, vol 2: the EMA's ratio stays between -1.5 and 0.5
        assert!(p.vals.iter().all(|v| v.is_finite() && (-1.5..=0.5).contains(v)));
    }

    fn eval_tdx(src: &str, b: &[Bar]) -> Out {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("depth-tdx-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("x.tdx");
        std::fs::write(&p, src).unwrap();
        let s = load(&p, "x", SystemTime::UNIX_EPOCH, 1);
        let _ = std::fs::remove_dir_all(&d);
        match &s.kind {
            Err(e) => Out { name: s.name.clone(), plots: vec![], shapes: vec![], overlay: false, err: Some(e.clone()) },
            Ok(Kind::Tdx(t)) => t.run(b),
            Ok(Kind::Js { .. }) => unreachable!(),
        }
    }

    /// Every example a new folder gets loads and draws something on 300 bars.
    #[test]
    fn examples_run() {
        for (f, src) in EXAMPLES.iter().filter(|(f, _)| !f.ends_with(".tdx")).copied() {
            let o = eval(src, &bars(300));
            assert_eq!(o.err, None, "{f}");
            assert!(!o.plots.is_empty() && o.plots.iter().all(|p| p.vals.len() == 300), "{f}");
            assert!(o.plots.iter().all(|p| p.vals.iter().any(|v| v.is_finite() && *v != 0.0)), "{f}: a plot is empty");
        }
    }

    /// The Tongdaxin examples parse, run and (the drawings one) produce shapes.
    #[test]
    fn tdx_examples_run() {
        for (f, src) in EXAMPLES.iter().filter(|(f, _)| f.ends_with(".tdx")).copied() {
            let o = eval_tdx(src, &bars(300));
            assert_eq!(o.err, None, "{f}");
            assert!(!o.plots.is_empty() || !o.shapes.is_empty(), "{f}: nothing drawn");
            assert!(o.plots.iter().all(|p| p.vals.len() == 300), "{f}");
        }
    }

    /// What a hostile script might try: none of it reaches the app, its files, the network or the account, and
    /// none of it freezes or crashes the chart.
    #[test]
    fn scripts_are_sandboxed() {
        let b = bars(5);
        let err = |src: &str| eval(src, &b).err.unwrap_or_else(|| panic!("ran: {src}"));
        // no host modules, no network, no Node / Deno / browser globals
        err(r#"import * as os from "os"; export default () => [plot([os.exec(["ls"])])];"#);
        err(r#"import * as std from "std"; export default () => [plot([std.loadFile("/etc/passwd").length])];"#);
        err(r#"import x from "./other.js"; export default () => [plot([x])];"#);
        for g in ["fetch", "require", "process", "Deno", "XMLHttpRequest", "WebSocket", "os", "std"] {
            let o = eval(&format!("export default () => [plot([typeof {g} === 'undefined' ? 1 : 0])];"), &b);
            assert_eq!(o.plots[0].vals.last(), Some(&1.0), "{g} is reachable");
        }
        // resource bombs end in an error on that script only
        err("export default () => { const f = (n: number): number => f(n + 1) + 1; return [plot([f(0)])]; };");
        err("export default () => { const a = []; for (;;) a.push(new Float64Array(1 << 20)); };");
        err("export default () => { let s = 'x'; for (;;) s += s; };");
        assert!(err("export default () => { while (true) {} };").starts_with("stopped"));
        assert!(err("export default () => Array.from({ length: 1000 }, () => plot([1]));").contains("at most"));
        // a script that throws at load time is reported, not run
        err("throw new Error('boom'); export default () => [];");
    }

    /// A JS plot can land on the price plot (`meta.overlay`) and carry a line style, width or NODRAW.
    #[test]
    fn js_plots_can_overlay_and_style_lines() {
        let src = r#"export const meta = { name: "x", overlay: true };
            export default () => [plot([1, 2], { style: "dash", width: 3, nodraw: true, tag: "a b" })];"#;
        let o = eval(src, &bars(5));
        assert!(o.overlay && o.err.is_none(), "{:?}", o.err);
        let p = &o.plots[0];
        assert!(p.style == LineStyle::DotLine && (p.width - 3.0).abs() < 1e-6 && p.nodraw);
        assert_eq!(p.tag.as_deref(), Some("a b"), "the right-end name comes through");
    }

    /// The converted volume profile: POC, VAH and VAL as flat lines over the chart, POC inside the value area.
    #[test]
    fn vp_poc_finds_levels() {
        let src = EXAMPLES.iter().find(|(f, _)| *f == "vp_poc.ts").expect("the example is bundled").1;
        let o = eval(src, &bars(300));
        assert_eq!(o.err, None);
        assert!(o.overlay);
        assert!(o.plots.len() >= 3, "{}", o.plots.len());
        for p in &o.plots { assert_eq!(p.vals.len(), 300); assert!(p.vals.iter().all(|v| v.is_finite())); }
        let (poc, vah, val) = (o.plots[0].vals[0], o.plots[1].vals[0], o.plots[2].vals[0]);
        assert!(vah >= poc && poc >= val && vah > val, "{poc} {vah} {val}");
    }

    /// The converted Delta and CVD: delta = buy - sell as bars, a CVD window mapped into ±span, the
    /// anchored CVD shown NODRAW.
    #[test]
    fn delta_and_cvd_ports_the_pine_indicator() {
        let src = EXAMPLES.iter().find(|(f, _)| *f == "delta_and_cvd.ts").expect("the example is bundled").1;
        let o = eval(src, &bars(300));
        assert_eq!(o.err, None);
        assert_eq!(o.name, "Delta and CVD");
        assert!(!o.overlay);
        assert_eq!(o.plots.len(), 3);
        assert!(o.plots[0].hist && o.plots[0].title == "Delta");
        // bars() trades 1.4 bought / 0.6 sold: delta = 0.8 on every bar
        assert!(o.plots[0].vals.iter().all(|v| (v - 0.8).abs() < 1e-9));
        // LOOK = 120: the last 120 bars hold CVD 0.8 .. 96; its lowest and highest map to ∓span (0.96 · 0.8)
        let span = 0.8 * 0.96;
        let line = &o.plots[1].vals;
        assert!(line[..180].iter().all(|v| v.is_nan()), "the CVD line starts at the window");
        assert!(line[180..].iter().all(|v| v.is_finite() && v.abs() <= span + 1e-9), "the CVD line stays inside the delta scale");
        assert!((line[180] + span).abs() < 1e-6 && (line[299] - span).abs() < 1e-6, "{} {}", line[180], line[299]);
        assert!(o.plots[2].nodraw && o.plots[2].title == "CVD");
        assert!(o.plots[2].vals[..180].iter().all(|v| v.is_nan()));
        assert!((o.plots[2].vals[180] - 0.8).abs() < 1e-9 && (o.plots[2].vals[299] - 96.0).abs() < 1e-6);
    }

    /// The Session anchor restarts the running CVD at each UTC day, like the Pine's timeframe("D", ...).
    #[test]
    fn the_session_anchor_restarts_cvd_each_utc_day() {
        let src = EXAMPLES.iter().find(|(f, _)| *f == "delta_and_cvd.ts").expect("the example is bundled").1
            .replace("const ANCHOR = \"Visible range\";", "const ANCHOR = \"Session\";");
        let mut b = bars(8);
        for (i, x) in b.iter_mut().enumerate() { x.t = i as i64 * 21_600_000; } // 6 h bars: the day rolls after bar 3
        let o = eval(&src, &b);
        assert_eq!(o.err, None);
        let cvd = &o.plots[2].vals;
        assert!((cvd[3] - 3.2).abs() < 1e-9 && (cvd[4] - 0.8).abs() < 1e-9, "{:?}", &cvd[..5]);
    }

    /// The converted CVD (Chart): overlay=true, the anchored CVD mapped into the bottom 60% of the
    /// last 120 bars' price range, resetting every stepped higher timeframe (1h for 1m bars).
    #[test]
    fn cvd_chart_ports_the_overlay_and_resets_by_stepped_timeframe() {
        let src = EXAMPLES.iter().find(|(f, _)| *f == "cvd_chart.ts").expect("the example is bundled").1;
        let o = eval(src, &bars(300));
        assert_eq!(o.err, None);
        assert_eq!(o.name, "CVD - Cumulative Volume Delta (Chart)");
        assert!(o.overlay);
        assert_eq!(o.plots.len(), 2);
        assert_eq!(o.plots[0].title, "CVD线");
        assert!(o.plots[1].nodraw && o.plots[1].title == "CVD");
        // bars() trades 0.8 net per minute: 1m -> stepped 60m, resets at bars 60, 120, 180, 240
        let raw = &o.plots[1].vals;
        assert!((raw[59] - 48.0).abs() < 1e-9 && (raw[60] - 0.8).abs() < 1e-9 && (raw[299] - 48.0).abs() < 1e-9);
        // LOOK = 120: the line starts at bar 180; window low 279 .. high 400, zone 60% = 72.6
        let line = &o.plots[0].vals;
        assert!(line[..180].iter().all(|v| v.is_nan()));
        let py = |v: f64| 279.0 + v / 48.0 * 72.6;
        assert!(line[180..].iter().all(|v| v.is_finite() && *v >= 279.0 && *v <= 351.6 + 1e-9));
        assert!((line[239] - 351.6).abs() < 1e-6, "{}", line[239]);
        assert!((line[240] - py(0.8)).abs() < 1e-6, "{} {}", line[240], py(0.8));
        assert!((line[180] - py(0.8)).abs() < 1e-6);
    }

    /// Delta percent, the session reset (UTC day) and the fixed-time reset behave like the Pine.
    #[test]
    fn cvd_chart_percent_session_and_fixed_time_resets() {
        let base = EXAMPLES.iter().find(|(f, _)| *f == "cvd_chart.ts").expect("the example is bundled").1;
        // 1500 one-minute bars: UTC day rolls at bar 1440; delta 0.8 / volume 2.0 = 40% per bar
        let pct = base
            .replace("const RESET = \"Stepped higher timeframe\";", "const RESET = \"Beginning of session\";")
            .replace("const CALC = \"Volume delta\";", "const CALC = \"Volume delta percent\";");
        let o = eval(&pct, &bars(1500));
        assert_eq!(o.err, None);
        let raw = &o.plots[1].vals;
        assert!((raw[1439] - 576.0).abs() < 1e-6 && (raw[1440] - 0.4).abs() < 1e-6 && (raw[1499] - 24.0).abs() < 1e-6,
            "{} {} {}", raw[1439], raw[1440], raw[1499]);
        let line = &o.plots[0].vals;
        assert!(line[..1380].iter().all(|v| v.is_nan()));
        assert!((line[1439] - (1479.0 + 72.6)).abs() < 1e-6, "{}", line[1439]);
        // fixed time 09:30 UTC on 1m bars: bar 570 opens at 09:30 (reset), bar 571 is the next minute
        let fixed = base.replace("const RESET = \"Stepped higher timeframe\";", "const RESET = \"Fixed time\";");
        let o = eval(&fixed, &bars(1500));
        assert_eq!(o.err, None);
        let raw = &o.plots[1].vals;
        assert!((raw[569] - 456.0).abs() < 1e-6 && (raw[570] - 0.8).abs() < 1e-9 && (raw[571] - 1.6).abs() < 1e-9,
            "{} {} {}", raw[569], raw[570], raw[571]);
        // first visible bar: one reset at bar n - LOOK = 1380
        let first = base.replace("const RESET = \"Stepped higher timeframe\";", "const RESET = \"First visible bar\";");
        let o = eval(&first, &bars(1500));
        assert_eq!(o.err, None);
        let raw = &o.plots[1].vals;
        assert!((raw[1379] - 1104.0).abs() < 1e-6 && (raw[1380] - 0.8).abs() < 1e-9 && (raw[1381] - 1.6).abs() < 1e-9,
            "{} {} {}", raw[1379], raw[1380], raw[1381]);
    }

    /// The converted OBV strength: OBV adds the bar's volume on up bars, and ST = OBV / MA(OBV) * 100.
    #[test]
    fn obv_st_measures_obv_against_its_average() {
        let src = EXAMPLES.iter().find(|(f, _)| *f == "obv_st.ts").expect("the example is bundled").1;
        let o = eval(src, &bars(300));
        assert_eq!(o.err, None);
        assert!(!o.overlay);
        assert_eq!(o.plots.len(), 5);
        let obv = &o.plots[0].vals;
        // closes rise each bar and every bar trades 2: OBV is 0, 2, 4, ...
        assert!((obv[1] - 2.0).abs() < 1e-9 && (obv[10] - 20.0).abs() < 1e-9);
        // OBV 0..38 averages 19, so ST at the first full window is 38 / 19 * 100
        assert!((o.plots[2].vals[19] - 200.0).abs() < 1e-9, "{}", o.plots[2].vals[19]);
        assert!(o.plots[2].vals[18].is_nan(), "no ST before the MA is full");
        assert!(o.plots[4].vals.iter().all(|v| (*v - 100.0).abs() < 1e-9), "the 100 baseline is flat");
    }

    /// An install that wrote a bundled main-chart formula without `{主图}` gets the marker back,
    /// its own formula body untouched.
    #[test]
    fn mark_overlays_restores_the_main_chart_marker() {
        let d = std::env::temp_dir().join(format!("depth-marks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (f, _) = crate::tdx_library::LIBRARY.iter().find(|(_, s)| crate::tdx::overlay_src(s)).expect("an overlay formula");
        std::fs::write(d.join(f), "MA5:MA(C,5);").unwrap();
        mark_overlays(&d);
        let out = std::fs::read_to_string(d.join(f)).unwrap();
        assert!(crate::tdx::overlay_src(&out), "{out}");
        assert!(out.contains("MA5:MA(C,5);"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ta_matches_by_hand() {        let o = eval("export default (d: Data) => [plot(ta.sma(d.close, 3)), plot(ta.change(d.close, 2)), plot([1, 2])];", &bars(5));
        let v: Vec<Vec<f64>> = o.plots.iter().map(|p| p.vals.clone()).collect();
        assert!(v[0][..2].iter().all(|x| x.is_nan()));
        assert_eq!(v[0][2..], [101.0, 102.0, 103.0]);
        assert_eq!(v[1][2..], [2.0, 2.0, 2.0]);
        // a short plain array ends at the last bar
        assert!(v[2][..3].iter().all(|x| x.is_nan()) && v[2][3..] == [1.0, 2.0]);
    }

    #[test]
    fn errors_name_the_problem() {
        let e = eval("export default (d: Data) => { while (true) {} };", &bars(5)).err.unwrap();
        assert!(e.starts_with("stopped"), "{e}");
        let e = eval("export default (d: Data) => d.nope.map(x => x);", &bars(5)).err.unwrap();
        assert!(e.contains("nope") || e.contains("undefined"), "{e}");
        let e = eval("export default (d: Data => 1;", &bars(5)).err.unwrap();
        assert!(e.contains("line 1"), "{e}");
    }
}
