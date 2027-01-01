// The communication task: master on the RS-485 bus, Modbus RTU at 19200 baud
// with even parity, the default of the serial line specification (2.5.1 and
// 3.2). It asks one thing at a time and hands the control task only values
// from replies that passed every check in fw/modbus.bas.
//
// Station 1, intake:          input register 0     position of V-101, thousandths
//                             input register 1     river level, millimetres
// Station 2, operator panel:  holding register 0   wanted chlorine, 0.01 mg/l
//                             registers 16 to 20   display: raw level and clear
//                             level in mm, chlorine in 0.01 mg/l, outputs,
//                             what is wrong
//
// The receiver finds the end of a frame, a silence of 3.5 characters, and
// marks frames that are torn by more than 1.5. A whole frame fits in its
// FIFO, so this task looks at the bus once per slot and never waits for it.

reg RS_DATA: u32 @ 0x10000600;
reg RS_STATUS: u32 @ 0x10000604;
reg RS_DIV: u32 @ 0x10000608;
reg RS_CTRL: u32 @ 0x1000060C;
reg RS_CLEAR: u32 @ 0x10000610;

const STATUS_OVERRUN: u32 = 0x10;
const STATUS_GAP: u32 = 0x20;

// Channels.
const FROM_CONTROL: u32 = 1;
const TO_CONTROL: u32 = 2;

// Frames to wait for a reply, and unanswered requests in a row after which a
// station counts as lost.
const PATIENCE: u32 = 12;
const TOO_MANY: u32 = 3;

var request: [u8; 32];
var reply: [u8; 32];
var got: u32;            // characters received, also those that did not fit
var line_bad: bool;
var display: [u32; 5];
var report: [u32; 11];
var bus: [u32; 3];       // stations that answer, valve position, wanted chlorine
var misses: [u32; 2] = [3, 3];
var refused: [u32; 8];   // replies thrown away, by reason

fn drop_everything() {
    while (RS_DATA & 0x80000000) == 0 { }
    RS_CLEAR = STATUS_GAP | STATUS_OVERRUN;
    got = 0;
    line_bad = false;
}

fn collect() {
    if (RS_STATUS & STATUS_OVERRUN) != 0 { line_bad = true; }
    var v: u32 = RS_DATA;
    while (v & 0x80000000) == 0 {
        if (v & 0x100) != 0 { line_bad = true; }
        if got < len(reply) { reply[got] = v as u8; }
        got = got + 1;
        v = RS_DATA;
    }
    RS_CLEAR = STATUS_GAP | STATUS_OVERRUN;
}

fn transmit(n: u32) {
    drop_everything();
    var i: u32 = 0;
    while i < n { RS_DATA = request[i] as u32; i = i + 1; }
}

// Microamperes on a loop to parts of `full`.
fn scaled(current: u32, full: u32) -> u32 {
    if current <= 4000 { return 0; }
    return (current - 4000) * full / 16000;
}

fn ask(turn: u32) {
    if turn == 0 { transmit(ask_read(request, 1, READ_INPUT, 0, 2)); return; }
    if turn == 1 { transmit(ask_read(request, 2, READ_HOLDING, 0, 1)); return; }
    receive(FROM_CONTROL, report);
    display[0] = scaled(report[1], 3000);
    display[1] = scaled(report[2], 3000);
    display[2] = scaled(report[6], 200);
    display[3] = report[8] & 0xFFFF;
    display[4] = report[10] & 0xFFFF;
    transmit(ask_write(request, 2, 16, display));
}

fn take(turn: u32) {
    if turn == 0 { bus[1] = answer(reply, 0); }
    if turn == 1 { bus[2] = answer(reply, 0); }
}

fn main() {
    RS_DIV = 520;                       // 10 MHz / 521 = 19194 baud
    RS_CTRL = (39 << 8) | 0x11;         // even parity, torn frames, gap of 38.5 bits
    var turn: u32 = 0;
    var asked: u32;
    var done: bool = true;
    var good: bool;
    while true {
        if !done {
            good = false;
            var station: u32 = 0;
            if turn != 0 { station = 1; }
            if (RS_STATUS & STATUS_GAP) != 0 {
                collect();
                var why: u32 = judge(request, reply, got, line_bad);
                refused[why] = refused[why] + 1;
                // A reply from another station is dropped and the wait goes
                // on (serial line specification, 2.4.1).
                if why == BAD_STATION { drop_everything(); } else { done = true; }
                if why == GOOD { good = true; take(turn); }
            }
            if !done && info(0, 0) - asked > PATIENCE { done = true; }
            if done {
                if good { misses[station] = 0; } else {
                    if misses[station] < TOO_MANY { misses[station] = misses[station] + 1; }
                }
                turn = (turn + 1) % 3;
            }
        }
        if done {
            ask(turn);
            asked = info(0, 0);
            done = false;
        }
        bus[0] = 0;
        if misses[0] < TOO_MANY { bus[0] = 1; }
        if misses[1] < TOO_MANY { bus[0] = bus[0] | 2; }
        send(TO_CONTROL, bus);
        yield();
    }
}
