// SHA-256 (FIPS 180-4) over a stream of 32-bit and 16-bit pieces.
//
// Everything the boot ROM hashes is made of such pieces, so there is no byte
// buffer: `half` holds two bytes that wait for the other half of their word.
// The rotations are written out instead of calling a function, which makes
// this about three times as fast.

var sha_k: [u32; 64] = [
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2];
var sha_h: [u32; 8];
var sha_w: [u32; 64];
var sha_fill: u32;
var sha_bits: u32;
var sha_half: u32;
var sha_waiting: bool;

fn sha_reset() {
    sha_h[0] = 0x6a09e667; sha_h[1] = 0xbb67ae85; sha_h[2] = 0x3c6ef372; sha_h[3] = 0xa54ff53a;
    sha_h[4] = 0x510e527f; sha_h[5] = 0x9b05688c; sha_h[6] = 0x1f83d9ab; sha_h[7] = 0x5be0cd19;
}

fn sha_begin() {
    sha_reset();
    sha_fill = 0;
    sha_bits = 0;
    sha_waiting = false;
}

// Mix the block in sha_w[0..16] into sha_h.
fn sha_compress() {
    var i: u32 = 16;
    var x: u32;
    var y: u32;
    while i < 64 {
        x = sha_w[i - 15];
        y = sha_w[i - 2];
        sha_w[i] = sha_w[i - 16] + sha_w[i - 7]
            + (((x >> 7) | (x << 25)) ^ ((x >> 18) | (x << 14)) ^ (x >> 3))
            + (((y >> 17) | (y << 15)) ^ ((y >> 19) | (y << 13)) ^ (y >> 10));
        i = i + 1;
    }
    var a: u32 = sha_h[0]; var b: u32 = sha_h[1]; var c: u32 = sha_h[2]; var d: u32 = sha_h[3];
    var e: u32 = sha_h[4]; var f: u32 = sha_h[5]; var g: u32 = sha_h[6]; var h: u32 = sha_h[7];
    i = 0;
    while i < 64 {
        x = h + sha_k[i] + sha_w[i] + (g ^ (e & (f ^ g)))
            + (((e >> 6) | (e << 26)) ^ ((e >> 11) | (e << 21)) ^ ((e >> 25) | (e << 7)));
        y = ((a & b) | (c & (a | b)))
            + (((a >> 2) | (a << 30)) ^ ((a >> 13) | (a << 19)) ^ ((a >> 22) | (a << 10)));
        h = g; g = f; f = e; e = d + x;
        d = c; c = b; b = a; a = x + y;
        i = i + 1;
    }
    sha_h[0] = sha_h[0] + a; sha_h[1] = sha_h[1] + b; sha_h[2] = sha_h[2] + c; sha_h[3] = sha_h[3] + d;
    sha_h[4] = sha_h[4] + e; sha_h[5] = sha_h[5] + f; sha_h[6] = sha_h[6] + g; sha_h[7] = sha_h[7] + h;
}

// Append four bytes, the most significant one first.
fn sha_word(v: u32) {
    var x: u32 = v;
    if sha_waiting {
        x = (sha_half << 16) | (v >> 16);
        sha_half = v & 0xFFFF;
    }
    sha_w[sha_fill] = x;
    sha_fill = sha_fill + 1;
    sha_bits = sha_bits + 32;
    if sha_fill == 16 { sha_compress(); sha_fill = 0; }
}

// Append two bytes.
fn sha_short(v: u32) {
    if sha_waiting {
        sha_waiting = false;
        sha_word((sha_half << 16) | v);
        sha_bits = sha_bits - 16;
    } else {
        sha_half = v;
        sha_waiting = true;
        sha_bits = sha_bits + 16;
    }
}

// Pad and finish. The digest is in sha_h.
fn sha_end() {
    var bits: u32 = sha_bits;
    if sha_waiting { sha_short(0x8000); } else { sha_word(0x80000000); }
    while sha_fill != 14 { sha_word(0); }
    sha_word(0);
    sha_word(bits);
}
