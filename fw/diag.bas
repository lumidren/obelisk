// Diagnostics: tells the console when the control program reports trouble
// or the kernel has seen a fault. It can read the control task's report and
// nothing else, and nothing waits for it.

reg UART_DATA: u32 @ 0x10000100;
reg UART_STATUS: u32 @ 0x10000104;

var report: [u32; 11];

fn put(c: u32) {
    while (UART_STATUS & 1) != 0 { }
    UART_DATA = c;
}

fn digit(v: u32) {
    if v < 10 { put('0' + v); } else { put('a' + v - 10); }
}

fn main() {
    var last: u32 = 0;
    while true {
        if receive(0, report) != 0 {
            var now: u32 = (report[10] & 0xFF) | ((info(3, 1) & 15) << 8);
            if now != last {
                last = now;
                put('t');
                if (now & 0xF0) != 0 { digit((now >> 4) & 15); }
                digit(now & 15);
                put('f'); digit(now >> 8);
                put(10);
            }
        }
        yield();
    }
}
