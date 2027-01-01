//! The boot chain on the host side: build the ROM, pack and sign images, lay
//! out the flash, and play the host in an update. The formats are described
//! at the top of `fw/plinth.bas`.

use crate::Image;
use basalt::{compile_with, Compiled, Level, Options};
use lms::Signer;
use std::collections::VecDeque;

pub const ROM_BAS: &str = include_str!("../../../fw/plinth.bas");
pub const SHA_BAS: &str = include_str!("../../../fw/sha256.bas");

/// The two copies of the boot control block.
pub const CONTROL_AT: [usize; 2] = [0, 0x1000];
pub const SLOT_AT: [usize; 2] = [0x1_0000, 0x3_0000];
pub const PAYLOAD_AT: usize = 0xB00;
pub const FLASH_BYTES: usize = 0x5_0000;
const ROM_DATA: u32 = 0x8001_E000;

/// LMS_SHA256_M32_H10 and LMOTS_SHA256_N32_W4.
pub const LMS_TYPE: u32 = 6;
pub const OTS_TYPE: u32 = 3;

/// A signer whose key is a test key: anybody can read its seed here.
///
/// TEST KEY. It protects nothing. A real controller needs a key that was
/// generated and kept elsewhere.
pub fn test_signer(name: &str) -> Signer {
    let seed = lms::sha256::hash(&[b"OBELISK TEST KEY, NOT A SECRET: ", name.as_bytes()]);
    Signer::new(LMS_TYPE, OTS_TYPE, seed[16..].try_into().unwrap(), seed)
}

/// Compile the boot ROM with this public key built in.
pub fn rom(public_key: &[u8]) -> Result<Compiled, String> {
    build_rom(public_key, true)
}

/// The comparison build: neither signature nor version is looked at.
pub fn rom_without_checks(public_key: &[u8]) -> Result<Compiled, String> {
    build_rom(public_key, false)
}

fn build_rom(public_key: &[u8], checked: bool) -> Result<Compiled, String> {
    let words: Vec<String> = public_key.chunks_exact(4).map(|c| u32::from_be_bytes(c.try_into().unwrap()).to_string()).collect();
    if words.len() != 14 || words[0] != LMS_TYPE.to_string() || words[1] != OTS_TYPE.to_string() {
        return Err("the ROM takes an LMS_SHA256_M32_H10, LMOTS_SHA256_N32_W4 public key".into());
    }
    let key = format!("var KEY_I: [u32; 4] = [{}];\nvar KEY_ROOT: [u32; 8] = [{}];\nconst CHECKED: bool = {checked};\n", words[2..6].join(", "), words[6..].join(", "));
    compile_with(
        ROM_BAS,
        &[SHA_BAS, &key],
        &Options { base: 0, data_base: ROM_DATA, stack_top: 0x8002_0000, level: Level::Machine, ..Options::default() },
    )
    .map_err(|e| format!("boot ROM: {e}"))
}

/// Header and payload of an image, unsigned.
pub fn pack(segments: &[(u32, Vec<u32>)], entry: u32, version: u32, floor: u32) -> (Vec<u8>, Vec<u8>) {
    assert!((1..=4).contains(&segments.len()), "an image has one to four segments");
    let payload: Vec<u8> = segments.iter().flat_map(|s| s.1.iter()).flat_map(|w| w.to_le_bytes()).collect();
    let mut header = vec![0x4B4C_424F, version, floor, entry, segments.len() as u32, payload.len() as u32];
    for (a, w) in segments {
        header.extend([*a, 4 * w.len() as u32]);
    }
    header.resize(16, 0);
    (header.iter().flat_map(|w: &u32| w.to_le_bytes()).collect(), payload)
}

/// The bytes of a slot: header, signature, payload.
pub fn assemble_slot(header: &[u8], signature: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut s = [header, signature].concat();
    s.resize(PAYLOAD_AT, 0xFF);
    s.extend(payload);
    s
}

pub fn sign(signer: &mut Signer, segments: &[(u32, Vec<u32>)], entry: u32, version: u32, floor: u32) -> Vec<u8> {
    let (header, payload) = pack(segments, entry, version, floor);
    let signature = signer.sign(&[&header[..], &payload].concat()).expect("the test key has signatures left");
    assemble_slot(&header, &signature, &payload)
}

pub fn sign_image(signer: &mut Signer, image: &Image, version: u32, floor: u32) -> Vec<u8> {
    sign(signer, &image.segments, image.entry, version, floor)
}

/// A boot control block as it lies in flash.
pub fn control_block(sequence: u32, active: u32, floor: u32, version: u32) -> Vec<u8> {
    let words = [0x4B43_4242, sequence, active, floor, version];
    let digest = lms::sha256::hash(&[&words.iter().flat_map(|w: &u32| w.to_be_bytes()).collect::<Vec<u8>>()]);
    let mut b: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    for c in digest[..16].chunks_exact(4) {
        b.extend(c.iter().rev());
    }
    b
}

/// The flash of a controller fresh from the factory: one image in slot 0.
pub fn factory_flash(slot: &[u8], version: u32, floor: u32) -> Vec<u8> {
    let mut f = vec![0xFF; FLASH_BYTES];
    let c = control_block(1, 0, floor, version);
    for at in CONTROL_AT {
        f[at..at + c.len()].copy_from_slice(&c);
    }
    f[SLOT_AT[0]..SLOT_AT[0] + slot.len()].copy_from_slice(slot);
    f
}

/// The other end of the console during an update.
#[derive(Clone, Debug, Default)]
pub struct Host {
    image: Vec<u8>,
    sent: usize,
    to_send: VecDeque<u8>,
    /// Everything the ROM said.
    pub heard: String,
}

impl Host {
    pub fn new(slot: Vec<u8>) -> Host {
        Host { image: slot, ..Host::default() }
    }

    /// The ROM sent a character.
    pub fn hear(&mut self, c: u8) {
        self.heard.push(c as char);
        match c {
            b'U' => {
                self.to_send.push_back(b'I');
                self.to_send.extend((self.image.len() as u32).to_le_bytes());
            }
            b'R' => {
                let end = (self.sent + 256).min(self.image.len());
                self.to_send.extend(&self.image[self.sent..end]);
                self.sent = end;
            }
            _ => {}
        }
    }

    /// The next character to send, if there is one.
    pub fn say(&mut self) -> Option<u8> {
        self.to_send.pop_front()
    }

    pub fn accepted(&self) -> bool {
        self.heard.ends_with('K')
    }
}
