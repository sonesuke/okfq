//! Pure SHA-256 message digest (FIPS 180-4) for deterministic content hashing and key
//! derivation over explicit in-memory byte inputs.
//!
//! Implemented directly in `okfq` so the pure core can derive deterministic content hashes
//! without adding an external crate dependency, while staying free of filesystem, environment,
//! process, stdio, and wall-clock I/O.

const INITIAL_STATE: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

const ROUND_CONSTANTS: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

const BLOCK_SIZE: usize = 64;

/// Computes the SHA-256 digest (FIPS 180-4) of `input`.
#[must_use]
pub fn sha256(input: &[u8]) -> [u8; 32] {
    let mut state = INITIAL_STATE;
    let (blocks, remainder) = input.as_chunks::<BLOCK_SIZE>();

    for block in blocks {
        compress_block(&mut state, block);
    }

    let bit_length = (input.len() as u64).wrapping_mul(8);
    let mut final_block = [0u8; BLOCK_SIZE];
    if let Some(slot) = final_block.get_mut(..remainder.len()) {
        slot.copy_from_slice(remainder);
    }
    if let Some(slot) = final_block.get_mut(remainder.len()) {
        *slot = 0x80;
    }

    if remainder.len() >= BLOCK_SIZE - 8 {
        compress_block(&mut state, &final_block);
        final_block = [0u8; BLOCK_SIZE];
    }

    if let Some(slot) = final_block.get_mut((BLOCK_SIZE - 8)..) {
        slot.copy_from_slice(&bit_length.to_be_bytes());
    }
    compress_block(&mut state, &final_block);

    let mut digest = [0u8; 32];
    for (chunk, word) in digest.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *chunk = word.to_be_bytes();
    }
    digest
}

/// Computes the SHA-256 digest of `input` as a 64-character lowercase hexadecimal string.
#[must_use]
pub fn sha256_hex(input: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for byte in sha256(input) {
        out.push(hex_nibble(byte >> 4));
        out.push(hex_nibble(byte & 0x0f));
    }
    out
}

const fn hex_nibble(nibble: u8) -> char {
    match nibble & 0x0f {
        0 => '0',
        1 => '1',
        2 => '2',
        3 => '3',
        4 => '4',
        5 => '5',
        6 => '6',
        7 => '7',
        8 => '8',
        9 => '9',
        10 => 'a',
        11 => 'b',
        12 => 'c',
        13 => 'd',
        14 => 'e',
        _ => 'f',
    }
}

/// Applies the SHA-256 compression function to one 64-byte block.
fn compress_block(state: &mut [u32; 8], block: &[u8; BLOCK_SIZE]) {
    let mut w = [0u32; 64];
    for (slot, word_bytes) in w.iter_mut().zip(block.as_chunks::<4>().0.iter()) {
        *slot = u32::from_be_bytes(*word_bytes);
    }
    for i in 16usize..64 {
        let w15 = w.get(i.saturating_sub(15)).copied().unwrap_or(0);
        let w2 = w.get(i.saturating_sub(2)).copied().unwrap_or(0);
        let w16 = w.get(i.saturating_sub(16)).copied().unwrap_or(0);
        let w7 = w.get(i.saturating_sub(7)).copied().unwrap_or(0);
        let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
        let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
        if let Some(slot) = w.get_mut(i) {
            *slot = w16.wrapping_add(s0).wrapping_add(w7).wrapping_add(s1);
        }
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (&k, &wi) in ROUND_CONSTANTS.iter().zip(w.iter()) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let t1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(k)
            .wrapping_add(wi);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }

    for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *slot = slot.wrapping_add(value);
    }
}

#[cfg(test)]
mod tests {
    use super::{sha256, sha256_hex};

    #[test]
    fn known_answer_vectors_cover_empty_short_block_boundary_and_multi_block_inputs() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 55 bytes (fits in single block with 0x80 + 8-byte length) and 56 bytes (spills to 2nd block).
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // Exact 55-byte boundary.
        assert_eq!(
            sha256_hex(b"a".repeat(55).as_slice()),
            "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318"
        );
        // Exact 64-byte single block boundary.
        assert_eq!(
            sha256_hex(b"a".repeat(64).as_slice()),
            "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb"
        );
        assert_eq!(
            sha256_hex(b"The quick brown fox jumps over the lazy dog"),
            "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
        );
        assert_eq!(
            sha256_hex(b"a".repeat(1_000_000).as_slice()),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        assert_eq!(
            sha256(b"abc"),
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
                0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
                0xf2, 0x00, 0x15, 0xad,
            ]
        );
    }

    #[test]
    fn hex_digest_is_64_lowercase_hex_characters_and_sensitive_to_every_byte() {
        let digest = sha256_hex("\u{65e5}\u{672c}\u{8a9e}".as_bytes());
        assert_eq!(digest.len(), 64);
        assert!(
            digest
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        );
        assert_ne!(sha256_hex(b"a"), sha256_hex(b"b"));
    }
}
