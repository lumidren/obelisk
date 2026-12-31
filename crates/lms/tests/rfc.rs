//! The test cases of RFC 8554, appendix F, and FIPS 180-4 for the hash.

use lms::{sha256::hash, verify, verify_hss, Signer};
use std::collections::HashMap;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn vectors() -> HashMap<String, Vec<u8>> {
    include_str!("rfc8554.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.split_once(" = ").unwrap())
        .map(|(k, v)| (k.to_string(), hex(v)))
        .collect()
}

#[test]
fn sha256_examples() {
    // FIPS 180-4 example messages "abc" and the 448-bit one.
    assert_eq!(hash(&[b"abc"]).to_vec(), hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    assert_eq!(
        hash(&[b"abcdbcdecdefdefgefghfghighijhijk", b"ijkljklmklmnlmnomnopnopq"]).to_vec(),
        hex("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
    );
}

#[test]
fn rfc_test_cases_verify() {
    let v = vectors();
    for case in ["case1", "case2"] {
        let get = |k: &str| &v[&format!("{case}.{k}")];
        let steps = verify_hss(get("public"), get("message"), get("signature")).expect("the RFC's signature is valid");
        assert_eq!(steps.len(), 2);
        // Any single changed bit makes it invalid.
        let mut sig = get("signature").clone();
        for at in (0..sig.len()).step_by(7) {
            sig[at] ^= 1 << (at % 8);
            assert!(verify_hss(get("public"), get("message"), &sig).is_none(), "{case}: byte {at}");
            sig[at] ^= 1 << (at % 8);
        }
    }
}

/// Test case 2 gives the private keys: the same key and signature come out.
#[test]
fn rfc_test_case_2_is_reproduced() {
    let v = vectors();
    let get = |k: &str| v[k].clone();
    let steps = verify_hss(&get("case2.public"), &get("case2.message"), &get("case2.signature")).unwrap();
    for (tree, (lms, ots), (public, message, sig)) in [(0, (6, 3), &steps[0]), (1, (5, 4), &steps[1])] {
        let id = get(&format!("case2.tree{tree}.i")).try_into().unwrap();
        let seed = get(&format!("case2.tree{tree}.seed")).try_into().unwrap();
        let s = Signer::new(lms, ots, id, seed);
        assert_eq!(&s.public_key(), public, "tree {tree}");
        let q = u32::from_be_bytes(sig[..4].try_into().unwrap());
        assert_eq!(&s.sign_as(q, &sig[8..40].try_into().unwrap(), message), sig, "tree {tree}");
    }
}

#[test]
fn a_signer_never_reuses_a_leaf() {
    let mut s = Signer::new(5, 4, [7; 16], [9; 32]);
    let public = s.public_key();
    let mut seen = std::collections::HashSet::new();
    while let Some(sig) = s.sign(b"release") {
        assert!(verify(&public, b"release", &sig));
        assert!(!verify(&public, b"Release", &sig));
        assert!(!verify(&public, b"release", &sig[..sig.len() - 1]));
        assert!(seen.insert(sig[..4].to_vec()), "leaf used twice");
    }
    assert_eq!(seen.len(), 32);
}
