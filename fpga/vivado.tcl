# The whole way to a bitstream without opening the Vivado window:
#
#   python3 scripts/fpga.py --export
#   vivado -mode batch -source fpga/vivado.tcl
#
# NOT TESTED. There was no Vivado where this was written. If a line is wrong,
# fix it here.

set here [file normalize [file dirname [info script]]]
# The chip reads its boot ROM from a file beside obelisk.v.
cd $here/build

read_verilog [list $here/build/obelisk.v $here/obelisk_top.v]
read_xdc $here/../board/obelisk-1.xdc

synth_design -top obelisk_top -part xc7a100tfgg676-1
report_utilization -file utilization.rpt
opt_design
place_design
route_design

report_timing_summary -file timing.rpt
report_cdc -file cdc.rpt
report_drc -file drc.rpt
report_utilization -file utilization.rpt
write_bitstream -force obelisk_top.bit
