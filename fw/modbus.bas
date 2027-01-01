// Modbus RTU frames, as a master sees them: build a request, judge a reply.
//
// Sources: MODBUS Application Protocol Specification V1.1b3 (functions 03,
// 04 and 16: sections 6.3, 6.4, 6.12; exceptions: section 7) and MODBUS over
// Serial Line V1.02 (frame: section 2.5.1; CRC: section 6.2.2).
//
// A frame is: station, function, data, CRC low byte, CRC high byte. Numbers
// in the data are two bytes, high byte first. The longest frame is 256 bytes.
//
// FRAME_CHECKS is generated. It is false only in the comparison build, which
// takes the data out of whatever arrives.

const READ_HOLDING: u32 = 3;
const READ_INPUT: u32 = 4;
const WRITE_SEVERAL: u32 = 16;

// Why a reply was thrown away.
const GOOD: u32 = 0;
const BAD_LINE: u32 = 1;       // parity, framing, torn frame or overrun
const BAD_LENGTH: u32 = 2;
const BAD_CRC: u32 = 3;
const BAD_STATION: u32 = 4;
const BAD_FUNCTION: u32 = 5;
const BAD_CONTENT: u32 = 6;    // byte count, or an echo that is not one
const REFUSAL: u32 = 7;        // a proper exception reply

fn crc16(f: &[u8], n: u32) -> u32 {
    var crc: u32 = 0xFFFF;
    var i: u32 = 0;
    while i < n {
        crc = crc ^ (f[i] as u32);
        var k: u32 = 0;
        while k < 8 {
            if (crc & 1) != 0 { crc = (crc >> 1) ^ 0xA001; } else { crc = crc >> 1; }
            k = k + 1;
        }
        i = i + 1;
    }
    return crc;
}

fn get16(f: &[u8], at: u32) -> u32 {
    return ((f[at] as u32) << 8) | (f[at + 1] as u32);
}

fn put16(f: &mut [u8], at: u32, v: u32) {
    f[at] = (v >> 8) as u8;
    f[at + 1] = v as u8;
}

// Add the CRC behind `n` bytes. Returns the length of the whole frame.
fn close_frame(f: &mut [u8], n: u32) -> u32 {
    var crc: u32 = crc16(f, n);
    f[n] = crc as u8;
    f[n + 1] = (crc >> 8) as u8;
    return n + 2;
}

// Ask a station for `count` registers from `first`.
fn ask_read(f: &mut [u8], station: u32, function: u32, first: u32, count: u32) -> u32 {
    f[0] = station as u8;
    f[1] = function as u8;
    put16(f, 2, first);
    put16(f, 4, count);
    return close_frame(f, 6);
}

// Tell a station to set registers from `first` to `v`.
fn ask_write(f: &mut [u8], station: u32, first: u32, v: &[u32]) -> u32 {
    f[0] = station as u8;
    f[1] = WRITE_SEVERAL as u8;
    put16(f, 2, first);
    put16(f, 4, len(v));
    f[6] = (2 * len(v)) as u8;
    var i: u32 = 0;
    while i < len(v) { put16(f, 7 + 2 * i, v[i]); i = i + 1; }
    return close_frame(f, 7 + 2 * len(v));
}

// Is `r`, `n` bytes long, the answer to the request `f`? `line_bad` says that
// the receiver had something to complain about. Nothing in the frame is used
// before the CRC has been checked, and nothing is used that was not asked for.
fn judge(f: &[u8], r: &[u8], n: u32, line_bad: bool) -> u32 {
    if !FRAME_CHECKS { return GOOD; }
    if line_bad { return BAD_LINE; }
    var write: bool = f[1] as u32 == WRITE_SEVERAL;
    var data: u32 = 2 * get16(f, 4);
    var want: u32 = 8;
    if !write { want = 5 + data; }
    // An exception reply has five bytes. No other length can be right.
    if n != want && n != 5 { return BAD_LENGTH; }
    if crc16(r, n - 2) != ((r[n - 2] as u32) | ((r[n - 1] as u32) << 8)) { return BAD_CRC; }
    if r[0] != f[0] { return BAD_STATION; }
    if r[1] as u32 == (f[1] as u32 | 0x80) {
        if n != 5 { return BAD_LENGTH; }
        return REFUSAL;
    }
    if r[1] != f[1] { return BAD_FUNCTION; }
    if n != want { return BAD_LENGTH; }
    if write {
        // The echo repeats first register and count.
        if get16(r, 2) != get16(f, 2) || get16(r, 4) != get16(f, 4) { return BAD_CONTENT; }
        return GOOD;
    }
    if r[2] as u32 != data { return BAD_CONTENT; }
    return GOOD;
}

// Register `i` of a reply to a read.
fn answer(r: &[u8], i: u32) -> u32 { return get16(r, 3 + 2 * i); }
