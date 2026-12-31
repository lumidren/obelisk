//! `flint`: the SoC as native code.
//!
//! The build script describes the SoC with `menhir`, turns the design into
//! Rust source with `quarry::native` and compiles it here. There is still one
//! design source; this is a faster way to run it. [`soc`] returns the usual
//! harness with the compiled code attached.

use menhir::tb::Soc;
use menhir::Cfg;
use quarry::native::Native;

#[rustfmt::skip]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/soc.rs"));
}

/// The compiled code for a configuration. Only the default configuration and
/// its baseline (all protections compiled out) exist.
pub fn native(cfg: &Cfg) -> Option<Native> {
    if *cfg == Cfg::default() {
        Some(Native { fingerprint: generated::FULL_FINGERPRINT, step: generated::full })
    } else if *cfg == Cfg::default().baseline() {
        Some(Native { fingerprint: generated::BASELINE_FINGERPRINT, step: generated::baseline })
    } else {
        None
    }
}

/// The SoC with `rom` in its boot ROM, running on compiled code.
pub fn soc(cfg: &Cfg, rom: &[u32]) -> Soc {
    let mut s = Soc::new(cfg, rom);
    s.sim.attach(native(cfg).expect("no compiled code for this configuration"));
    s
}
