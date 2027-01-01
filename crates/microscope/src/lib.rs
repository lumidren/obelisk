//! The microscope: run the plant live, and follow any command down.
//!
//! * [`machine`] builds the controller and knows which address belongs to
//!   which program, line and variable.
//! * [`live`] runs it, notices events and keeps a checkpoint of every frame.
//! * [`trace`] replays a frame from its checkpoint with full recording and
//!   answers questions about it. Every hop shown on the page comes from there.
//! * [`board`] follows an output over the board to its terminal.
//! * [`server`] is a small web server for the page in `web/`.

pub mod board;
pub mod live;
pub mod machine;
pub mod server;
pub mod trace;
