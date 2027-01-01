// Plays the recorded input pins into obelisk_top and compares every output pin
// in every clock cycle with what the project's own simulator said.
//   +pins=<file>     the recording, pins.txt
//   +cycles=<n>      stop earlier than the recording does
`timescale 1ns/1ps

module replay;
  reg clk50 = 0;
  always #10 clk50 = ~clk50;

  reg [7:0] in = 8'h05;    // both serial lines idle
  wire [14:0] out;
  obelisk_top dut (
    .clk50(clk50),
    .key(in[7]), .gpio_in(in[6:3]), .rs485_rx(in[2]), .spi_miso(in[1]), .uart0_rx(in[0]),
    .out_pins(out[14:9]), .wdt_heartbeat(out[8]), .healthy(out[7]),
    .rs485_de(out[6]), .rs485_tx(out[5]), .spi_cs_n(out[4:3]),
    .spi_mosi(out[2]), .spi_sclk(out[1]), .uart0_tx(out[0])
  );

  reg [1023:0] name;
  integer f, got, changes, limit;
  reg [63:0] cycle, next;
  reg [7:0] next_in;
  reg [14:0] want, next_out;

  initial begin
    if (!$value$plusargs("pins=%s", name)) name = "pins.txt";
    if (!$value$plusargs("cycles=%d", limit)) limit = 0;
    f = $fopen(name, "r");
    if (f == 0) begin $display("FAIL no recording"); $finish; end
    got = $fscanf(f, "%h %h %h", next, next_in, next_out);
    changes = 0;
    cycle = 0;
    // The first cycle of the recording is the first one without reset.
    @(negedge dut.rst);
    forever begin
      if (cycle == next) begin
        in = next_in;
        want = next_out;
        changes = changes + 1;
        got = $fscanf(f, "%h %h %h", next, next_in, next_out);
        if (got != 3 || (limit != 0 && cycle >= limit)) begin
          // A recording that is empty or cut short proves nothing.
          if (got == 3 ? limit < 1000 : cycle < 1000) $display("FAIL the recording has only %0d cycles", cycle);
          else $display("replay: ok, %0d cycles, %0d changes, every output pin the same", cycle, changes - 1);
          $finish;
        end
      end
      @(negedge dut.clk10);
      if (out !== want) begin
        $display("FAIL cycle %0d: pins %b, expected %b", cycle, out, want);
        $finish;
      end
      @(posedge dut.clk10);
      #1 cycle = cycle + 1;
    end
  end
endmodule
