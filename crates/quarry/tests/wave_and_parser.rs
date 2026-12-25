//! Waveform recording, and the Verilog parser on text the emitter did not write.

use kit::Json;
use quarry::{examples, vparse, GateSim, Netlist, Sim, Wave};
use std::sync::Arc;

fn no_files(_: &str) -> Option<String> {
    None
}

#[test]
fn every_recorded_signal_has_a_source_location() {
    let d = Arc::new(examples::uart_tx());
    let mut sim = Sim::new(d.clone());
    let mut w = Wave::all_named(&d);
    sim.set("div", 3);
    sim.set("data", 0xA5);
    sim.set("start", 1);
    for _ in 0..60 {
        w.sample(&mut sim);
        sim.tick();
        sim.set("start", 0);
    }
    assert_eq!(w.len(), 60);
    assert!(w.probes.len() >= 8);
    for p in &w.probes {
        assert!(p.src.contains("src/examples.rs:"), "{} has location {}", p.name, p.src);
        let line: u32 = p.src.split(':').nth(1).unwrap().parse().unwrap();
        assert!(line > 0);
    }
    // The scoped signal keeps its module path.
    assert!(w.probe("baud.tick").is_some());
    // The frame on the wire: idle 1, start 0, then 0xA5 least significant bit first, stop 1.
    let tx = d.output("tx").unwrap();
    let mut wtx = Wave::new(&d, &[tx.id()]);
    let mut sim = Sim::new(d.clone());
    sim.set("div", 0);
    sim.set("data", 0xA5);
    sim.set("start", 1);
    let mut bits = Vec::new();
    for _ in 0..12 {
        wtx.sample(&mut sim);
        bits.push(sim.out("tx"));
        sim.tick();
        sim.set("start", 0);
    }
    assert_eq!(bits, vec![1, 0, 1, 0, 1, 0, 0, 1, 0, 1, 1, 1], "start, 0xA5 LSB first, stop");
    assert_eq!(wtx.cols[0], bits);
}

#[test]
fn waveform_values_changes_and_json() {
    let d = Arc::new(examples::counter());
    let mut sim = Sim::new(d.clone());
    let mut w = Wave::of(&d, &["count", "wrap", "en"]);
    sim.set("en", 1);
    for _ in 0..300 {
        w.sample(&mut sim);
        sim.tick();
    }
    assert_eq!(w.at("count", 0), Some(0));
    assert_eq!(w.at("count", 200), Some(200));
    assert_eq!(w.at("count", 256), Some(0));
    assert_eq!(w.at("wrap", 255), Some(1));
    assert_eq!(w.at("wrap", 254), Some(0));
    assert_eq!(w.at("count", 9999), None);
    let ch = w.changes(w.probe("wrap").unwrap());
    assert_eq!(ch, vec![(0, 0), (255, 1), (256, 0)]);

    let j = w.to_json();
    let text = j.compact();
    let back = Json::parse(&text).unwrap();
    let sigs = back.get("signals").unwrap().as_arr().unwrap();
    assert_eq!(sigs.len(), 3);
    let count = &sigs[0];
    assert_eq!(count.get("name").unwrap().as_str(), Some("count"));
    assert_eq!(count.get("width").unwrap().as_i64(), Some(8));
    assert_eq!(count.get("kind").unwrap().as_str(), Some("reg"));
    assert!(count.get("src").unwrap().as_str().unwrap().contains("examples.rs"));
    assert_eq!(count.get("values").unwrap().as_arr().unwrap()[255].as_str(), Some("ff"));
    assert_eq!(back.get("cycles").unwrap().as_arr().unwrap().len(), 300);
}

#[test]
fn vcd_has_scopes_definitions_and_value_changes() {
    let d = Arc::new(examples::uart_tx());
    let mut sim = Sim::new(d.clone());
    let mut w = Wave::all_named(&d);
    sim.set("div", 1);
    sim.set("data", 0x3C);
    sim.set("start", 1);
    for _ in 0..40 {
        w.sample(&mut sim);
        sim.tick();
    }
    let vcd = w.to_vcd();
    assert!(vcd.contains("$timescale"));
    assert!(vcd.contains("$scope module uart_tx $end"));
    assert!(vcd.contains("$scope module baud $end"));
    assert!(vcd.contains("$var wire 10 "), "the 10-bit shift register is declared");
    assert!(vcd.contains("$enddefinitions $end"));
    assert_eq!(vcd.matches("$scope").count(), vcd.matches("$upscope").count());
    assert!(vcd.contains("\n#0\n"));
    assert!(vcd.lines().filter(|l| l.starts_with('#')).count() > 10);
    assert!(vcd.lines().any(|l| l.starts_with("b1111111111 ")), "shift register idles at all ones");
}

#[test]
fn gate_level_waveform_matches_fast_waveform() {
    let d = Arc::new(examples::gcd());
    let nl = Arc::new(Netlist::lower(&d));
    let mut fast = Sim::new(d.clone());
    let mut gates = GateSim::new(nl, 1);
    let mut wf = Wave::all_named(&d);
    let mut wg = Wave::all_named(&d);
    for (name, v) in [("go", 1), ("x", 1071), ("y", 462)] {
        fast.set(name, v);
        gates.set_input_all(d.input(name).unwrap(), v);
    }
    for _ in 0..40 {
        wf.sample(&mut fast);
        wg.sample_gate(&mut gates, 0);
        fast.tick();
        gates.tick();
        fast.set("go", 0);
        gates.set_input_all(d.input("go").unwrap(), 0);
    }
    assert_eq!(wf.cols, wg.cols);
    assert_eq!(wf.cycles, wg.cycles);
    assert_eq!(fast.out("result"), 21, "gcd(1071, 462)");
    assert_eq!(fast.out("valid"), 1);
}

/// Hand-written Verilog with nested expressions, the way a person writes it.
#[test]
fn parser_accepts_hand_written_verilog() {
    let text = r#"
        // A saturating accumulator.
        module accum (
          input wire clk,
          input wire rst,
          input wire [7:0] x,
          input wire add,
          output wire [7:0] total,
          output wire full
        );
          reg [7:0] acc;
          wire [8:0] wide = {1'b0, acc} + {1'b0, x};   /* nine bits, to see the carry */
          wire over = wide[8];
          wire [7:0] next = over ? 8'hff : wide[7:0];
          always @(posedge clk) begin
            if (rst) acc <= 8'd0;
            else if (add && !full) acc <= next;
          end
          assign total = acc;
          assign full = &acc;
        endmodule
    "#;
    let d = Arc::new(vparse::parse(text, "accum.v", &no_files).unwrap());
    assert_eq!(d.regs.len(), 1);
    assert_eq!(d.inputs.len(), 2);
    let mut s = Sim::new(d.clone());
    s.set("add", 1);
    s.set("x", 100);
    s.tick();
    assert_eq!(s.out("total"), 100);
    s.tick();
    assert_eq!(s.out("total"), 200);
    s.tick();
    assert_eq!(s.out("total"), 255, "saturates");
    assert_eq!(s.out("full"), 1);
    s.set("x", 1);
    s.tick();
    assert_eq!(s.out("total"), 255, "holds when full");
    // A signal without a location comment points into the Verilog file.
    assert!(d.loc_of(d.find("over").unwrap().id()).starts_with("accum.v:"));
    // The parsed design lowers to gates like any other.
    let nl = Arc::new(Netlist::lower(&d));
    quarry::equiv::check_gates(&d, &nl, 400, 4, 9).unwrap();
}

#[test]
fn parser_handles_signed_operators_and_memories() {
    let text = r#"
        module m (input wire clk, input wire rst, input wire [7:0] a, input wire [7:0] b,
                  input wire [2:0] sh, input wire we, input wire [3:0] addr,
                  output wire lt, output wire [7:0] sra, output wire [7:0] srl, output wire [7:0] q);
          assign lt = $signed(a) < $signed(b);
          assign sra = $signed(a) >>> sh;
          assign srl = a >>> sh;
          reg [7:0] ram [0:15];
          reg [7:0] qr;
          always @(posedge clk) begin
            if (we) ram[addr] <= a;
          end
          always @(posedge clk) begin
            if (rst) qr <= 8'h00;
            else begin if (!we) qr <= ram[addr]; end
          end
          assign q = qr;
        endmodule
    "#;
    let d = Arc::new(vparse::parse(text, "m.v", &no_files).unwrap());
    assert_eq!(d.mems.len(), 1);
    assert_eq!(d.regs.len(), 0, "the read register became a synchronous read port");
    assert_eq!(d.mems[0].rports.iter().filter(|p| p.en.is_some()).count(), 1);
    let mut s = Sim::new(d);
    s.set("a", 0x90); // -112
    s.set("b", 0x10);
    s.set("sh", 2);
    assert_eq!(s.out("lt"), 1);
    assert_eq!(s.out("sra"), 0xE4);
    assert_eq!(s.out("srl"), 0x24, ">>> on an unsigned operand is a logical shift");
    s.set("we", 1);
    s.set("addr", 5);
    s.tick();
    s.set("we", 0);
    s.tick();
    assert_eq!(s.out("q"), 0x90);
}

#[test]
fn parser_rejects_what_is_outside_the_subset() {
    let wrap = |body: &str| {
        format!(
            "module t (input wire clk, input wire rst, input wire [7:0] a, input wire [3:0] b, output wire [7:0] y);\n{body}\nendmodule"
        )
    };
    let cases: &[(&str, &str)] = &[
        ("assign y = a + b;", "width"),
        ("assign y = a;\nassign y = a;", "twice"),
        ("assign y = nothing;", "unknown signal"),
        ("wire lt = $signed(a) < a;\nassign y = a;", "signed and unsigned"),
        ("assign y = a * a;", "expected"),
        ("assign y = a[b];", "constant index"),
        ("reg [7:0] r;\nalways @(posedge clk) r <= a;\nalways @(posedge clk) r <= a;\nassign y = r;", "two always blocks"),
        ("reg [7:0] r;\nalways @(negedge clk) r <= a;\nassign y = r;", "posedge"),
        ("reg [7:0] r;\nalways @(posedge clk) begin if (rst) r <= a; else r <= a; end\nassign y = r;", "constant"),
        ("wire [7:0] w;\nassign y = a;", "never assigned"),
        ("wire p = ~q;\nwire q = ~p;\nassign y = a;", "combinational loop"),
        ("assign y = 9'h100;", "width"),
        ("assign y = {a, 3};", "unsized"),
    ];
    for (body, expect) in cases {
        let r = vparse::parse(&wrap(body), "t.v", &no_files);
        match r {
            Ok(_) => panic!("accepted: {body}"),
            Err(e) => assert!(e.contains(expect), "for `{body}` expected '{expect}' in error: {e}"),
        }
    }
    // A loop through pre-declared wires is found by the design check.
    let looped = wrap("wire p;\nwire q;\nassign p = ~q;\nassign q = p;\nassign y = a;");
    let e = vparse::parse(&looped, "t.v", &no_files).unwrap_err();
    assert!(e.contains("combinational loop"), "{e}");
    assert!(vparse::parse("module x (input wire a); endmodule", "x.v", &no_files).is_err(), "no clk/rst");
    assert!(vparse::parse("module", "x.v", &no_files).is_err());
}
