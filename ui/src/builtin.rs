//! 内置主图指标: the indicators Depth draws itself over the candles. They have no source in the app to
//! edit, so each one either names the Tongdaxin formula the formula manager writes out on Modify (so the
//! built-in can be edited as a formula), or has none and only offers its toggle and its parameters.
use crate::l;

/// The chart switch a built-in main-chart indicator turns on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Switch { Ma, Boll, Vwap, Sr, Footprint, Liqmap, Walls, Mark }

/// One built-in main-chart indicator: the name the indicator lists show, its switch on the chart, and
/// the Tongdaxin formula `Modify` copies to a file (`None`: painted in code, no formula to copy).
pub struct Main {
    pub name: &'static str,
    pub switch: Switch,
    /// perp-only overlays are not offered on a spot chart
    pub perp_only: bool,
    pub source: Option<&'static str>,
}

impl Main {
    /// The key the formula manager lists the item under (`sys:<name>`).
    pub fn key(&self) -> String { format!("sys:{}", self.name) }
    /// The editable copy's file stem: `MA`, `BOLL`, ...
    pub fn stem(&self) -> String { self.name.replace(['/', ' '], "_") }
}

/// The built-in formula of an editable built-in: the same lines the chart draws, in Tongdaxin syntax.
const MA_SRC: &str = "{名称: MA}\n{主图}\n{参数: N1(1,1000,7); N2(1,1000,25); N3(1,1000,99)}\n\
MA1:MA(CLOSE,N1),COLORF0B90B;\nMA2:MA(CLOSE,N2),COLORE05BC4;\nMA3:MA(CLOSE,N3),COLOR9B8CF0;\n";

const BOLL_SRC: &str = "{名称: BOLL}\n{主图}\n{参数: N(1,500,20); K(0.1,10,2)}\n\
MID:MA(CLOSE,N);\nUPPER:MID+K*STD(CLOSE,N);\nLOWER:MID-K*STD(CLOSE,N);\n\
DRAWBAND(UPPER,RGB(41,98,255),LOWER,RGB(41,98,255));\n";

/// One built-in sub-chart indicator: the name the formula manager lists, the key of the pane it
/// draws in, and the Tongdaxin formula `Modify` copies to a file (`None`: drawn from live market
/// data with no formula to copy).
pub struct Sub {
    pub name: &'static str,
    pub pane_key: &'static str,
    pub source: Option<&'static str>,
}

impl Sub {
    /// The editable copy's file stem: the name with path-unsafe characters replaced.
    pub fn stem(&self) -> String { self.name.replace(['/', ' '], "_") }
}

const VOL_SRC: &str = "{名称: VOL}\nVOL:VOLUME,COLORSTICK;\n";
const CVD_SRC: &str = "{名称: CVD}\nCVD:CVD;\n";
const OI_SRC: &str = "{名称: OI}\nOI:OI;\n";
const FUNDING_SRC: &str = "{名称: Funding}\n{参数: N(1,100000,10000)}\nFUNDING:FUNDING*N;\n";
const BASIS_SRC: &str = "{名称: Basis}\nBASIS:BASIS;\n";
const RSI_SRC: &str = "{名称: RSI}\n{参数: N(1,1000,14)}\nLC:=REF(CLOSE,1);\nRSI:SMA(MAX(CLOSE-LC,0),N,1)/SMA(ABS(CLOSE-LC),N,1)*100;\n";
const MACD_SRC: &str = "{名称: MACD}\n{参数: N1(1,1000,12); N2(1,1000,26); N3(1,1000,9)}\n\
DIF:EMA(CLOSE,N1)-EMA(CLOSE,N2),RGB(41,98,255);\nDEA:EMA(DIF,N3),RGB(255,109,0);\nMACD:DIF-DEA,COLORSTICK;\n";
const DELTA_SRC: &str = "{名称: Delta}\nDELTA:BUYVOL-SELLVOL,COLORSTICK;\n";

/// Every built-in sub-pane indicator, in the order their panes are listed (`Pane::key()`).
pub const SUB: &[Sub] = &[
    Sub { name: "VOL", pane_key: "chart.vol", source: Some(VOL_SRC) },
    Sub { name: "CVD", pane_key: "chart.cvd", source: Some(CVD_SRC) },
    Sub { name: "OI", pane_key: "chart.oi", source: Some(OI_SRC) },
    Sub { name: "Long / short", pane_key: "chart.ls", source: None },
    Sub { name: "Funding", pane_key: "chart.funding", source: Some(FUNDING_SRC) },
    Sub { name: "Basis", pane_key: "chart.basis", source: Some(BASIS_SRC) },
    Sub { name: "Premium", pane_key: "chart.premium", source: None },
    Sub { name: "OFI", pane_key: "chart.ofi", source: None },
    Sub { name: "Book flow", pane_key: "chart.bookflow", source: None },
    Sub { name: "RSI", pane_key: "chart.rsi", source: Some(RSI_SRC) },
    Sub { name: "MACD", pane_key: "chart.macd", source: Some(MACD_SRC) },
    Sub { name: "Delta", pane_key: "chart.delta", source: Some(DELTA_SRC) },
    Sub { name: "IV", pane_key: "chart.iv", source: None },
    Sub { name: "Skew", pane_key: "chart.skew", source: None },
    Sub { name: "Fear", pane_key: "chart.fear", source: None },
];

/// The sub-chart built-in whose editable copy is `stem` (case-insensitive).
pub fn find_sub(stem: &str) -> Option<&'static Sub> {
    SUB.iter().find(|b| b.stem().eq_ignore_ascii_case(stem))
}

pub const MAIN: &[Main] = &[
    Main { name: "MA", switch: Switch::Ma, perp_only: false, source: Some(MA_SRC) },
    Main { name: "VWAP", switch: Switch::Vwap, perp_only: false, source: None },
    Main { name: "BOLL", switch: Switch::Boll, perp_only: false, source: Some(BOLL_SRC) },
    Main { name: "S/R", switch: Switch::Sr, perp_only: false, source: None },
    Main { name: "Footprint", switch: Switch::Footprint, perp_only: false, source: None },
    Main { name: "Liquidation map", switch: Switch::Liqmap, perp_only: true, source: None },
    Main { name: "Liquidity walls", switch: Switch::Walls, perp_only: false, source: None },
    Main { name: "Mark price", switch: Switch::Mark, perp_only: true, source: None },
];

/// The built-in whose name or `sys:` key matches `key` (case-insensitive).
pub fn find(key: &str) -> Option<&'static Main> {
    let key = key.strip_prefix("sys:").unwrap_or(key);
    MAIN.iter().find(|b| b.name.eq_ignore_ascii_case(key) || b.stem().eq_ignore_ascii_case(key))
}

/// What the formula manager shows for a built-in without a formula: why Modify does nothing.
pub fn no_formula() -> &'static str { l("Drawn by the chart itself, with no formula to copy") }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_editable_builtin_has_a_formula_that_parses() {
        for b in MAIN {
            let Some(src) = b.source else { continue };
            assert!(crate::tdx::overlay_src(src), "{} does not draw over the candles", b.name);
            let t = crate::tdx::Tdx::parse(src, &b.stem()).unwrap_or_else(|e| panic!("{}: {e}", b.name));
            assert_eq!(t.name(), b.name);
            assert!(!t.param_list().is_empty(), "{} has no parameter table", b.name);
        }
    }

    #[test]
    fn every_editable_sub_has_a_formula_that_parses_and_runs() {
        let bars: Vec<depth::agg::Bar> = (0..300).map(|i| {
            let x = i as f64;
            depth::agg::Bar { t: i as i64 * 60_000, o: 100.0 + x, h: 101.0 + x, l: 99.0 + x, c: 100.0 + x,
                vol: 10.0 + x % 7.0, buy: 4.0 + x % 3.0, sell: 6.0 + x % 4.0, oi: Some(1_000.0 + x),
                basis_bps: Some(2.0), funding_h: Some(1e-5), ..Default::default() }
        }).collect();
        for b in SUB {
            let Some(src) = b.source else { continue };
            let t = crate::tdx::Tdx::parse(src, &b.stem()).unwrap_or_else(|e| panic!("{}: {e}", b.name));
            assert_eq!(t.name(), b.name);
            assert!(!t.overlay(), "{} draws in a sub-pane", b.name);
            let o = t.run(&bars);
            assert_eq!(o.err, None, "{}", b.name);
            assert!(o.plots.iter().any(|p| p.vals.iter().any(|v| v.is_finite())), "{} draws nothing", b.name);
        }
    }

    #[test]
    fn names_and_switches_are_distinct() {
        for (i, a) in MAIN.iter().enumerate() {
            for b in &MAIN[i + 1..] {
                assert_ne!(a.name, b.name);
                assert_ne!(a.switch, b.switch, "{} and {} share a switch", a.name, b.name);
            }
        }
        assert_eq!(find("ma").map(|b| b.name), Some("MA"));
        assert_eq!(find("sys:BOLL").map(|b| b.name), Some("BOLL"));
        assert!(find("nope").is_none());
        for (i, a) in SUB.iter().enumerate() {
            for b in &SUB[i + 1..] {
                assert_ne!(a.name, b.name);
                assert_ne!(a.pane_key, b.pane_key, "{} and {} share a pane", a.name, b.name);
            }
        }
        assert_eq!(find_sub("macd").map(|b| b.name), Some("MACD"));
        assert!(find_sub("nope").is_none());
    }
}
