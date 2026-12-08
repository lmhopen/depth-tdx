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
    }
}
