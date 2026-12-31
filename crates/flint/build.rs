//! Generates the compiled form of the SoC, one function per configuration.

use menhir::{build, Cfg};
use std::fmt::Write;

fn main() {
    let mut out = String::new();
    for (name, cfg) in [("full", Cfg::default()), ("baseline", Cfg::default().baseline())] {
        let d = build(&cfg, &[]);
        writeln!(out, "pub const {}_FINGERPRINT: u64 = {:#x};", name.to_uppercase(), quarry::native::fingerprint(&d)).unwrap();
        out.push_str(&quarry::native::emit(&d, name));
    }
    let dir = std::env::var("OUT_DIR").unwrap();
    std::fs::write(std::path::Path::new(&dir).join("soc.rs"), out).unwrap();
}
