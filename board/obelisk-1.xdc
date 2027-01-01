# Pins of the OBELISK-1 board for the XC7A100T-1FGG676C on its module.
# Written by board/tools/build.py from the netlist. Yosys and nextpnr have read it, Vivado has not.

set_property -dict { PACKAGE_PIN U22 IOSTANDARD LVCMOS33 } [get_ports clk50]
create_clock -period 20.000 [get_ports clk50]

set_property -dict { PACKAGE_PIN U2   IOSTANDARD LVCMOS33 } [get_ports {out_pins[0]}]   ;# DO0
set_property -dict { PACKAGE_PIN T2   IOSTANDARD LVCMOS33 } [get_ports {out_pins[1]}]   ;# DO1
set_property -dict { PACKAGE_PIN R1   IOSTANDARD LVCMOS33 } [get_ports {out_pins[2]}]   ;# DO2
set_property -dict { PACKAGE_PIN N1   IOSTANDARD LVCMOS33 } [get_ports {out_pins[3]}]   ;# DO3
set_property -dict { PACKAGE_PIN P6   IOSTANDARD LVCMOS33 } [get_ports {out_pins[4]}]   ;# DO4
set_property -dict { PACKAGE_PIN T4   IOSTANDARD LVCMOS33 } [get_ports {out_pins[5]}]   ;# DO5
set_property -dict { PACKAGE_PIN R3   IOSTANDARD LVCMOS33 } [get_ports {wdt_heartbeat}]   ;# HEARTBEAT
set_property -dict { PACKAGE_PIN K1   IOSTANDARD LVCMOS33 } [get_ports {healthy}]   ;# HEALTHY
set_property -dict { PACKAGE_PIN M6   IOSTANDARD LVCMOS33 } [get_ports {gpio_in[0]}]   ;# DI0
set_property -dict { PACKAGE_PIN N3   IOSTANDARD LVCMOS33 } [get_ports {gpio_in[1]}]   ;# DI1
set_property -dict { PACKAGE_PIN M4   IOSTANDARD LVCMOS33 } [get_ports {gpio_in[2]}]   ;# DI2
set_property -dict { PACKAGE_PIN H9   IOSTANDARD LVCMOS33 } [get_ports {gpio_in[3]}]   ;# DI3
set_property -dict { PACKAGE_PIN AB26 IOSTANDARD LVCMOS33 } [get_ports {rs485_de}]   ;# BUS_DE
set_property -dict { PACKAGE_PIN W25  IOSTANDARD LVCMOS33 } [get_ports {rs485_tx}]   ;# BUS_TX
set_property -dict { PACKAGE_PIN W21  IOSTANDARD LVCMOS33 } [get_ports {rs485_rx}]   ;# BUS_RX
set_property -dict { PACKAGE_PIN AB24 IOSTANDARD LVCMOS33 } [get_ports {spi_cs_n[0]}]   ;# FLASH_CS
set_property -dict { PACKAGE_PIN Y22  IOSTANDARD LVCMOS33 } [get_ports {spi_miso}]   ;# SPI_MISO
set_property -dict { PACKAGE_PIN V23  IOSTANDARD LVCMOS33 } [get_ports {spi_mosi}]   ;# SPI_MOSI
set_property -dict { PACKAGE_PIN U21  IOSTANDARD LVCMOS33 } [get_ports {spi_sclk}]   ;# SPI_SCLK
set_property -dict { PACKAGE_PIN T24  IOSTANDARD LVCMOS33 } [get_ports {spi_cs_n[1]}]   ;# ADC_CS
set_property -dict { PACKAGE_PIN H26  IOSTANDARD LVCMOS33 } [get_ports {key}]   ;# KEY
set_property -dict { PACKAGE_PIN E26  IOSTANDARD LVCMOS33 } [get_ports {uart0_tx}]   ;# CON_TX
set_property -dict { PACKAGE_PIN E25  IOSTANDARD LVCMOS33 } [get_ports {uart0_rx}]   ;# CON_RX

# After loading, pins without a function are pulled down. While the chip loads, a pin of its own, PUDC_B, decides
# about pull-ups, and the module leaves it open. The board counts on neither: no heartbeat, no relay, no load.
set_property BITSTREAM.CONFIG.UNUSEDPIN PULLDOWN [current_design]
