// SPDX-License-Identifier: MIT
//! Android apps: the app without the game, with the player's image and the translated code as files of it, signed anew
//! (APK Signature Scheme v2).
//!
//! The signature is over the whole file in three parts: the entries, the list of files, and the end (with the list's place
//! replaced by the signing block's). Each part is digested in pieces of 1 MiB (SHA-256 of 0xa5, the piece's length and the
//! piece), and these digests together (SHA-256 of 0x5a, their count and them). The signing block, between the entries and the
//! list, holds the digest, a certificate for the key, the signature (ECDSA, P-256) and the public key.

use p256::ecdsa::signature::Signer;
use p256::ecdsa::{DerSignature, SigningKey};
use sha2::{Digest, Sha256};

const CHUNK: usize = 1 << 20;
/// APK Signature Scheme v2's block id.
const V2_ID: u32 = 0x7109_871a;
/// ECDSA with SHA-256 over 1 MiB chunks.
const ECDSA_SHA256: u32 = 0x0201;
const MAGIC: &[u8; 16] = b"APK Sig Block 42";
/// The end's size, without a remark.
const END: usize = 22;

/// The digests of what comes piece by piece.
#[derive(Default)]
pub struct Digests {
    chunk: Vec<u8>,
    all: Vec<[u8; 32]>,
}

impl Digests {
    pub fn add(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let n = (CHUNK - self.chunk.len()).min(data.len());
            self.chunk.extend(&data[..n]);
            data = &data[n..];
            if self.chunk.len() == CHUNK {
                self.all.push(chunk_digest(&self.chunk));
                self.chunk.clear();
            }
        }
    }

    fn end(mut self) -> Vec<[u8; 32]> {
        if !self.chunk.is_empty() {
            self.all.push(chunk_digest(&self.chunk));
        }
        self.all
    }
}

fn chunk_digest(c: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update([0xa5]);
    h.update((c.len() as u32).to_le_bytes());
    h.update(c);
    h.finalize().into()
}

fn word(b: &[u8], at: usize) -> Option<usize> {
    let b = b.get(at..at + 4)?;
    Some(u32::from_le_bytes(b.try_into().ok()?) as usize)
}

/// An app without its signature, so that files can be added.
pub fn unsigned(app: &[u8]) -> Option<Vec<u8>> {
    let end = app.len().checked_sub(END)?;
    let list = word(app, end + 16)?;
    let mut entries = list;
    if list >= 24 && app.get(list - 16..list)? == MAGIC {
        let size = u64::from_le_bytes(app[list - 24..list - 16].try_into().ok()?);
        entries = list.checked_sub(usize::try_from(size).ok()? + 8)?;
    }
    let mut out = app.get(..entries)?.to_vec();
    out.extend(app.get(list..)?);
    let end = out.len() - END;
    out[end + 16..end + 20].copy_from_slice(&(entries as u32).to_le_bytes());
    Some(out)
}

/// The app's last part signed: `last` is what stands after the last file, which is at `at`: the list of files and the end.
/// `before` has digested all that is before it.
pub fn sign(before: Digests, at: u32, last: &[u8]) -> Option<Vec<u8>> {
    let (list, end) = last.split_at(last.len().checked_sub(END)?);
    let mut end = end.to_vec();
    if word(&end, 16)? != at as usize {
        return None;
    }
    let mut out = signing_block(&ApkKey::builtin(), before.end(), list, &end);
    let list_at = at.checked_add(u32::try_from(out.len()).ok()?)?;
    end[16..20].copy_from_slice(&list_at.to_le_bytes());
    out.extend(list);
    out.extend(end);
    Some(out)
}

// ---- DER, for the certificate ----

fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = content.len();
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let bytes: Vec<u8> = (n as u32)
            .to_be_bytes()
            .into_iter()
            .skip_while(|&b| b == 0)
            .collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend_from_slice(&bytes);
    }
    out.extend_from_slice(content);
    out
}

fn seq(parts: &[&[u8]]) -> Vec<u8> {
    der(0x30, &parts.concat())
}

const OID_ECDSA_SHA256: &[u8] = &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const OID_EC_PUBLIC_KEY: &[u8] = &[0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const OID_P256: &[u8] = &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const OID_CN: &[u8] = &[0x06, 0x03, 0x55, 0x04, 0x03];

/// A signing key for APKs (a P-256 private key).
pub struct ApkKey(SigningKey);

impl ApkKey {
    /// The converter's key, the same everywhere: every converted APK is
    /// signed with it, so that one installs over another, whoever made
    /// them. It is derived from a fixed text and is no secret; it vouches
    /// only for "made by this converter".
    pub fn builtin() -> ApkKey {
        let seed = Sha256::digest(b"PkmnChannelRecomp APK signing key, version 1");
        ApkKey::from_bytes(&seed).expect("the built-in key is a valid P-256 key")
    }

    /// From 32 random bytes (the private scalar).
    pub fn from_bytes(b: &[u8]) -> Result<ApkKey, String> {
        SigningKey::from_slice(b)
            .map(ApkKey)
            .map_err(|_| "the signing key is not a valid P-256 key".to_string())
    }

    /// SubjectPublicKeyInfo, DER.
    fn public_key(&self) -> Vec<u8> {
        let point = self.0.verifying_key().to_encoded_point(false);
        let mut bits = vec![0u8];
        bits.extend_from_slice(point.as_bytes());
        seq(&[&seq(&[OID_EC_PUBLIC_KEY, OID_P256]), &der(0x03, &bits)])
    }

    fn sign(&self, data: &[u8]) -> Vec<u8> {
        let s: DerSignature = self.0.sign(data);
        s.as_bytes().to_vec()
    }

    /// A self-signed X.509 certificate for the key.
    fn certificate(&self) -> Vec<u8> {
        let spki = self.public_key();
        let name = seq(&[&der(
            0x31,
            &seq(&[OID_CN, &der(0x0c, b"GameRecomp converter")]),
        )]);
        // A positive serial number from the key.
        let mut serial = Sha256::digest(&spki)[..8].to_vec();
        serial[0] &= 0x7f;
        serial[0] |= 0x01;
        let alg = seq(&[OID_ECDSA_SHA256]);
        let validity = seq(&[&der(0x17, b"250101000000Z"), &der(0x18, b"20750101000000Z")]);
        let version = der(0xa0, &der(0x02, &[2]));
        let tbs = seq(&[
            &version,
            &der(0x02, &serial),
            &alg,
            &name,
            &validity,
            &name,
            &spki,
        ]);
        let mut sig_bits = vec![0u8];
        sig_bits.extend_from_slice(&self.sign(&tbs));
        seq(&[&tbs, &alg, &der(0x03, &sig_bits)])
    }
}

fn lp(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
}

/// The signing block of an app whose entries were digested into `entries`, with the list of files `cd` and the end `end` (as
/// if the list began where the block will).
fn signing_block(key: &ApkKey, entries: Vec<[u8; 32]>, cd: &[u8], end: &[u8]) -> Vec<u8> {
    let mut all = entries;
    for part in [cd, end] {
        all.extend(part.chunks(CHUNK).map(chunk_digest));
    }
    let mut h = Sha256::new();
    h.update([0x5a]);
    h.update((all.len() as u32).to_le_bytes());
    for d in &all {
        h.update(d);
    }
    let digest: [u8; 32] = h.finalize().into();

    // Signed data: digests, certificates, additional attributes.
    let mut one_digest = Vec::new();
    one_digest.extend_from_slice(&ECDSA_SHA256.to_le_bytes());
    lp(&mut one_digest, &digest);
    let mut digests = Vec::new();
    lp(&mut digests, &one_digest);
    let mut certs = Vec::new();
    lp(&mut certs, &key.certificate());
    let mut signed = Vec::new();
    lp(&mut signed, &digests);
    lp(&mut signed, &certs);
    lp(&mut signed, &[]);

    let mut one_sig = Vec::new();
    one_sig.extend_from_slice(&ECDSA_SHA256.to_le_bytes());
    lp(&mut one_sig, &key.sign(&signed));
    let mut sigs = Vec::new();
    lp(&mut sigs, &one_sig);

    let mut signer = Vec::new();
    lp(&mut signer, &signed);
    lp(&mut signer, &sigs);
    lp(&mut signer, &key.public_key());
    let mut signers = Vec::new();
    lp(&mut signers, &signer);
    let mut value = Vec::new();
    lp(&mut value, &signers);

    let mut pairs = Vec::new();
    pairs.extend_from_slice(&((4 + value.len()) as u64).to_le_bytes());
    pairs.extend_from_slice(&V2_ID.to_le_bytes());
    pairs.extend_from_slice(&value);
    let size = (pairs.len() + 8 + 16) as u64;
    let mut block = Vec::new();
    block.extend_from_slice(&size.to_le_bytes());
    block.extend_from_slice(&pairs);
    block.extend_from_slice(&size.to_le_bytes());
    block.extend_from_slice(MAGIC);
    block
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn le32(b: &[u8], at: usize) -> Result<usize, String> {
        word(b, at).ok_or_else(|| "truncated".to_string())
    }

    /// Length-prefixed fields, one after another.
    fn fields(mut b: &[u8]) -> Result<Vec<&[u8]>, String> {
        let mut out = Vec::new();
        while !b.is_empty() {
            let n = le32(b, 0)?;
            out.push(b.get(4..4 + n).ok_or("APK: truncated field")?);
            b = &b[4 + n..];
        }
        Ok(out)
    }

    /// Check a signature from scratch, as Android does: the digest over the whole file and the signature over it.
    pub fn verify<R: std::io::Read + std::io::Seek>(f: &mut R) -> Result<(), String> {
        use p256::ecdsa::signature::Verifier;
        use std::io::SeekFrom;
        let io = |e: std::io::Error| e.to_string();
        let len = f.seek(SeekFrom::End(0)).map_err(io)? as usize;
        let mut read_at = |at: usize, n: usize| -> Result<Vec<u8>, String> {
            let mut b = vec![0u8; n];
            f.seek(SeekFrom::Start(at as u64)).map_err(io)?;
            f.read_exact(&mut b).map_err(io)?;
            Ok(b)
        };
        let eocd_at = len.checked_sub(22).ok_or("APK: too short")?;
        let end = read_at(eocd_at, 22)?;
        if le32(&end, 0)? != 0x0605_4b50 {
            return Err("APK: no end record (or a comment after it)".into());
        }
        let cd_at = le32(&end, 16)?;
        let tail = read_at(cd_at.checked_sub(24).ok_or("APK: no signing block")?, 24)?;
        if &tail[8..] != MAGIC {
            return Err("APK: no signing block".into());
        }
        let size = u64::from_le_bytes(tail[..8].try_into().unwrap_or_default()) as usize;
        let block_at = cd_at
            .checked_sub(size + 8)
            .ok_or("APK: bad signing block size")?;
        let block = read_at(block_at, size + 8)?;
        // Find the v2 pair.
        let mut p = 8;
        let mut value = None;
        while p + 12 <= block.len() - 24 {
            let n = u64::from_le_bytes(block[p..p + 8].try_into().unwrap_or_default()) as usize;
            if le32(&block, p + 8)? == V2_ID as usize {
                value = block.get(p + 12..p + 8 + n);
            }
            p += 8 + n;
        }
        let value = value.ok_or("APK: no v2 signature")?;
        let signer = fields(
            fields(fields(value)?.first().ok_or("APK: no signers")?)?
                .first()
                .ok_or("APK: no signer")?,
        )?;
        let [signed, sigs, public] = signer[..] else {
            return Err("APK: signer".into());
        };
        let digest_entry = fields(fields(signed)?.first().ok_or("APK: digests")?)?;
        let first = digest_entry.first().ok_or("APK: no digest")?;
        if le32(first, 0)? != ECDSA_SHA256 as usize {
            return Err("APK: digest algorithm".into());
        }
        let digest = fields(&first[4..])?.first().copied().ok_or("APK: digest")?;

        // Recompute: the entries, the central directory, the end record with
        // the directory's offset replaced by the block's.
        let mut all: Vec<[u8; 32]> = Vec::new();
        let mut p = 0;
        while p < block_at {
            let n = CHUNK.min(block_at - p);
            all.push(chunk_digest(&read_at(p, n)?));
            p += n;
        }
        let cd = read_at(cd_at, eocd_at - cd_at)?;
        all.extend(cd.chunks(CHUNK).map(chunk_digest));
        let mut end = end;
        end[16..20].copy_from_slice(&(block_at as u32).to_le_bytes());
        all.push(chunk_digest(&end));
        let mut h = Sha256::new();
        h.update([0x5a]);
        h.update((all.len() as u32).to_le_bytes());
        for d in &all {
            h.update(d);
        }
        if digest != &h.finalize()[..] {
            return Err("APK: the content digest does not match".into());
        }
        let sig = fields(&fields(sigs)?.first().ok_or("APK: no signature")?[4..])?
            .first()
            .copied()
            .ok_or("APK: signature")?;
        // The public key's last 65 bytes are the uncompressed point.
        let point = public
            .get(public.len().saturating_sub(65)..)
            .ok_or("APK: public key")?;
        let vk =
            p256::ecdsa::VerifyingKey::from_sec1_bytes(point).map_err(|_| "APK: public key")?;
        let sig = DerSignature::try_from(sig).map_err(|_| "APK: signature encoding")?;
        vk.verify(signed, &sig)
            .map_err(|_| "APK: the signature does not verify".to_string())
    }

    #[test]
    fn an_app_is_signed_and_can_be_changed() {
        use crate::zip::{around, Entry};
        let mut empty = 0x0605_4b50u32.to_le_bytes().to_vec();
        empty.resize(END, 0);
        let big: Vec<u8> = (0..2 * CHUNK + 99).map(|i| (i % 253) as u8).collect();
        let add = |app: &[u8], name: &str| {
            let entry = Entry {
                name: name.into(),
                size: big.len() as u32,
                crc: 0,
            };
            let mut parts = around(app, &[entry], 4096).unwrap();
            let last = parts.pop().unwrap();
            let mut digests = Digests::default();
            let mut out = parts.remove(0);
            digests.add(&out);
            for part in big.chunks(77_777) {
                digests.add(part);
            }
            assert_eq!(out.len() % 4096, 0);
            out.extend(&big);
            out.extend(sign(digests, out.len() as u32, &last).unwrap());
            out
        };
        let check = |app: &[u8]| verify(&mut std::io::Cursor::new(app));
        let one = add(&empty, "assets/a");
        check(&one).unwrap();
        // Its own signature goes, and another file comes.
        let two = add(&unsigned(&one).unwrap(), "assets/b");
        check(&two).unwrap();
        let mut bad = two.clone();
        bad[5000] ^= 1;
        assert!(check(&bad).is_err());
        assert_eq!(unsigned(&empty).unwrap(), empty);
    }
}
