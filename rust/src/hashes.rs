//! Plain portable MD5 / SHA-1 / SHA-256 / CRC-32, used purely as CPU workloads
//! (no SHA-NI, so results compare general integer speed across machines).

/// The three digests share the same framing: 64-byte blocks, 0x80 padding and
/// the bit length in the last 8 bytes.
fn process(data: &[u8], big_endian_length: bool, mut block: impl FnMut(&[u8; 64])) {
    let (blocks, rest) = data.as_chunks::<64>();
    blocks.iter().for_each(&mut block);

    let mut tail = [0u8; 128];
    tail[..rest.len()].copy_from_slice(rest);
    tail[rest.len()] = 0x80;
    let total = if rest.len() + 9 <= 64 { 64 } else { 128 };
    let bits = data.len() as u64 * 8;
    tail[total - 8..total].copy_from_slice(&if big_endian_length { bits.to_be_bytes() } else { bits.to_le_bytes() });
    tail[..total].as_chunks::<64>().0.iter().for_each(&mut block);
}

fn words(block: &[u8; 64], from: fn([u8; 4]) -> u32) -> [u32; 16] {
    let bytes = block.as_chunks::<4>().0;
    std::array::from_fn(|i| from(bytes[i]))
}

const fn md5_table() -> [u32; 64] {
    // floor(2^32 * |sin(i + 1)|)
    [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1,
        0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453,
        0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942,
        0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05,
        0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d,
        0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ]
}

pub fn md5(data: &[u8]) -> [u8; 16] {
    const K: [u32; 64] = md5_table();
    const R: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let mut h = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    process(data, false, |block| {
        let m = words(block, u32::from_le_bytes);
        let [mut a, mut b, mut c, mut d] = h;
        // One loop per kind of round: no branching inside the rounds.
        let mut round = |i: usize, g: usize, f: fn(u32, u32, u32) -> u32| {
            let sum = a.wrapping_add(f(b, c, d)).wrapping_add(K[i]).wrapping_add(m[g & 15]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(R[i / 16][i & 3]));
        };
        (0..16).for_each(|i| round(i, i, |b, c, d| d ^ (b & (c ^ d))));
        (16..32).for_each(|i| round(i, 5 * i + 1, |b, c, d| c ^ (d & (b ^ c))));
        (32..48).for_each(|i| round(i, 3 * i + 5, |b, c, d| b ^ c ^ d));
        (48..64).for_each(|i| round(i, 7 * i, |b, c, d| c ^ (b | !d)));
        for (x, v) in h.iter_mut().zip([a, b, c, d]) {
            *x = x.wrapping_add(v);
        }
    });
    let mut out = [0; 16];
    out.as_chunks_mut::<4>().0.iter_mut().zip(h).for_each(|(o, v)| *o = v.to_le_bytes());
    out
}

pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h = [0x67452301u32, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    process(data, true, |block| {
        let mut w = [0u32; 80];
        w[..16].copy_from_slice(&words(block, u32::from_be_bytes));
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        let mut rounds = |w: &[u32], k: u32, f: fn(u32, u32, u32) -> u32| {
            for &w in w {
                let t = a.rotate_left(5).wrapping_add(f(b, c, d)).wrapping_add(e).wrapping_add(k).wrapping_add(w);
                (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
            }
        };
        rounds(&w[..20], 0x5A827999, |b, c, d| d ^ (b & (c ^ d)));
        rounds(&w[20..40], 0x6ED9EBA1, |b, c, d| b ^ c ^ d);
        rounds(&w[40..60], 0x8F1BBCDC, |b, c, d| (b & c) | (d & (b | c)));
        rounds(&w[60..], 0xCA62C1D6, |b, c, d| b ^ c ^ d);
        for (x, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(v);
        }
    });
    let mut out = [0; 20];
    out.as_chunks_mut::<4>().0.iter_mut().zip(h).for_each(|(o, v)| *o = v.to_be_bytes());
    out
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    #[rustfmt::skip]
    const K: [u32; 64] = [
        0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
        0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
        0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
        0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
        0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
        0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
        0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
        0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2,
    ];
    let mut h = [0x6a09e667u32, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    process(data, true, |block| {
        let mut w = [0u32; 64];
        w[..16].copy_from_slice(&words(block, u32::from_be_bytes));
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let [a, b, c, d, e, f, g, hh] = v;
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            v = [t1.wrapping_add(s0).wrapping_add(maj), a, b, c, d.wrapping_add(t1), e, f, g];
        }
        for (x, v) in h.iter_mut().zip(v) {
            *x = x.wrapping_add(v);
        }
    });
    let mut out = [0; 32];
    out.as_chunks_mut::<4>().0.iter_mut().zip(h).for_each(|(o, v)| *o = v.to_be_bytes());
    out
}

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: [u32; 256] = crc_table();
    !data.iter().fold(!0u32, |c, &b| TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_vectors() {
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(crc32(b"123456789"), 0xCBF43926);
    }

    #[test]
    fn padding_spills_into_a_second_block() {
        let msg = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"; // 56 bytes
        assert_eq!(hex(&sha1(msg)), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
        assert_eq!(hex(&sha256(msg)), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        let digits = b"12345678901234567890123456789012345678901234567890123456789012345678901234567890";
        assert_eq!(hex(&md5(digits)), "57edf4a22be3c955ac49da2e2107b67a");
    }
}
