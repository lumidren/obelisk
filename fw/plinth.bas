// plinth: the boot ROM of OBELISK.
//
// It starts the newest firmware image that carries a valid signature under
// the public key built into this ROM and is not older than the version floor.
// With the key switch on it first offers to take a new image over the
// console. Before it starts an image it locks the flash's chip select, so
// nothing else can write the flash: an update only gets in through the checks.
//
// The signature is LMS (RFC 8554), type LMS_SHA256_M32_H10 with
// LMOTS_SHA256_N32_W4. The names in `verified` follow algorithms 4b and 6a.
//
// The generated constants KEY_I (four words) and KEY_ROOT (eight words) are
// the public key. CHECKED is false only in the comparison build, which takes
// any image. The image is copied to RAM first and checked there: what
// was verified is what runs.
//
// Flash:   0x000000  boot control block, copy 0
//          0x001000  boot control block, copy 1
//          0x010000  slot 0        0x030000  slot 1
// Slot:    +0x000  header, 16 words    +0x040  signature    +0xB00  payload
// Header:  magic, version, floor, entry, segments, payload bytes,
//          four times (address, bytes), two words zero. Little endian.
// Control: magic, sequence, active slot, floor, version of the active image,
//          first four words of the SHA-256 of these five. Both copies are
//          the same except while an update is being finished.
//
// Console, in update mode. ROM: U = send, R = ready for the next page,
// K = accepted, E and a digit = refused. Host: I, length (4 bytes), pages.

reg SYS_STATUS: u32 @ 0x10000004;
reg UART_DATA: u32 @ 0x10000100;
reg UART_STATUS: u32 @ 0x10000104;
reg SPI_DATA: u32 @ 0x10000500;
reg SPI_BUSY: u32 @ 0x10000504;
reg SPI_DIV: u32 @ 0x10000508;
reg SPI_CS: u32 @ 0x1000050C;
reg SPI_LOCK: u32 @ 0x10000510;

const IMAGE_MAGIC: u32 = 0x4B4C424F;    // OBLK
const CONTROL_MAGIC: u32 = 0x4B434242;  // BBCK
const SLOT0: u32 = 0x010000;
const SLOT_BYTES: u32 = 0x020000;
const PAYLOAD_AT: u32 = 0xB00;
const RAM: u32 = 0x80000000;
const RAM_LIMIT: u32 = 0x8001E000;      // this ROM's own data is above
const RAM_ROOM: u32 = 0x1E000;

// Why an image was refused.
const FINE: u32 = 0;
const BAD_HEADER: u32 = 1;
const TOO_OLD: u32 = 2;
const BAD_SIGNATURE: u32 = 3;
const BAD_TRANSFER: u32 = 4;

// Halt codes: 0x50, then the reasons for slot 0 and slot 1, a digit each.
const HALT_NO_IMAGE: u32 = 0x5000;
const HALT_NO_CONTROL: u32 = 0x50FF;
const HALT_FLASH: u32 = 0x5FFF;

// SPI flash commands. Source: include/linux/mtd/spi-nor.h, Linux 6.12.
const READ: u32 = 0x03;
const WRITE_ENABLE: u32 = 0x06;
const PAGE_PROGRAM: u32 = 0x02;
const ERASE_4K: u32 = 0x20;
const READ_STATUS: u32 = 0x05;

var header: [u32; 16];
var sig: [u32; 627];
var control: [u32; 9];
var newest: u32;       // which copy of the control block is in force
var page: [u8; 256];

// ---- flash ------------------------------------------------------------------

fn spi(v: u32) -> u32 {
    SPI_DATA = v;
    while SPI_BUSY != 0 { }
    return SPI_DATA;
}

fn flash_command(command: u32, address: u32) {
    SPI_CS = 1;
    spi(command);
    spi((address >> 16) & 0xFF);
    spi((address >> 8) & 0xFF);
    spi(address & 0xFF);
}

fn read_le() -> u32 {
    var v: u32 = spi(0);
    v = v | (spi(0) << 8);
    v = v | (spi(0) << 16);
    return v | (spi(0) << 24);
}

fn swap(v: u32) -> u32 {
    return (v >> 24) | ((v >> 8) & 0xFF00) | ((v << 8) & 0xFF0000) | (v << 24);
}

fn write_enable() {
    SPI_CS = 1;
    spi(WRITE_ENABLE);
    SPI_CS = 0;
}

fn flash_wait() {
    var tries: u32 = 0;
    var busy: bool = true;
    while busy {
        SPI_CS = 1;
        spi(READ_STATUS);
        busy = (spi(0) & 1) != 0;
        SPI_CS = 0;
        tries = tries + 1;
        if tries == 1000000 { halt(HALT_FLASH); }
    }
}

fn flash_erase(address: u32) {
    write_enable();
    flash_command(ERASE_4K, address);
    SPI_CS = 0;
    flash_wait();
}

fn flash_program(address: u32, data: &[u8]) {
    write_enable();
    flash_command(PAGE_PROGRAM, address);
    var i: u32 = 0;
    while i < len(data) { spi(data[i] as u32); i = i + 1; }
    SPI_CS = 0;
    flash_wait();
}

// ---- control block ------------------------------------------------------------

fn control_digest(b: &[u32]) {
    sha_begin();
    var i: u32 = 0;
    while i < 5 { sha_word(b[i]); i = i + 1; }
    sha_end();
}

fn read_control(copy: u32, b: &mut [u32]) -> bool {
    flash_command(READ, copy << 12);
    var i: u32 = 0;
    while i < 9 { b[i] = read_le(); i = i + 1; }
    SPI_CS = 0;
    if b[0] != CONTROL_MAGIC || b[2] > 1 { return false; }
    control_digest(b);
    return b[5] == sha_h[0] && b[6] == sha_h[1] && b[7] == sha_h[2] && b[8] == sha_h[3];
}

// Write the control block over one copy.
fn write_control(copy: u32) {
    var i: u32 = 0;
    while i < 36 {
        page[i] = (control[i / 4] >> (8 * (i % 4))) as u8;
        i = i + 1;
    }
    flash_erase(copy << 12);
    flash_program(copy << 12, page[0..36]);
}

// Take the newer of the two valid copies. If the other one is damaged or
// older, bring it up to date before anything else happens: from here on
// either copy alone is enough to know the version floor.
fn find_control() -> bool {
    var other: [u32; 9];
    var first: bool = read_control(0, control);
    var second: bool = read_control(1, other);
    if !first && !second { return false; }
    var same: bool = first && second;
    var i: u32 = 0;
    while i < 9 { if control[i] != other[i] { same = false; } i = i + 1; }
    newest = 0;
    if second && (!first || (other[1] - control[1]) as i32 > 0) {
        newest = 1;
        i = 0;
        while i < 9 { control[i] = other[i]; i = i + 1; }
    }
    if !same { write_control(1 - newest); }
    return true;
}

// Put a changed control block in force. The older copy goes first: until its
// last byte is in place the newer one stays in force. Then the other copy
// follows, so that no old version floor is left in the flash. If the power
// fails in between, `find_control` finishes the job at the next start.
fn commit_control() {
    control[1] = control[1] + 1;
    control_digest(control);
    var i: u32 = 0;
    while i < 4 { control[5 + i] = sha_h[i]; i = i + 1; }
    write_control(1 - newest);
    write_control(newest);
    newest = 1 - newest;
}

// ---- signature ------------------------------------------------------------------

fn sha_identity(q: u32) {
    sha_begin();
    var i: u32 = 0;
    while i < 4 { sha_word(KEY_I[i]); i = i + 1; }
    sha_word(q);
}

// Continue Winternitz chain `i` in place from step `from` to 15. One hash is
// exactly one block: I, q, i, j, the 32-byte value, padding.
fn finish_chain(q: u32, i: u32, from: u32, v: &mut [u32]) {
    var j: u32 = from;
    var k: u32;
    while j < 15 {
        k = 0;
        while k < 4 { sha_w[k] = KEY_I[k]; k = k + 1; }
        sha_w[4] = q;
        sha_w[5] = (i << 16) | (j << 8) | (v[0] >> 24);
        k = 0;
        while k < 7 { sha_w[6 + k] = (v[k] << 8) | (v[k + 1] >> 24); k = k + 1; }
        sha_w[13] = (v[7] << 8) | 0x80;
        sha_w[14] = 0;
        sha_w[15] = 440;
        sha_reset();
        sha_compress();
        k = 0;
        while k < 8 { v[k] = sha_h[k]; k = k + 1; }
        j = j + 1;
    }
}

// Is `sig` a valid signature of the header and the payload in RAM?
fn verified() -> bool {
    var q: u32 = sig[0];
    if q >= 1024 || sig[1] != 3 || sig[546] != 6 { return false; }
    // Q = H(I || q || D_MESG || C || message)
    sha_identity(q);
    sha_short(0x8181);
    var i: u32 = 0;
    while i < 8 { sha_word(sig[2 + i]); i = i + 1; }
    i = 0;
    while i < 16 { sha_word(swap(header[i])); i = i + 1; }
    var s: u32 = 0;
    while s < header[4] {
        var a: u32 = header[6 + 2 * s];
        var end: u32 = a + header[7 + 2 * s];
        while a < end { sha_word(swap(load32(a))); a = a + 4; }
        s = s + 1;
    }
    sha_end();
    // The digits: 64 of the hash, then three of the checksum.
    var digit: [u8; 67];
    var sum: u32 = 0;
    i = 0;
    while i < 64 {
        var d: u32 = (sha_h[i / 8] >> (28 - 4 * (i % 8))) & 15;
        digit[i] = d as u8;
        sum = sum + 15 - d;
        i = i + 1;
    }
    digit[64] = ((sum >> 8) & 15) as u8;
    digit[65] = ((sum >> 4) & 15) as u8;
    digit[66] = (sum & 15) as u8;
    i = 0;
    while i < 67 {
        finish_chain(q, i, digit[i] as u32, sig[10 + 8 * i..18 + 8 * i]);
        i = i + 1;
    }
    // Kc = H(I || q || D_PBLC || z[0] || ... || z[66])
    sha_identity(q);
    sha_short(0x8080);
    i = 10;
    while i < 546 { sha_word(sig[i]); i = i + 1; }
    sha_end();
    // Up the tree to the root.
    var node: u32 = 1024 + q;
    var t: [u32; 8];
    i = 0;
    while i < 8 { t[i] = sha_h[i]; i = i + 1; }
    sha_identity(node);
    sha_short(0x8282);
    i = 0;
    while i < 8 { sha_word(t[i]); i = i + 1; }
    sha_end();
    var path: u32 = 547;
    while node > 1 {
        i = 0;
        while i < 8 { t[i] = sha_h[i]; i = i + 1; }
        sha_identity(node / 2);
        sha_short(0x8383);
        i = 0;
        while i < 8 { if node % 2 == 1 { sha_word(sig[path + i]); } else { sha_word(t[i]); } i = i + 1; }
        i = 0;
        while i < 8 { if node % 2 == 1 { sha_word(t[i]); } else { sha_word(sig[path + i]); } i = i + 1; }
        sha_end();
        path = path + 8;
        node = node / 2;
    }
    i = 0;
    var same: bool = true;
    while i < 8 { if sha_h[i] != KEY_ROOT[i] { same = false; } i = i + 1; }
    return same;
}

// ---- images -----------------------------------------------------------------------

// Every number in the header is checked before it is used for anything.
fn header_fits() -> bool {
    if header[0] != IMAGE_MAGIC { return false; }
    if header[4] == 0 || header[4] > 4 { return false; }
    if header[3] < RAM || header[3] >= RAM_LIMIT || header[3] % 4 != 0 { return false; }
    var total: u32 = 0;
    var s: u32 = 0;
    while s < header[4] {
        var a: u32 = header[6 + 2 * s];
        var n: u32 = header[7 + 2 * s];
        if a < RAM || a > RAM_LIMIT || a % 4 != 0 || n % 4 != 0 { return false; }
        if n > RAM_LIMIT - a { return false; }
        total = total + n;
        s = s + 1;
    }
    return total == header[5] && total <= RAM_ROOM && total <= SLOT_BYTES - PAYLOAD_AT;
}

// Copy an image to RAM and check it. The floor is checked first because it
// is cheap, and it only counts if the signature over the version holds too.
fn load(slot: u32, floor: u32) -> u32 {
    var at: u32 = SLOT0 + slot * SLOT_BYTES;
    flash_command(READ, at);
    var i: u32 = 0;
    while i < 16 { header[i] = read_le(); i = i + 1; }
    i = 0;
    while i < 627 { sig[i] = swap(read_le()); i = i + 1; }
    SPI_CS = 0;
    if !header_fits() { return BAD_HEADER; }
    if CHECKED && header[1] < floor { return TOO_OLD; }
    flash_command(READ, at + PAYLOAD_AT);
    var s: u32 = 0;
    while s < header[4] {
        var a: u32 = header[6 + 2 * s];
        var end: u32 = a + header[7 + 2 * s];
        while a < end { store32(a, read_le()); a = a + 4; }
        s = s + 1;
    }
    SPI_CS = 0;
    if CHECKED && !verified() { return BAD_SIGNATURE; }
    return FINE;
}

// ---- update ------------------------------------------------------------------------

fn put(c: u32) {
    while (UART_STATUS & 1) != 0 { }
    UART_DATA = c;
}

// The next byte from the console, or 0x100 if none comes for a while.
fn get() -> u32 {
    var tries: u32 = 0;
    while tries < 200000 {
        var v: u32 = UART_DATA;
        if (v & 0x80000000) == 0 { return v & 0xFF; }
        tries = tries + 1;
    }
    return 0x100;
}

fn receive_image(slot: u32) -> u32 {
    var bytes: u32 = 0;
    var i: u32 = 0;
    var c: u32;
    while i < 4 {
        c = get();
        if c > 0xFF { return BAD_TRANSFER; }
        bytes = bytes | (c << (8 * i));
        i = i + 1;
    }
    if bytes <= PAYLOAD_AT || bytes > SLOT_BYTES { return BAD_TRANSFER; }
    var at: u32 = SLOT0 + slot * SLOT_BYTES;
    var done: u32 = 0;
    while done < bytes {
        // Erase each sector when its first page arrives.
        if done % 4096 == 0 { flash_erase(at + done); }
        put('R');
        i = 0;
        while i < 256 {
            page[i] = 0xFF;
            if done + i < bytes {
                c = get();
                if c > 0xFF { return BAD_TRANSFER; }
                page[i] = c as u8;
            }
            i = i + 1;
        }
        flash_program(at + done, page);
        done = done + 256;
    }
    // Old images are refused here even if their signature is genuine.
    var floor: u32 = control[4] + 1;
    if floor < control[3] { floor = control[3]; }
    return load(slot, floor);
}

fn update() {
    put('U');
    if get() != 'I' { return; }
    // Overwrite the slot that is not in use. If the active image is damaged
    // the other one may be the only one left that works: then keep that.
    var slot: u32 = 1 - control[2];
    if load(control[2], control[3]) != FINE { slot = control[2]; }
    var why: u32 = receive_image(slot);
    if why != FINE {
        put('E');
        put('0' + why);
        return;
    }
    control[2] = slot;
    control[4] = header[1];
    // The floor never goes down. The image says how far it moves up.
    if header[2] > control[3] && header[2] <= header[1] { control[3] = header[2]; }
    commit_control();
    put('K');
}

fn main() {
    SPI_CS = 0;
    SPI_DIV = 1;           // a quarter of the clock: the answer needs time to come back
    // After a reset without a power failure the flash may still be busy with
    // a write from before, and would ignore the next one.
    flash_wait();
    if !find_control() { halt(HALT_NO_CONTROL); }
    if (SYS_STATUS & 2) != 0 { update(); }
    var first: u32 = load(control[2], control[3]);
    if first != FINE {
        var second: u32 = load(1 - control[2], control[3]);
        if second != FINE {
            if control[2] == 0 { halt(HALT_NO_IMAGE | (first << 4) | second); }
            halt(HALT_NO_IMAGE | (second << 4) | first);
        }
    }
    // From here to the next reset nothing can select the flash: not the
    // kernel, and not the task that gets this bus for the converter.
    if CHECKED { SPI_LOCK = 1; }
    fence_i();
    jump(header[3]);
}
