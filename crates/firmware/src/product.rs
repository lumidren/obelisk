//! The firmware of the water plant controller: which tasks there are, what
//! they own, when they run.

use crate::{device, Channel, Source, System, Task};

pub const WATER_ST: &str = include_str!("../../../fw/water.st");
pub const CONTROL_BAS: &str = include_str!("../../../fw/control.bas");
pub const DIAG_BAS: &str = include_str!("../../../fw/diag.bas");

/// Frame length in clock cycles: 10 ms at 10 MHz.
pub const FRAME: u32 = 100_000;
/// The control program counts 100 ms per scan although a frame lasts 10 ms:
/// plant time runs ten times faster than controller time, so that a tank
/// fills while somebody watches. This is a property of the demonstration.
pub const SCAN_MS: u32 = 100;
pub const CONTROL_BASE: u32 = 0x8000_8000;
pub const GUEST_BASE: u32 = 0x8001_0000;
/// Code and data of each task.
pub const REGION: u32 = 0x4000;

/// The system with every protection, or the comparison build without any.
/// `guest` replaces the diagnostics task.
pub fn system(protected: bool, guest: Option<Source>) -> System {
    let task = |name, source, base, devices| Task { name, source, base, code_size: REGION, data_size: REGION, devices };
    let control = Source::St { program: if protected { WATER_ST.into() } else { trusting() }, dt_ms: SCAN_MS, runtime: CONTROL_BAS.into() };
    System {
        tasks: vec![
            task("control", control, CONTROL_BASE, vec![device::OUT, device::GPIO, device::SPI0]),
            task("diag", guest.unwrap_or(Source::Basalt(DIAG_BAS.into())), GUEST_BASE, vec![device::UART0, device::RS485]),
        ],
        control: 0,
        frame: FRAME,
        margin: 4_000,
        slots: vec![(0, 0), (1, 60_000)],
        channels: vec![Channel { from: 0, to: 1, words: 11 }],
        // Valve closed, pumps off, alarm on.
        safe_word: 0x10,
        bounds_checks: protected,
        tags: protected,
        pmp: protected,
    }
}

/// The control program with its plausibility checks taken out.
pub fn trusting() -> String {
    let mut s = WATER_ST.to_string();
    for v in ["raw_bad", "clear_bad", "flow_bad", "cl_bad"] {
        let set = format!("THEN {v} := TRUE;");
        assert!(s.contains(&set), "water.st no longer sets {v} this way");
        s = s.replace(&set, &format!("THEN {v} := FALSE;"));
    }
    s
}
