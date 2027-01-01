// OBELISK-1 on the XC7A100T: the 50 MHz of the module become the 10 MHz the
// chip counts on, the reset is released cleanly, and the chip's pins get the
// names of board/obelisk-1.xdc. Written by hand; obelisk.v is generated.
`default_nettype none

module obelisk_top (
  input  wire       clk50,
  input  wire       key,
  input  wire [3:0] gpio_in,
  input  wire       rs485_rx,
  input  wire       spi_miso,
  input  wire       uart0_rx,
  output wire [5:0] out_pins,
  output wire       wdt_heartbeat,
  output wire       healthy,
  output wire       rs485_de,
  output wire       rs485_tx,
  output wire [1:0] spi_cs_n,
  output wire       spi_mosi,
  output wire       spi_sclk,
  output wire       uart0_tx
);

  // 50 MHz * 20 = 1000 MHz inside the clock manager, / 100 = 10 MHz.
  wire clk10_raw, clk10, feedback, locked;
  MMCME2_BASE #(
    .CLKIN1_PERIOD(20.0),
    .DIVCLK_DIVIDE(1),
    .CLKFBOUT_MULT_F(20.0),
    .CLKOUT0_DIVIDE_F(100.0)
  ) clock (
    .CLKIN1(clk50), .CLKFBIN(feedback), .CLKFBOUT(feedback),
    .CLKOUT0(clk10_raw), .LOCKED(locked),
    .RST(1'b0), .PWRDWN(1'b0)
  );
  BUFG clock_net (.I(clk10_raw), .O(clk10));

  // Reset comes at once when the clock is lost and goes eight clean edges
  // after it is back. The registers start as ones when the chip is loaded.
  (* ASYNC_REG = "TRUE" *) reg [7:0] held = 8'hFF;
  always @(posedge clk10 or negedge locked)
    if (!locked) held <= 8'hFF;
    else         held <= {held[6:0], 1'b0};
  wire rst = held[7];

  // The chip has 16 inputs and 16 outputs; the board has 4 and 6.
  wire [15:0] out;
  assign out_pins = out[5:0];

  obelisk chip (
    .clk(clk10), .rst(rst),
    .key(key), .gpio_in({12'd0, gpio_in}), .rs485_rx(rs485_rx), .spi_miso(spi_miso), .uart0_rx(uart0_rx),
    .out_pins(out), .wdt_heartbeat(wdt_heartbeat), .healthy(healthy),
    .rs485_de(rs485_de), .rs485_tx(rs485_tx),
    .spi_cs_n(spi_cs_n), .spi_mosi(spi_mosi), .spi_sclk(spi_sclk), .uart0_tx(uart0_tx)
  );
endmodule

`default_nettype wire
