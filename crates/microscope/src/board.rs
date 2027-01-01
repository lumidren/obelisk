//! The last hop: where a chip output goes on the board.
//!
//! `board/scope.json` is written by `board/tools/build.py` from the netlist
//! and the routed copper, the same source the KiCad files are made from. It is
//! compiled in, so the page cannot show another board than the repository has.

use kit::Json;
use std::sync::OnceLock;

/// The layout for the page, as text.
pub const LAYOUT: &str = include_str!("../../../board/scope.json");

fn layout() -> &'static Json {
    static L: OnceLock<Json> = OnceLock::new();
    L.get_or_init(|| Json::parse(LAYOUT).expect("board/scope.json is JSON"))
}

/// The way of output `bit`: FPGA ball, module pin, the nets in order, the
/// parts between them, and the terminal. The copper of each net is counted
/// from the tracks, not taken from a summary.
pub fn way(bit: u32) -> Option<Json> {
    let l = layout();
    let way = l.get("ways")?.as_arr()?.iter().find(|w| w.get("bit").and_then(Json::as_i64) == Some(bit as i64))?;
    let Json::Obj(mut o) = way.clone() else { return None };
    let text = |j: &Json| j.as_str().unwrap_or("").to_string();
    let copper = way
        .get("nets")?
        .as_arr()?
        .iter()
        .map(|net| {
            let (mut segments, mut length) = (0u64, 0.0);
            for t in l.get("tracks")?.as_arr()? {
                let t = t.as_arr()?;
                if text(&t[2]) != text(net) {
                    continue;
                }
                let points: Vec<(f64, f64)> = t[3].as_arr()?.iter().filter_map(|p| Some((p.as_arr()?[0].as_f64()?, p.as_arr()?[1].as_f64()?))).collect();
                segments += points.len() as u64 - 1;
                length += points.windows(2).map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1)).sum::<f64>();
            }
            let vias = l.get("vias")?.as_arr()?.iter().filter(|v| v.as_arr().is_some_and(|v| text(&v[2]) == text(net))).count();
            Some(Json::obj(vec![("net", net.clone()), ("segments", Json::from(segments)), ("vias", Json::from(vias)), ("mm", Json::from((length * 10.0).round() / 10.0))]))
        })
        .collect::<Option<Vec<Json>>>()?;
    o.push(("copper".into(), Json::Arr(copper)));
    Some(Json::Obj(o))
}
