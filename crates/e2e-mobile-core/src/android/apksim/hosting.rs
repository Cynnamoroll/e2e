//! The server's APK for one app. An engine runs one package, and an instrumentation runs in the app its manifest names, so the
//! server gets a copy of its APK that names the app. apksim installs nothing unsigned, and the machine that drives it needs no
//! Android SDK, so the copy is put together and signed here.

use crate::android::artifacts;
use sha2::{Digest, Sha256};

/// The server's manifest as `build.ts` compiled it.
const MANIFEST: &[u8] = include_bytes!("../../../android-server/prebuilt/e2e-android.axml");

/// The key in `android-server/debug.keystore`, which is public and only says that an APK is a debug one: its modulus, then
/// its private exponent. `keytool -importkeystore` and `openssl pkey -text` show both.
const KEY: &[u8; 2 * SIZE] = include_bytes!("../../../android-server/debug.key");

/// The certificate of that key, as `keytool -exportcert` writes it.
const CERTIFICATE: &[u8] = include_bytes!("../../../android-server/debug.cer");

/// The bytes of a 2048-bit number.
const SIZE: usize = 256;
const LIMBS: usize = SIZE / 8;

/// Least significant first.
type Number = [u64; LIMBS];

fn number(bytes: &[u8]) -> Number {
    let mut limbs = [0; LIMBS];
    for (limb, part) in limbs.iter_mut().zip(bytes.rchunks(8)) {
        *limb = part.iter().fold(0, |limb, byte| limb << 8 | u64::from(*byte));
    }
    limbs
}

fn bytes(number: &Number) -> Vec<u8> {
    number.iter().rev().flat_map(|limb| limb.to_be_bytes()).collect()
}

/// Takes the modulus off a number below twice the modulus, of which `carry` is the bit above the limbs.
fn reduced(mut value: Number, carry: bool, modulus: &Number) -> Number {
    let is_below = !carry && value.iter().rev().cmp(modulus.iter().rev()).is_lt();
    if is_below {
        return value;
    }
    let mut borrow = false;
    for (limb, taken) in value.iter_mut().zip(modulus) {
        let (less, first) = limb.overflowing_sub(*taken);
        let (less, second) = less.overflowing_sub(u64::from(borrow));
        (*limb, borrow) = (less, first || second);
    }
    value
}

/// Montgomery's product: `a * b / 2^2048` modulo the modulus, with no division. `inverse` is minus the inverse of the lowest
/// limb of the modulus, modulo a limb.
fn product(a: &Number, b: &Number, modulus: &Number, inverse: u64) -> Number {
    let mut sum = [0u64; LIMBS + 2];
    for limb in a {
        let mut carry = 0u128;
        for at in 0..LIMBS {
            let part = u128::from(sum[at]) + u128::from(*limb) * u128::from(b[at]) + carry;
            (sum[at], carry) = (part as u64, part >> 64);
        }
        let part = u128::from(sum[LIMBS]) + carry;
        (sum[LIMBS], sum[LIMBS + 1]) = (part as u64, (part >> 64) as u64);
        // What makes the lowest limb zero, so the sum can go down by one.
        let factor = sum[0].wrapping_mul(inverse);
        let mut carry = (u128::from(sum[0]) + u128::from(factor) * u128::from(modulus[0])) >> 64;
        for at in 1..LIMBS {
            let part = u128::from(sum[at]) + u128::from(factor) * u128::from(modulus[at]) + carry;
            (sum[at - 1], carry) = (part as u64, part >> 64);
        }
        let part = u128::from(sum[LIMBS]) + carry;
        (sum[LIMBS - 1], sum[LIMBS]) = (part as u64, sum[LIMBS + 1] + (part >> 64) as u64);
    }
    let mut value = [0; LIMBS];
    value.copy_from_slice(&sum[..LIMBS]);
    reduced(value, sum[LIMBS] != 0, modulus)
}

/// `base` to the power of `exponent`, whose bytes start with the most significant, modulo an odd `modulus`. Nothing here hides
/// the exponent from one who measures the time, which a key that everyone has does not need.
fn power(base: &Number, exponent: &[u8], modulus: &Number) -> Number {
    let mut inverse = 1u64;
    for _ in 0..6 {
        inverse = inverse.wrapping_mul(2u64.wrapping_sub(modulus[0].wrapping_mul(inverse)));
    }
    let inverse = inverse.wrapping_neg();
    let mut one = [0; LIMBS];
    one[0] = 1;
    // 2^4096 modulo the modulus, which takes a number into Montgomery's form.
    let mut square = one;
    for _ in 0..2 * SIZE * 8 {
        let carry = square[LIMBS - 1] >> 63 != 0;
        let mut low = 0;
        for limb in &mut square {
            (*limb, low) = (*limb << 1 | low, *limb >> 63);
        }
        square = reduced(square, carry, modulus);
    }
    let base = product(base, &square, modulus, inverse);
    let mut result = product(&one, &square, modulus, inverse);
    for bit in exponent.iter().flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1 != 0)) {
        result = product(&result, &result, modulus, inverse);
        if bit {
            result = product(&result, &base, modulus, inverse);
        }
    }
    product(&result, &one, modulus, inverse)
}

/// What an RSA signature of PKCS #1 v1.5 is made of: the hash of the message, named and padded to the size of the key.
fn padded(message: &[u8]) -> Vec<u8> {
    const SHA256: [u8; 19] = [0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20];
    let hash = Sha256::digest(message);
    let mut padded = vec![0xff; SIZE - SHA256.len() - hash.len()];
    (padded[0], padded[1]) = (0, 1);
    *padded.last_mut().expect("the padding is longer than its ends") = 0;
    padded.extend(SHA256);
    padded.extend(hash);
    padded
}

fn signature(message: &[u8]) -> Vec<u8> {
    let (modulus, exponent) = KEY.split_at(SIZE);
    bytes(&power(&number(&padded(message)), exponent, &number(modulus)))
}

/// The public key as a certificate holds it.
fn public_key() -> Vec<u8> {
    const START: [u8; 33] = [
        0x30, 0x82, 0x01, 0x22, 0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00, 0x03, 0x82, 0x01, 0x0f, 0x00, 0x30,
        0x82, 0x01, 0x0a, 0x02, 0x82, 0x01, 0x01, 0x00,
    ];
    /// The public exponent 65537.
    const END: [u8; 5] = [0x02, 0x03, 0x01, 0x00, 0x01];
    [&START[..], &KEY[..SIZE], &END[..]].concat()
}

fn short(bytes: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?)))
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn put(bytes: &mut [u8], at: usize, value: usize) {
    bytes[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
}

/// Points the instrumentation of a compiled manifest at another package. The name there is the manifest's own package too,
/// which stays, so the new one is one more string. `None` for a manifest that is not built as `aapt2` builds this one.
fn retarget(manifest: &[u8], package: &str) -> Option<Vec<u8>> {
    /// The strings follow the header of the file.
    const POOL: usize = 8;
    const STRINGS: usize = 0x0001;
    const RESOURCES: usize = 0x0180;
    const ELEMENT: usize = 0x0102;
    const UTF8: usize = 0x100;
    /// `android:targetPackage`.
    const TARGET_PACKAGE: usize = 0x0101_0021;
    /// A value that is a string.
    const STRING: u8 = 3;
    let (header, size, count, styles, flags, start) = (
        short(manifest, POOL + 2)?,
        long(manifest, POOL + 4)?,
        long(manifest, POOL + 8)?,
        long(manifest, POOL + 12)?,
        long(manifest, POOL + 16)?,
        long(manifest, POOL + 20)?,
    );
    if short(manifest, POOL)? != STRINGS || styles != 0 || flags & UTF8 != 0 {
        return None;
    }
    let units: Vec<u16> = package.encode_utf16().collect();
    let mut added = (units.len() as u16).to_le_bytes().to_vec();
    added.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    added.extend([0, 0]);
    added.resize(added.len().next_multiple_of(4), 0);
    let (offsets_end, pool_end) = (POOL + header + 4 * count, POOL + size);
    let grown = 4 + added.len();
    let mut patched = manifest.get(..offsets_end)?.to_vec();
    patched.extend(((size.checked_sub(start)?) as u32).to_le_bytes());
    patched.extend(manifest.get(offsets_end..pool_end)?);
    patched.extend(added);
    patched.extend(manifest.get(pool_end..)?);
    put(&mut patched, 4, manifest.len() + grown);
    put(&mut patched, POOL + 4, size + grown);
    put(&mut patched, POOL + 8, count + 1);
    put(&mut patched, POOL + 20, start + 4);
    let (mut at, mut names, mut found) = (pool_end + grown, Vec::new(), 0);
    while at < patched.len() {
        let (kind, header, size) = (short(&patched, at)?, short(&patched, at + 2)?, long(&patched, at + 4)?);
        if kind == RESOURCES {
            // The number Android knows each of the first names by.
            names = (at + header..at + size).step_by(4).map(|id| long(&patched, id)).collect::<Option<Vec<_>>>()?;
        }
        if kind == ELEMENT {
            let (first, each, attributes) = (short(&patched, at + header + 8)?, short(&patched, at + header + 10)?, short(&patched, at + header + 12)?);
            for attribute in (0..attributes).map(|index| at + header + first + index * each) {
                let is_target = names.get(long(&patched, attribute + 4)?) == Some(&TARGET_PACKAGE);
                if is_target && patched.get(attribute + 15) == Some(&STRING) {
                    put(&mut patched, attribute + 8, count);
                    put(&mut patched, attribute + 16, count);
                    found += 1;
                }
            }
        }
        at += size.max(8);
    }
    (found == 1).then_some(patched)
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, byte| (0..8).fold(crc ^ u32::from(*byte), |crc, _| crc >> 1 ^ (0xedb8_8320 & (crc & 1).wrapping_neg())))
}

/// The files of a ZIP archive, none of them compressed and each starting at a multiple of four as Android wants of the ones it
/// maps, and the directory that lists them.
fn archive(files: &[(&str, &[u8])]) -> (Vec<u8>, Vec<u8>) {
    const VERSION: u16 = 20;
    let (mut archive, mut directory) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let offset = archive.len() as u32;
        let padding = (4 - (archive.len() + 30 + name.len()) % 4) % 4;
        let (crc, size) = (crc32(data).to_le_bytes(), (data.len() as u32).to_le_bytes());
        // No flags, no compression, and the first day a ZIP archive knows.
        let described: Vec<u8> = [&[0, 0, 0, 0, 0, 0, 0x21, 0][..], &crc, &size, &size, &(name.len() as u16).to_le_bytes()].concat();
        archive.extend(
            [b"PK\x03\x04", &VERSION.to_le_bytes()[..], &described, &(padding as u16).to_le_bytes(), name.as_bytes(), &[0; 3][..padding], data].concat(),
        );
        directory
            .extend([b"PK\x01\x02", &VERSION.to_le_bytes()[..], &VERSION.to_le_bytes(), &described, &[0; 12], &offset.to_le_bytes(), name.as_bytes()].concat());
    }
    (archive, directory)
}

/// The end of a ZIP archive, which says where its directory starts.
fn ending(files: usize, directory: &[u8], start: usize) -> Vec<u8> {
    let count = (files as u16).to_le_bytes();
    [b"PK\x05\x06", &[0; 4][..], &count, &count, &(directory.len() as u32).to_le_bytes(), &(start as u32).to_le_bytes(), &[0; 2]].concat()
}

/// Bytes after their length.
fn counted(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_le_bytes()[..], bytes].concat()
}

/// The block of APK Signature Scheme v2 for an archive, which goes between its files and its directory. `ending` is the one
/// that has the directory right after the files, as it is hashed.
fn signing_block(files: &[u8], directory: &[u8], ending: &[u8]) -> Vec<u8> {
    /// RSASSA-PKCS1-v1_5 with SHA-256 over SHA-256 hashes of pieces of a megabyte.
    const ALGORITHM: [u8; 4] = 0x0103_u32.to_le_bytes();
    const PIECE: usize = 1 << 20;
    const SCHEME_V2: [u8; 4] = 0x7109_871a_u32.to_le_bytes();
    const MAGIC: &[u8; 16] = b"APK Sig Block 42";
    let pieces: Vec<&[u8]> = [files, directory, ending].into_iter().flat_map(|part| part.chunks(PIECE)).collect();
    let mut hash = Sha256::new().chain_update([0x5a]).chain_update((pieces.len() as u32).to_le_bytes());
    for piece in pieces {
        hash.update(Sha256::new().chain_update([0xa5]).chain_update((piece.len() as u32).to_le_bytes()).chain_update(piece).finalize());
    }
    let digest = [&ALGORITHM[..], &counted(&hash.finalize())].concat();
    let signed = [counted(&counted(&digest)), counted(&counted(CERTIFICATE)), counted(&[])].concat();
    let signatures = [&ALGORITHM[..], &counted(&signature(&signed))].concat();
    let signer = [counted(&signed), counted(&counted(&signatures)), counted(&public_key())].concat();
    let signers = counted(&counted(&signer));
    let size = ((8 + SCHEME_V2.len() + signers.len() + 8 + MAGIC.len()) as u64).to_le_bytes();
    [&size[..], &((SCHEME_V2.len() + signers.len()) as u64).to_le_bytes(), &SCHEME_V2, &signers, &size, MAGIC].concat()
}

/// The server's APK as an instrumentation of `package`. `None` when the manifest it was built with is none this can change.
pub fn apk(package: &str) -> Option<Vec<u8>> {
    let manifest = retarget(MANIFEST, package)?;
    let files: [(&str, &[u8]); 2] = [("AndroidManifest.xml", &manifest), ("classes.dex", artifacts::DEX)];
    let (archive, directory) = archive(&files);
    let block = signing_block(&archive, &directory, &ending(files.len(), &directory, archive.len()));
    let end = ending(files.len(), &directory, archive.len() + block.len());
    Some([archive, block, directory, end].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_signs_what_its_certificate_checks() {
        let (modulus, _) = KEY.split_at(SIZE);
        let signed = signature(b"signed data");
        // The public exponent takes a signature back to what was signed.
        assert_eq!(bytes(&power(&number(&signed), &[1, 0, 1], &number(modulus))), padded(b"signed data"));
        assert_ne!(signed, signature(b"other data"));
        let key = public_key();
        assert!(CERTIFICATE.windows(key.len()).any(|part| part == key), "debug.key and debug.cer are of one key");
    }

    #[test]
    fn a_power_is_taken_modulo_the_modulus() {
        let small = |value: u64| number(&value.to_be_bytes());
        assert_eq!(power(&small(4), &[13], &small(497)), small(445));
        assert_eq!(power(&small(2), &[1, 0], &small(1_000_000_007)), small(792_845_266));
        assert_eq!(power(&small(3), &[1, 2, 3], &small(1_000_000_007)), small(39_971_140));
        let mut large = [u64::MAX; LIMBS];
        large[0] -= 2;
        let mut below = large;
        below[0] -= 1;
        // One below the modulus is minus one, whose square is one.
        assert_eq!(power(&below, &[2], &large), small(1));
    }

    #[test]
    fn the_server_is_an_instrumentation_of_the_app() {
        let text = |name: &str| name.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
        let has = |manifest: &[u8], name: &str| manifest.windows(2 * name.len()).any(|part| part == text(name));
        let manifest = retarget(MANIFEST, "dev.app.under.test").unwrap();
        assert!(has(&manifest, "dev.app.under.test") && has(&manifest, artifacts::PACKAGE));
        assert_eq!((long(&manifest, 4), manifest.len() % 4), (Some(manifest.len()), 0));
        let (strings, pool, grown) = (long(MANIFEST, 16).unwrap(), 8 + long(MANIFEST, 12).unwrap(), manifest.len() - MANIFEST.len());
        assert_eq!((long(&manifest, 16), long(&manifest, 12)), (Some(strings + 1), Some(pool - 8 + grown)));
        // After the strings, nothing changed but the one attribute, which names the new string as its text and as its value.
        let changed: Vec<usize> = (pool..MANIFEST.len()).step_by(4).filter(|at| long(MANIFEST, *at) != long(&manifest, at + grown)).collect();
        assert_eq!(changed.len(), 2, "{changed:?}");
        assert_eq!(changed[1] - changed[0], 8);
        assert!(changed.iter().all(|at| long(MANIFEST, *at) != Some(strings) && long(&manifest, at + grown) == Some(strings)));
        assert_eq!(retarget(&MANIFEST[..MANIFEST.len() / 2], "dev.app"), None);
        assert_eq!(retarget(&manifest[8..], "dev.app"), None);
    }

    #[test]
    fn the_apk_is_a_signed_archive() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        let apk = apk("dev.app").unwrap();
        let end = apk.len() - 22;
        assert_eq!(&apk[end..end + 4], b"PK\x05\x06");
        let (count, size, start) = (short(&apk, end + 10).unwrap(), long(&apk, end + 12).unwrap(), long(&apk, end + 16).unwrap());
        assert_eq!((count, start + size), (2, end));
        assert_eq!(&apk[start - 16..start], b"APK Sig Block 42");
        let mut at = start;
        for name in ["AndroidManifest.xml", "classes.dex"] {
            assert_eq!(&apk[at..at + 4], b"PK\x01\x02");
            let (packed, whole, local) = (long(&apk, at + 20).unwrap(), long(&apk, at + 24).unwrap(), long(&apk, at + 42).unwrap());
            assert_eq!(&apk[at + 46..at + 46 + name.len()], name.as_bytes());
            let data = local + 30 + short(&apk, local + 26).unwrap() + short(&apk, local + 28).unwrap();
            assert_eq!((packed, data % 4), (whole, 0), "{name}");
            assert_eq!(crc32(&apk[data..data + whole]), long(&apk, at + 16).unwrap() as u32, "{name}");
            at += 46 + name.len();
        }
        assert!(apk.ends_with(&[0, 0]) && apk.windows(artifacts::DEX.len()).any(|part| part == artifacts::DEX));
    }
}
