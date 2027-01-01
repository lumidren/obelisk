// Stand-ins for the two Xilinx cells of obelisk_top.v, for simulation only.
// The clock manager here just divides by five. It says nothing about the real one.
`timescale 1ns/1ps

module MMCME2_BASE #(
  parameter real CLKIN1_PERIOD = 0.0,
  parameter integer DIVCLK_DIVIDE = 1,
  parameter real CLKFBOUT_MULT_F = 5.0,
  parameter real CLKOUT0_DIVIDE_F = 1.0
) (
  input wire CLKIN1, input wire CLKFBIN, input wire RST, input wire PWRDWN,
  output wire CLKFBOUT, output wire CLKOUT0, output wire LOCKED
);
  // Both edges of the input counted: five half periods up, five down.
  reg [3:0] n = 0;
  reg out = 0;
  reg [3:0] seen = 0;
  always @(CLKIN1) begin
    if (n == 4) begin
      n <= 0;
      out <= ~out;
      if (!out && seen != 15) seen <= seen + 1;
    end else n <= n + 1;
  end
  assign CLKOUT0 = out;
  assign CLKFBOUT = CLKIN1;
  assign LOCKED = seen >= 4;
endmodule

module BUFG (input wire I, output wire O);
  assign O = I;
endmodule
