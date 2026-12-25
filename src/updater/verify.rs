//! RFC 8032 Ed25519 signature verification for release manifests (`update.json` / `SHA256SUMS.sig`).
//!
//! Uses `sha2::Sha512` (already in `Cargo.toml`) with zero additional external dependencies.

use sha2::{Digest, Sha512};

/// Domain separation prefix matching `scripts/generate_update_manifest.py`.
pub const SIGNING_CONTEXT: &str = "rs-launcher release ";

/// Pinned 32-byte raw Ed25519 public key corresponding to `secrets.UPDATE_SIGNING_KEY`.
///
/// Base64: `uGN+jxFwUENcJMV7DzEZBEpdLCO/nF/Dt9hn4F9CSLY=` (rotate both the
/// `UPDATE_SIGNING_KEY` repository secret and this constant together).
pub const RELEASE_SIGNING_PUBLIC_KEY: Option<[u8; 32]> = Some([
    0xb8, 0x63, 0x7e, 0x8f, 0x11, 0x70, 0x50, 0x43, 0x5c, 0x24, 0xc5, 0x7b, 0x0f, 0x31, 0x19, 0x04,
    0x4a, 0x5d, 0x2c, 0x23, 0xbf, 0x9c, 0x5f, 0xc3, 0xb7, 0xd8, 0x67, 0xe0, 0x5f, 0x42, 0x48, 0xb6,
]);

/// Strict RFC 4648 Base64 decoder (ignores surrounding ASCII whitespace).
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let s = input.trim();
    if s.is_empty() || !s.len().is_multiple_of(4) {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let mut i = 0;
    while i < bytes.len() {
        let a = b64_val(bytes[i])?;
        let b = b64_val(bytes[i + 1])?;
        let c_byte = bytes[i + 2];
        let d_byte = bytes[i + 3];
        let is_last = i + 4 == bytes.len();

        if c_byte == b'=' {
            if !is_last || d_byte != b'=' || (b & 0x0f) != 0 {
                return None;
            }
            out.push((a << 2) | (b >> 4));
        } else if d_byte == b'=' {
            if !is_last {
                return None;
            }
            let c = b64_val(c_byte)?;
            if (c & 0x03) != 0 {
                return None;
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        } else {
            let c = b64_val(c_byte)?;
            let d = b64_val(d_byte)?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            out.push((c << 6) | d);
        }
        i += 4;
    }
    Some(out)
}

fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Verifies a signed `update.json` manifest block against `public_key`.
///
/// Checks both that:
/// 1. `signed_sums` contains an exact line binding `installer_sha256` to `installer_name`.
/// 2. `sig_b64` is a valid Ed25519 signature over `"rs-launcher release {version}\n{signed_sums}"`.
pub fn verify_manifest_signature(
    version: &str,
    installer_name: &str,
    installer_sha256: &str,
    signed_sums: &str,
    sig_b64: &str,
    public_key: &[u8; 32],
) -> Result<(), String> {
    let expected_line = format!(
        "{}  {}",
        installer_sha256.trim().to_ascii_lowercase(),
        installer_name
    );
    let has_matching_sum = signed_sums
        .lines()
        .any(|line| line.trim_end_matches('\r') == expected_line);
    if !has_matching_sum {
        return Err("签名摘要中缺少匹配的安装包校验项".to_string());
    }

    let sig_vec = decode_base64(sig_b64).ok_or_else(|| "更新签名 Base64 格式无效".to_string())?;
    let sig: [u8; 64] = sig_vec
        .try_into()
        .map_err(|_| "更新签名长度无效".to_string())?;

    let message = format!("{SIGNING_CONTEXT}{version}\n{signed_sums}");
    if verify_ed25519(public_key, message.as_bytes(), &sig) {
        Ok(())
    } else {
        Err("更新清单 Ed25519 签名校验失败".to_string())
    }
}

// ============================================================================
// Pure-Rust RFC 8032 Ed25519 signature verification
// ============================================================================

const MASK51: u64 = (1u64 << 51) - 1;

/// Field element modulo `p = 2^255 - 19`, represented in radix `2^51`.
#[derive(Clone, Copy, Debug)]
struct Fe([u64; 5]);

impl Fe {
    const ZERO: Self = Self([0, 0, 0, 0, 0]);
    const ONE: Self = Self([1, 0, 0, 0, 0]);

    fn from_u64(v: u64) -> Self {
        Self([v & MASK51, v >> 51, 0, 0, 0])
    }

    /// Parses a canonical 255-bit little-endian integer (bit 255 must already be cleared),
    /// returning `None` if the value is `>= p`.
    fn from_canonical_bytes(bytes: &[u8; 32]) -> Option<Self> {
        let mut w = [0u64; 4];
        for (i, chunk) in bytes.as_chunks::<8>().0.iter().enumerate() {
            w[i] = u64::from_le_bytes(*chunk);
        }
        // Check w < 2^255 - 19.
        let p = [
            0xffff_ffff_ffff_ffed_u64,
            0xffff_ffff_ffff_ffff_u64,
            0xffff_ffff_ffff_ffff_u64,
            0x7fff_ffff_ffff_ffff_u64,
        ];
        if !lt_u256(&w, &p) {
            return None;
        }
        let t0 = w[0] & MASK51;
        let t1 = ((w[0] >> 51) | (w[1] << 13)) & MASK51;
        let t2 = ((w[1] >> 38) | (w[2] << 26)) & MASK51;
        let t3 = ((w[2] >> 25) | (w[3] << 39)) & MASK51;
        let t4 = (w[3] >> 12) & MASK51;
        Some(Self([t0, t1, t2, t3, t4]))
    }

    fn reduce(mut self) -> Self {
        for _ in 0..2 {
            let c0 = self.0[0] >> 51;
            self.0[0] &= MASK51;
            self.0[1] += c0;
            let c1 = self.0[1] >> 51;
            self.0[1] &= MASK51;
            self.0[2] += c1;
            let c2 = self.0[2] >> 51;
            self.0[2] &= MASK51;
            self.0[3] += c2;
            let c3 = self.0[3] >> 51;
            self.0[3] &= MASK51;
            self.0[4] += c3;
            let c4 = self.0[4] >> 51;
            self.0[4] &= MASK51;
            self.0[0] += c4 * 19;
        }
        self
    }

    fn to_bytes(self) -> [u8; 32] {
        let mut h = self.reduce().0;
        // Canonical reduction: if h >= p, subtract p.
        let mut q = (h[0] + 19) >> 51;
        q = (h[1] + q) >> 51;
        q = (h[2] + q) >> 51;
        q = (h[3] + q) >> 51;
        q = (h[4] + q) >> 51;

        h[0] += 19 * q;
        let c0 = h[0] >> 51;
        h[0] &= MASK51;
        h[1] += c0;
        let c1 = h[1] >> 51;
        h[1] &= MASK51;
        h[2] += c1;
        let c2 = h[2] >> 51;
        h[2] &= MASK51;
        h[3] += c2;
        let c3 = h[3] >> 51;
        h[3] &= MASK51;
        h[4] += c3;
        h[4] &= MASK51;

        let w0 = h[0] | (h[1] << 51);
        let w1 = (h[1] >> 13) | (h[2] << 38);
        let w2 = (h[2] >> 26) | (h[3] << 25);
        let w3 = (h[3] >> 39) | (h[4] << 12);

        let mut out = [0u8; 32];
        out[0..8].copy_from_slice(&w0.to_le_bytes());
        out[8..16].copy_from_slice(&w1.to_le_bytes());
        out[16..24].copy_from_slice(&w2.to_le_bytes());
        out[24..32].copy_from_slice(&w3.to_le_bytes());
        out
    }

    fn eq_fe(self, other: Self) -> bool {
        self.to_bytes() == other.to_bytes()
    }

    fn add(self, rhs: Self) -> Self {
        Self([
            self.0[0] + rhs.0[0],
            self.0[1] + rhs.0[1],
            self.0[2] + rhs.0[2],
            self.0[3] + rhs.0[3],
            self.0[4] + rhs.0[4],
        ])
        .reduce()
    }

    fn sub(self, rhs: Self) -> Self {
        // Add 2*p to avoid underflow since reduced limbs are < 2^51.
        let r = rhs.reduce();
        const TWO_P0: u64 = 0x000f_ffff_ffff_ffda;
        const TWO_PN: u64 = 0x000f_ffff_ffff_fffe;
        Self([
            (self.0[0] + TWO_P0) - r.0[0],
            (self.0[1] + TWO_PN) - r.0[1],
            (self.0[2] + TWO_PN) - r.0[2],
            (self.0[3] + TWO_PN) - r.0[3],
            (self.0[4] + TWO_PN) - r.0[4],
        ])
        .reduce()
    }

    fn neg(self) -> Self {
        Self::ZERO.sub(self)
    }

    fn mul(self, rhs: Self) -> Self {
        let a = self.reduce().0;
        let b = rhs.reduce().0;
        let b1_19 = (b[1] as u128) * 19;
        let b2_19 = (b[2] as u128) * 19;
        let b3_19 = (b[3] as u128) * 19;
        let b4_19 = (b[4] as u128) * 19;

        let a0 = a[0] as u128;
        let a1 = a[1] as u128;
        let a2 = a[2] as u128;
        let a3 = a[3] as u128;
        let a4 = a[4] as u128;
        let b0 = b[0] as u128;
        let b1 = b[1] as u128;
        let b2 = b[2] as u128;
        let b3 = b[3] as u128;
        let b4 = b[4] as u128;

        let mut t0 = a0 * b0 + a1 * b4_19 + a2 * b3_19 + a3 * b2_19 + a4 * b1_19;
        let mut t1 = a0 * b1 + a1 * b0 + a2 * b4_19 + a3 * b3_19 + a4 * b2_19;
        let mut t2 = a0 * b2 + a1 * b1 + a2 * b0 + a3 * b4_19 + a4 * b3_19;
        let mut t3 = a0 * b3 + a1 * b2 + a2 * b1 + a3 * b0 + a4 * b4_19;
        let mut t4 = a0 * b4 + a1 * b3 + a2 * b2 + a3 * b1 + a4 * b0;

        let mask = MASK51 as u128;
        t1 += t0 >> 51;
        t0 &= mask;
        t2 += t1 >> 51;
        t1 &= mask;
        t3 += t2 >> 51;
        t2 &= mask;
        t4 += t3 >> 51;
        t3 &= mask;
        t0 += (t4 >> 51) * 19;
        t4 &= mask;
        t1 += t0 >> 51;
        t0 &= mask;

        Self([t0 as u64, t1 as u64, t2 as u64, t3 as u64, t4 as u64])
    }

    fn sq(self) -> Self {
        self.mul(self)
    }

    /// Raises `self` to a 256-bit little-endian exponent via square-and-multiply.
    fn pow_u256(self, exp: &[u64; 4]) -> Self {
        let mut res = Self::ONE;
        let mut base = self;
        for &word in exp {
            for bit in 0..64 {
                if ((word >> bit) & 1) == 1 {
                    res = res.mul(base);
                }
                base = base.sq();
            }
        }
        res
    }

    /// Multiplicative inverse modulo `p` (`self^(p-2)`).
    fn invert(self) -> Self {
        // p - 2 = 2^255 - 21
        const P_MINUS_2: [u64; 4] = [
            0xffff_ffff_ffff_ffeb,
            0xffff_ffff_ffff_ffff,
            0xffff_ffff_ffff_ffff,
            0x7fff_ffff_ffff_ffff,
        ];
        self.pow_u256(&P_MINUS_2)
    }

    /// Computes `self^((p - 5) / 8)` used in Edwards25519 point decompression.
    fn pow_p58(self) -> Self {
        // (p - 5) / 8 = 2^252 - 3
        const P58: [u64; 4] = [
            0xffff_ffff_ffff_fffd,
            0xffff_ffff_ffff_ffff,
            0xffff_ffff_ffff_ffff,
            0x0fff_ffff_ffff_ffff,
        ];
        self.pow_u256(&P58)
    }
}

fn edwards_d() -> Fe {
    Fe::from_u64(121665)
        .neg()
        .mul(Fe::from_u64(121666).invert())
}

fn sqrt_m1() -> Fe {
    // 2^((p - 1) / 4) mod p
    const EXP: [u64; 4] = [
        0xffff_ffff_ffff_fffb,
        0xffff_ffff_ffff_ffff,
        0xffff_ffff_ffff_ffff,
        0x1fff_ffff_ffff_ffff,
    ];
    Fe::from_u64(2).pow_u256(&EXP)
}

/// Extended twisted Edwards point `(X : Y : Z : T)` with `x = X/Z`, `y = Y/Z`, `xy = T/Z`.
#[derive(Clone, Copy)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Point {
    const IDENTITY: Self = Self {
        x: Fe::ZERO,
        y: Fe::ONE,
        z: Fe::ONE,
        t: Fe::ZERO,
    };

    fn base() -> Option<Self> {
        let mut by = [0x66u8; 32];
        by[0] = 0x58;
        Self::decompress(&by)
    }

    /// Decompresses an RFC 8032 32-byte encoded point (rejects non-canonical `y >= p` or off-curve).
    fn decompress(bytes: &[u8; 32]) -> Option<Self> {
        let sign = (bytes[31] >> 7) & 1;
        let mut y_bytes = *bytes;
        y_bytes[31] &= 0x7f;
        let y = Fe::from_canonical_bytes(&y_bytes)?;

        let d = edwards_d();
        let y2 = y.sq();
        let u = y2.sub(Fe::ONE);
        let v = d.mul(y2).add(Fe::ONE);

        let v3 = v.sq().mul(v);
        let v7 = v3.sq().mul(v);
        let mut x = u.mul(v3).mul(u.mul(v7).pow_p58());

        let vx2 = v.mul(x.sq());
        if !vx2.eq_fe(u) {
            if vx2.eq_fe(u.neg()) {
                x = x.mul(sqrt_m1());
            } else {
                return None;
            }
        }

        let x_bytes = x.to_bytes();
        let x_is_zero = x_bytes.iter().all(|&b| b == 0);
        if x_is_zero && sign == 1 {
            return None;
        }
        if (x_bytes[0] & 1) != sign {
            x = x.neg();
        }

        Some(Self {
            x,
            y,
            z: Fe::ONE,
            t: x.mul(y),
        })
    }

    fn add(self, other: Self, d2: Fe) -> Self {
        let a = self.y.sub(self.x).mul(other.y.sub(other.x));
        let b = self.y.add(self.x).mul(other.y.add(other.x));
        let c = self.t.mul(d2).mul(other.t);
        let d = self.z.add(self.z).mul(other.z);
        let e = b.sub(a);
        let f = d.sub(c);
        let g = d.add(c);
        let h = b.add(a);
        Self {
            x: e.mul(f),
            y: g.mul(h),
            t: e.mul(h),
            z: f.mul(g),
        }
    }

    fn double(self, d2: Fe) -> Self {
        self.add(self, d2)
    }

    fn scalar_mul(self, scalar: &[u64; 4], d2: Fe) -> Self {
        let mut acc = Self::IDENTITY;
        let mut addend = self;
        for &word in scalar {
            for bit in 0..64 {
                if ((word >> bit) & 1) == 1 {
                    acc = acc.add(addend, d2);
                }
                addend = addend.double(d2);
            }
        }
        acc
    }

    fn mul_by_cofactor(self, d2: Fe) -> Self {
        self.double(d2).double(d2).double(d2)
    }

    fn eq_point(self, other: Self) -> bool {
        self.x.mul(other.z).eq_fe(other.x.mul(self.z))
            && self.y.mul(other.z).eq_fe(other.y.mul(self.z))
    }
}

/// Group order `L = 2^252 + 27742317777372353535851937790883648493`.
const ORDER_L: [u64; 4] = [
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0x0000_0000_0000_0000,
    0x1000_0000_0000_0000,
];

fn lt_u256(a: &[u64; 4], b: &[u64; 4]) -> bool {
    for i in (0..4).rev() {
        if a[i] != b[i] {
            return a[i] < b[i];
        }
    }
    false
}

fn sub_u256(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    let mut out = [0u64; 4];
    let mut borrow = 0u128;
    for i in 0..4 {
        let ai = a[i] as u128;
        let bi = b[i] as u128 + borrow;
        if ai >= bi {
            out[i] = (ai - bi) as u64;
            borrow = 0;
        } else {
            out[i] = ((1u128 << 64) + ai - bi) as u64;
            borrow = 1;
        }
    }
    out
}

/// Reduces a 512-bit little-endian integer modulo `ORDER_L`.
fn reduce_512_mod_l(hash: &[u8; 64]) -> [u64; 4] {
    let mut rem = [0u64; 4];
    for &byte in hash.iter().rev() {
        for bit in (0..8).rev() {
            // rem = (rem << 1) | bit
            let mut carry = ((byte >> bit) & 1) as u64;
            for word in &mut rem {
                let next_carry = *word >> 63;
                *word = (*word << 1) | carry;
                carry = next_carry;
            }
            if carry != 0 || !lt_u256(&rem, &ORDER_L) {
                rem = sub_u256(&rem, &ORDER_L);
            }
        }
    }
    rem
}

/// Verifies an RFC 8032 Ed25519 signature (`[8][S]B == [8]R + [8][k]A`, canonical `S < L`).
pub fn verify_ed25519(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let Ok(r_bytes): Result<[u8; 32], _> = signature[0..32].try_into() else {
        return false;
    };
    let Ok(s_bytes): Result<[u8; 32], _> = signature[32..64].try_into() else {
        return false;
    };

    let mut s = [0u64; 4];
    for (i, chunk) in s_bytes.as_chunks::<8>().0.iter().enumerate() {
        s[i] = u64::from_le_bytes(*chunk);
    }
    // Reject non-canonical S >= L (prevents signature malleability).
    if !lt_u256(&s, &ORDER_L) {
        return false;
    }

    let Some(a_point) = Point::decompress(public_key) else {
        return false;
    };
    let Some(r_point) = Point::decompress(&r_bytes) else {
        return false;
    };
    let Some(base) = Point::base() else {
        return false;
    };

    let mut hasher = Sha512::new();
    hasher.update(r_bytes);
    hasher.update(public_key);
    hasher.update(message);
    let digest: [u8; 64] = hasher.finalize().into();
    let k = reduce_512_mod_l(&digest);

    let d = edwards_d();
    let d2 = d.add(d);

    let lhs = base.scalar_mul(&s, d2).mul_by_cofactor(d2);
    let rhs = r_point
        .add(a_point.scalar_mul(&k, d2), d2)
        .mul_by_cofactor(d2);
    lhs.eq_point(rhs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_decode(s: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(s.len() / 2);
        let bytes = s.as_bytes();
        let mut i = 0;
        while i + 1 < bytes.len() {
            let hi = (bytes[i] as char).to_digit(16).unwrap() as u8;
            let lo = (bytes[i + 1] as char).to_digit(16).unwrap() as u8;
            out.push((hi << 4) | lo);
            i += 2;
        }
        out
    }

    #[test]
    fn curve_constants_are_valid() {
        let d = edwards_d();
        // d * 121666 + 121665 == 0 (mod p)
        assert!(
            d.mul(Fe::from_u64(121666))
                .add(Fe::from_u64(121665))
                .eq_fe(Fe::ZERO)
        );
        // sqrt(-1)^2 == -1 (mod p)
        assert!(sqrt_m1().sq().eq_fe(Fe::ONE.neg()));
        // Base point satisfies -x^2 + y^2 == 1 + d*x^2*y^2
        let b = Point::base().unwrap();
        let x2 = b.x.sq();
        let y2 = b.y.sq();
        assert!(y2.sub(x2).eq_fe(Fe::ONE.add(d.mul(x2).mul(y2))));
    }

    #[test]
    fn rfc8032_test_vector_1_empty_message() {
        let pk: [u8; 32] =
            hex_decode("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
                .try_into()
                .unwrap();
        let sig: [u8; 64] = hex_decode(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        )
        .try_into()
        .unwrap();
        assert!(verify_ed25519(&pk, b"", &sig));
        assert!(!verify_ed25519(&pk, b"x", &sig));
        let mut bad_sig = sig;
        bad_sig[0] ^= 0x01;
        assert!(!verify_ed25519(&pk, b"", &bad_sig));
    }

    #[test]
    fn rfc8032_test_vector_2_one_byte() {
        let pk: [u8; 32] =
            hex_decode("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c")
                .try_into()
                .unwrap();
        let sig: [u8; 64] = hex_decode(
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
             085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        )
        .try_into()
        .unwrap();
        assert!(verify_ed25519(&pk, &[0x72], &sig));
        assert!(!verify_ed25519(&pk, &[0x73], &sig));
    }

    #[test]
    fn rfc8032_test_vector_3_two_bytes() {
        let pk: [u8; 32] =
            hex_decode("fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025")
                .try_into()
                .unwrap();
        let sig: [u8; 64] = hex_decode(
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac\
             18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
        )
        .try_into()
        .unwrap();
        assert!(verify_ed25519(&pk, &[0xaf, 0x82], &sig));
        assert!(!verify_ed25519(&pk, &[0xaf, 0x83], &sig));
    }

    #[test]
    fn rejects_non_canonical_scalar_s() {
        let pk: [u8; 32] =
            hex_decode("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
                .try_into()
                .unwrap();
        let mut sig: [u8; 64] = hex_decode(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        )
        .try_into()
        .unwrap();
        // Set S = ORDER_L (invalid, must be strictly < L).
        for (i, &w) in ORDER_L.iter().enumerate() {
            sig[32 + i * 8..32 + (i + 1) * 8].copy_from_slice(&w.to_le_bytes());
        }
        assert!(!verify_ed25519(&pk, b"", &sig));
    }

    #[test]
    fn pinned_release_public_key_is_configured_and_valid() {
        let pk = RELEASE_SIGNING_PUBLIC_KEY
            .expect("RELEASE_SIGNING_PUBLIC_KEY must be pinned for mandatory signature checks");
        assert!(Point::decompress(&pk).is_some());
    }

    #[test]
    fn base64_decoder_handles_valid_and_invalid() {
        assert_eq!(decode_base64("YWJj"), Some(b"abc".to_vec()));
        assert_eq!(decode_base64("YWI="), Some(b"ab".to_vec()));
        assert_eq!(decode_base64("YQ=="), Some(b"a".to_vec()));
        assert_eq!(decode_base64("  YWJj\n"), Some(b"abc".to_vec()));
        assert_eq!(decode_base64(""), None);
        assert_eq!(decode_base64("YWJ"), None);
        assert_eq!(decode_base64("YWJj==="), None);
        assert_eq!(decode_base64("!!!!"), None);
    }
}
