// The runtime around the Structured Text program: sample every input, run
// one scan, commit the outputs once, report, and give the rest of the slot
// back. The control program sees only the process images __in and __out.
//
// What the field bus brought arrives as a message. If the communication task
// stops sending, its last word does not count any more.

reg OUT: u32 @ 0x10000700;
reg GPIO: u32 @ 0x10000400;
reg SPI_DATA: u32 @ 0x10000500;
reg SPI_BUSY: u32 @ 0x10000504;
reg SPI_DIV: u32 @ 0x10000508;
reg SPI_CS: u32 @ 0x1000050C;

var report: [u32; 11];
var bus: [u32; 3];

fn spi(v: u32) -> u32 {
    SPI_DATA = v;
    while SPI_BUSY != 0 { }
    return SPI_DATA;
}

// Loop current of a channel in microamperes. 4096 steps are 3.000 V across
// 137 ohm on the board: 21.898 mA.
fn current(channel: u32) -> u32 {
    SPI_CS = 2;
    spi(0x60 | (channel << 2));
    var v: u32 = spi(0) << 4;
    v = v | (spi(0) >> 4);
    SPI_CS = 0;
    return (v * 21898) >> 12;
}

fn main() {
    SPI_DIV = 1;
    var i: u32;
    while true {
        __in[0] = GPIO;
        i = 1;
        while i < 8 { __in[i] = current(i - 1); i = i + 1; }
        __in[8] = 0;
        if receive(2, bus) != 0 && info(7, 2) < 4 {
            __in[8] = bus[0]; __in[9] = bus[1]; __in[10] = bus[2];
        }
        scan();
        OUT = __out[0];
        i = 0;
        while i < 8 { report[i] = __in[i]; i = i + 1; }
        while i < 11 { report[i] = __out[i - 8]; i = i + 1; }
        send(0, report);
        send(1, report);
        yield();
    }
}
