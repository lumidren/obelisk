//! LMS hash-based signatures, RFC 8554, with SHA-256 and 32-byte hashes.
//!
//! This is the host side: it signs firmware images and checks the boot ROM,
//! which has its own implementation in Basalt (`fw/plinth.bas`). Both are run
//! against the test cases of the RFC.
//!
//! A one-time key that signs two different messages can be used to forge a
//! third. [`Signer`] therefore counts its leaves and never uses one twice.
//! The counter lives in memory: a signer for real releases would have to
//! store it before handing out a signature. The keys in this repository are
//! test keys and are marked as such.

pub mod sha256;

use sha256::hash;

pub type Node = [u8; 32];

const D_PBLC: [u8; 2] = [0x80, 0x80];
const D_MESG: [u8; 2] = [0x81, 0x81];
const D_LEAF: [u8; 2] = [0x82, 0x82];
const D_INTR: [u8; 2] = [0x83, 0x83];

/// Winternitz parameter set: RFC 8554, table 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ots {
    pub code: u32,
    pub w: u32,
    pub p: usize,
    pub ls: u32,
}

pub fn ots(code: u32) -> Option<Ots> {
    let (w, p, ls) = match code {
        1 => (1, 265, 7),
        2 => (2, 133, 6),
        3 => (4, 67, 4),
        4 => (8, 34, 0),
        _ => return None,
    };
    Some(Ots { code, w, p, ls })
}

/// Height of the tree for an LMS type code: RFC 8554, table 2.
pub fn height(code: u32) -> Option<u32> {
    (5..=9).contains(&code).then(|| 5 * (code - 4))
}

/// The `i`-th `w`-bit digit of `s` (section 3.1.3).
fn coef(s: &[u8], i: usize, w: u32) -> u32 {
    let per_byte = 8 / w as usize;
    let shift = 8 - (w * (i % per_byte) as u32 + w);
    (s[i / per_byte] as u32 >> shift) & ((1 << w) - 1)
}

/// The message hash followed by its checksum: the digits to sign.
fn digits(o: Ots, id: &[u8; 16], q: u32, c: &Node, message: &[&[u8]]) -> Vec<u32> {
    let (q, mut parts) = (q.to_be_bytes(), vec![]);
    parts.extend([&id[..], &q, &D_MESG, c]);
    parts.extend(message);
    let mut s = hash(&parts).to_vec();
    let sum: u32 = (0..256 / o.w as usize).map(|i| (1 << o.w) - 1 - coef(&s, i, o.w)).sum();
    s.extend(((sum << o.ls) as u16).to_be_bytes());
    (0..o.p).map(|i| coef(&s, i, o.w)).collect()
}

fn chain(id: &[u8; 16], q: u32, i: usize, mut v: Node, from: u32, to: u32) -> Node {
    for j in from..to {
        v = hash(&[id, &q.to_be_bytes(), &(i as u16).to_be_bytes(), &[j as u8], &v]);
    }
    v
}

fn ots_public(o: Ots, id: &[u8; 16], q: u32, ends: &[Node]) -> Node {
    let q = q.to_be_bytes();
    let mut parts: Vec<&[u8]> = vec![id, &q, &D_PBLC];
    parts.extend(ends.iter().map(|e| &e[..]));
    debug_assert_eq!(ends.len(), o.p);
    hash(&parts)
}

fn leaf(id: &[u8; 16], r: u32, k: &Node) -> Node {
    hash(&[id, &r.to_be_bytes(), &D_LEAF, k])
}

fn parent(id: &[u8; 16], r: u32, left: &Node, right: &Node) -> Node {
    hash(&[id, &r.to_be_bytes(), &D_INTR, left, right])
}

/// Private key material: everything follows from it (appendix A).
#[derive(Clone)]
pub struct Signer {
    ots: Ots,
    code: u32,
    h: u32,
    id: [u8; 16],
    seed: Node,
    next: u32,
    /// All nodes of the tree; index 1 is the root.
    tree: Vec<Node>,
}

impl Signer {
    pub fn new(lms_code: u32, ots_code: u32, id: [u8; 16], seed: Node) -> Signer {
        let (o, h) = (ots(ots_code).expect("LM-OTS type"), height(lms_code).expect("LMS type"));
        let leaves = 1u32 << h;
        let mut tree = vec![[0; 32]; 2 * leaves as usize];
        for q in 0..leaves {
            let ends: Vec<Node> = (0..o.p).map(|i| chain(&id, q, i, secret(&id, q, i, &seed), 0, (1 << o.w) - 1)).collect();
            tree[(leaves + q) as usize] = leaf(&id, leaves + q, &ots_public(o, &id, q, &ends));
        }
        for r in (1..leaves).rev() {
            tree[r as usize] = parent(&id, r, &tree[2 * r as usize], &tree[2 * r as usize + 1]);
        }
        Signer { ots: o, code: lms_code, h, id, seed, next: 0, tree }
    }

    /// `type || otstype || I || T[1]` (section 5.3).
    pub fn public_key(&self) -> Vec<u8> {
        [&self.code.to_be_bytes()[..], &self.ots.code.to_be_bytes(), &self.id, &self.tree[1]].concat()
    }

    pub fn signatures_left(&self) -> u32 {
        (1 << self.h) - self.next
    }

    /// Sign with the next unused leaf. The randomizer is derived from the
    /// seed, the leaf and the message, so that signing needs no random source.
    pub fn sign(&mut self, message: &[u8]) -> Option<Vec<u8>> {
        if self.signatures_left() == 0 {
            return None;
        }
        let q = self.next;
        self.next += 1;
        let c = hash(&[b"randomizer", &self.seed, &q.to_be_bytes(), message]);
        Some(self.sign_as(q, &c, message))
    }

    /// Reproduce a known signature: a chosen leaf and randomizer. For the
    /// RFC test cases only.
    #[doc(hidden)]
    pub fn sign_as(&self, q: u32, c: &Node, message: &[u8]) -> Vec<u8> {
        let mut s = [&q.to_be_bytes()[..], &self.ots.code.to_be_bytes(), c].concat();
        for (i, a) in digits(self.ots, &self.id, q, c, &[message]).into_iter().enumerate() {
            s.extend(chain(&self.id, q, i, secret(&self.id, q, i, &self.seed), 0, a));
        }
        s.extend(self.code.to_be_bytes());
        let mut r = (1 << self.h) + q;
        while r > 1 {
            s.extend(self.tree[(r ^ 1) as usize]);
            r /= 2;
        }
        s
    }
}

fn secret(id: &[u8; 16], q: u32, i: usize, seed: &Node) -> Node {
    hash(&[id, &q.to_be_bytes(), &(i as u16).to_be_bytes(), &[0xFF], seed])
}

/// Length of an LMS signature for these type codes.
pub fn signature_len(lms_code: u32, ots_code: u32) -> Option<usize> {
    Some(12 + 32 * (ots(ots_code)?.p + 1) + 32 * height(lms_code)? as usize)
}

/// Algorithm 6: is `signature` valid for `message` under `public`?
pub fn verify(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    check(public, message, signature) == Some(())
}

fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn check(public: &[u8], message: &[u8], sig: &[u8]) -> Option<()> {
    let (code, ots_code) = (word(public, 0)?, word(public, 4)?);
    let (o, h) = (ots(ots_code)?, height(code)?);
    if public.len() != 56 || sig.len() != signature_len(code, ots_code)? {
        return None;
    }
    let id: [u8; 16] = public[8..24].try_into().unwrap();
    let node = |at: usize| -> Node { sig[at..at + 32].try_into().unwrap() };
    let path = 12 + 32 * (o.p + 1);
    let q = word(sig, 0)?;
    if word(sig, 4)? != ots_code || word(sig, path - 4)? != code || q >= 1 << h {
        return None;
    }
    let ends: Vec<Node> = digits(o, &id, q, &node(8), &[message])
        .into_iter()
        .enumerate()
        .map(|(i, a)| chain(&id, q, i, node(40 + 32 * i), a, (1 << o.w) - 1))
        .collect();
    let mut r = (1 << h) + q;
    let mut v = leaf(&id, r, &ots_public(o, &id, q, &ends));
    for i in 0..h as usize {
        let other = node(path + 32 * i);
        v = if r % 2 == 1 { parent(&id, r / 2, &other, &v) } else { parent(&id, r / 2, &v, &other) };
        r /= 2;
    }
    (v == public[24..]).then_some(())
}

/// Verify an HSS signature (section 6.3): a chain of LMS keys, each signed by
/// the one above. The boot ROM uses a single tree; this is here because the
/// RFC's test cases are HSS signatures. Also returns every single LMS
/// verification as (public key, message, signature).
#[allow(clippy::type_complexity)]
pub fn verify_hss(public: &[u8], message: &[u8], sig: &[u8]) -> Option<Vec<(Vec<u8>, Vec<u8>, Vec<u8>)>> {
    let levels = word(public, 0)?;
    if word(sig, 0)?.checked_add(1)? != levels {
        return None;
    }
    let (mut key, mut at, mut steps) = (public[4..].to_vec(), 4, Vec::new());
    for level in 0..levels {
        let len = signature_len(word(&key, 0)?, word(&key, 4)?)?;
        let one = sig.get(at..at + len)?;
        at += len;
        let last = level + 1 == levels;
        let msg = if last { message } else { sig.get(at..at + 56)? };
        check(&key, msg, one)?;
        steps.push((key, msg.to_vec(), one.to_vec()));
        if !last {
            at += 56;
        }
        key = msg.to_vec();
    }
    (at == sig.len()).then_some(steps)
}
