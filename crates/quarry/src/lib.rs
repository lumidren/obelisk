//! `quarry`: the hardware description library of OBELISK.
//!
//! One design source, three outputs:
//!
//! * [`sim::Sim`], a fast cycle-accurate simulation of the word-level design,
//! * [`gate::Netlist`] with [`gate::GateSim`], the same design as individual
//!   gates and flip-flops,
//! * [`verilog::emit`], synthesizable Verilog, which [`vparse::parse`] reads
//!   back into a design so the two can be compared.
//!
//! Every signal keeps the source location of the line that created it, and
//! [`wave::Wave`] records values with those locations attached.
//!
//! [`equiv`] holds the checks that the three outputs agree, and [`fuzz`]
//! generates random designs to run those checks on.

pub mod dsl;
pub mod equiv;
pub mod examples;
pub mod fuzz;
pub mod gate;
pub mod ir;
pub mod native;
pub mod sim;
pub mod verilog;
pub mod vparse;
pub mod wave;

pub use gate::{GateSim, Netlist};
pub use ir::{mask, sext64, Builder, Design, NodeId, Op, Sig, SrcLoc};
pub use sim::{Sim, Snapshot};
pub use wave::Wave;
