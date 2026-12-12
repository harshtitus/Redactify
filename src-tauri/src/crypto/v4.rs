//! Recovery container format 4, suite `RCS-1` (TRD 1.4 sections 48.5.1-48.5.4).
//!
//! ```text
//! +--------------------------------------------------------------+
//! | magic            "REDACTIFY" (9 bytes)                       |
//! | envelope         u8 = 2  (1 is the RCS-0 envelope of 1-3)    |
//! | header length    u32 LE                                       |
//! | header           canonical JSON (sorted keys, no whitespace)  |
//! | header MAC       HMAC-SHA-256, 32 bytes                       |
//! | ciphertext       AES-256-GCM, tag appended (16 bytes)         |
//! +--------------------------------------------------------------+
//! ```
//!
//! Key schedule: an Argon2id master key (profile `a2id-1`) is
//! expanded with HKDF-SHA-256, salt = the container salt, into two
//! purpose-restricted keys:
//!
//! * `redactify:rcs1:payload-enc:1` -- the AES-256-GCM key;
//! * `redactify:rcs1:record-mac:1` -- the HMAC-SHA-256 key.
//!
//! The header MAC covers everything before it (magic, envelope byte, header
//! length and the canonical header, which holds the compatibility manifest),
//! and is verified BEFORE decryption, so an edited or downgraded manifest
//! fails before any ciphertext is touched. The same bytes are the AES-GCM
//! additional data. Each file gets a fresh salt, so its keys are fresh, and
//! each payload key encrypts exactly one message under a 96-bit random nonce:
//! nonce reuse under one key is impossible by construction.
//!
//! RFV-07: this module can always READ format 4. Writing it is gated by the
//! `recovery-v4` Cargo feature, off by default, until the independent
//! cryptographic review is recorded.

use std::collections::BTreeMap;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

use super::{derive_key, KdfParams, MAGIC, NONCE_LEN, SALT_LEN, TAG_LEN};
use crate::error::{RedactifyError, Result};

/// The envelope byte that follows the magic in a format 4 container.
pub const ENVELOPE_V4: u8 = 2;
/// The payload format number this module writes and reads.
pub const FORMAT_VERSION: u32 = 4;
/// The only suite format 4 allows (RFV-02: one suite per format initially).
pub const SUITE: &str = "RCS-1";
/// The only KDF profile format 4 allows.
pub const KDF_PROFILE: &str = "a2id-1";
/// HKDF context string for the payload encryption key (TRD 48.5.3).
pub const INFO_PAYLOAD_ENC: &[u8] = b"redactify:rcs1:payload-enc:1";
/// HKDF context string for the header MAC key (TRD 48.5.3).
pub const INFO_RECORD_MAC: &[u8] = b"redactify:rcs1:record-mac:1";
/// HMAC-SHA-256 output length.
pub const MAC_LEN: usize = 32;
/// The largest canonical header a reader accepts. A real header is a few
/// hundred bytes; the bound keeps a crafted length from driving allocation.
pub const MAX_HEADER_LEN: u32 = 4096;

/// The `a2id-1` minimum (TRD 48.5.3): OWASP's second Argon2id profile. A container
/// declaring less is refused; calibration may only go upward.
pub const A2ID1_MIN: KdfParams = KdfParams {
    time_cost: 1,
    memory_cost: 47_104, // 46 MiB, in KiB
    parallelism: 1,
};

/// The compatibility manifest (section 48.5.4): the schema ids this container
/// declares. Format 4 allows exactly one combination.
/// Canonical JSON (TRD 1.4 section 48.5.3; DEV-18): object keys
/// sorted at every depth, no insignificant whitespace. Sorted explicitly, so
/// the bytes do not depend on serde_json's `preserve_order` feature, which a
/// dependency could switch on, or on the order a `HashMap` iterates.
pub fn canonical_json<T: serde::Serialize>(value: &T) -> Result<Vec<u8>> {
    fn sorted(value: serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(map) => {
                let mut entries: Vec<(String, serde_json::Value)> = map.into_iter().collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                let mut out = serde_json::Map::new();
                for (key, inner) in entries {
                    out.insert(key, sorted(inner));
                }
                serde_json::Value::Object(out)
            }
            serde_json::Value::Array(items) => {
                serde_json::Value::Array(items.into_iter().map(sorted).collect())
            }
            other => other,
        }
    }
    let value = serde_json::to_value(value).map_err(|_| RedactifyError::EncryptionError)?;
    serde_json::to_vec(&sorted(value)).map_err(|_| RedactifyError::EncryptionError)
}

/// The only schema ids a format 4 container may declare (TRD 48.5.4).
pub fn allowed_manifest() -> BTreeMap<String, String> {
    [
        ("payload", "redactify.recovery.payload/2"),
        // DEV-18 (TRD 48.5.3): format 4 stores the version 1 mapping, as format 3 does.
        ("mapping", "redactify.recovery.mapping/1"),
        ("rehydration", "redactify.recovery.rehydration/1"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

/// The canonical header of a format 4 container.
///
/// Serialised with serde_json, whose maps (here `BTreeMap`) are written with
/// sorted keys and no insignificant whitespace; struct fields are declared in
/// sorted order for the same reason. `canonical_header_is_stable` pins it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    pub format_version: u32,
    pub kdf: KdfRecord,
    pub kdf_profile: String,
    pub manifest: BTreeMap<String, String>,
    /// Hex, [`NONCE_LEN`] bytes.
    pub nonce: String,
    /// Hex, [`SALT_LEN`] bytes.
    pub salt: String,
    pub suite: String,
}

/// The Argon2id parameters, recorded in the header (calibration is recorded).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KdfRecord {
    pub m: u32,
    pub p: u32,
    pub t: u32,
}

impl From<KdfParams> for KdfRecord {
    fn from(p: KdfParams) -> Self {
        Self {
            m: p.memory_cost,
            p: p.parallelism,
            t: p.time_cost,
        }
    }
}

impl From<KdfRecord> for KdfParams {
    fn from(r: KdfRecord) -> Self {
        Self {
            time_cost: r.t,
            memory_cost: r.m,
            parallelism: r.p,
        }
    }
}

/// Whether `params` meet the `a2id-1` floor and stay under the reader ceilings.
pub fn a2id1_acceptable(params: KdfParams) -> bool {
    params.within_bounds()
        && params.time_cost >= A2ID1_MIN.time_cost
        && params.memory_cost >= A2ID1_MIN.memory_cost
        && params.parallelism >= A2ID1_MIN.parallelism
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex<const N: usize>(text: &str) -> Result<[u8; N]> {
    if text.len() != N * 2 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    let mut out = [0u8; N];
    for (i, chunk) in text.as_bytes().chunks(2).enumerate() {
        let pair = std::str::from_utf8(chunk).map_err(|_| RedactifyError::InvalidRecoveryFile)?;
        out[i] = u8::from_str_radix(pair, 16).map_err(|_| RedactifyError::InvalidRecoveryFile)?;
    }
    Ok(out)
}

/// The two purpose-restricted keys of one container.
struct Keys {
    enc: Zeroizing<[u8; 32]>,
    mac: Zeroizing<[u8; 32]>,
}

fn derive_keys(password: &str, salt: &[u8; SALT_LEN], params: KdfParams) -> Result<Keys> {
    let master = derive_key(password, salt, params)?;
    let hk = Hkdf::<Sha256>::new(Some(salt), master.as_ref());
    let mut enc = Zeroizing::new([0u8; 32]);
    let mut mac = Zeroizing::new([0u8; 32]);
    hk.expand(INFO_PAYLOAD_ENC, enc.as_mut())
        .map_err(|_| RedactifyError::EncryptionError)?;
    hk.expand(INFO_RECORD_MAC, mac.as_mut())
        .map_err(|_| RedactifyError::EncryptionError)?;
    Ok(Keys { enc, mac })
}

fn header_mac(key: &[u8; 32], authenticated: &[u8]) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC takes any key length");
    mac.update(authenticated);
    mac
}

/// Encrypt a payload into a format 4 container.
///
/// `params` must meet the `a2id-1` floor. Not gated here: the gate is in the
/// caller that decides which format a job writes ([`writer_enabled`]).
pub fn encrypt(payload: &[u8], password: &str, params: KdfParams) -> Result<Vec<u8>> {
    if password.is_empty() || !a2id1_acceptable(params) {
        return Err(RedactifyError::EncryptionError);
    }
    let mut rng = rand::thread_rng();
    let salt: [u8; SALT_LEN] = rng.gen();
    let nonce_bytes: [u8; NONCE_LEN] = rng.gen();
    let keys = derive_keys(password, &salt, params)?;

    let header = Header {
        format_version: FORMAT_VERSION,
        kdf: params.into(),
        kdf_profile: KDF_PROFILE.to_string(),
        manifest: allowed_manifest(),
        nonce: hex(&nonce_bytes),
        salt: hex(&salt),
        suite: SUITE.to_string(),
    };
    let header_json = serde_json::to_vec(&header).map_err(|_| RedactifyError::EncryptionError)?;
    let header_len =
        u32::try_from(header_json.len()).map_err(|_| RedactifyError::EncryptionError)?;

    let mut container = Vec::with_capacity(64 + header_json.len() + payload.len());
    container.extend_from_slice(MAGIC);
    container.push(ENVELOPE_V4);
    container.extend_from_slice(&header_len.to_le_bytes());
    container.extend_from_slice(&header_json);
    let authenticated_len = container.len();
    let tag = header_mac(&keys.mac, &container).finalize().into_bytes();
    container.extend_from_slice(&tag);

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(keys.enc.as_ref()));
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: payload,
                aad: &container[..authenticated_len],
            },
        )
        .map_err(|_| RedactifyError::EncryptionError)?;
    container.extend_from_slice(&ciphertext);
    Ok(container)
}

/// Whether `container` is a format 4 envelope (without validating it).
pub fn is_v4(container: &[u8]) -> bool {
    container.len() > MAGIC.len()
        && &container[..MAGIC.len()] == MAGIC
        && container[MAGIC.len()] == ENVELOPE_V4
}

/// Parse and validate a format 4 header without any key derivation.
///
/// Refuses (InvalidRecoveryFile) a malformed envelope, an unknown suite,
/// profile or format number, a manifest other than the one allowed
/// combination, and KDF parameters below the `a2id-1` floor or above the
/// reader ceilings (section 48.5.4: unknown combinations fail closed).
pub fn parse_header(container: &[u8]) -> Result<(Header, usize)> {
    let fixed = MAGIC.len() + 1 + 4;
    if !is_v4(container) || container.len() < fixed {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    let len_bytes: [u8; 4] = container[MAGIC.len() + 1..fixed]
        .try_into()
        .map_err(|_| RedactifyError::InvalidRecoveryFile)?;
    let header_len = u32::from_le_bytes(len_bytes);
    if header_len == 0 || header_len > MAX_HEADER_LEN {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    let header_end = fixed + header_len as usize;
    if container.len() < header_end + MAC_LEN + TAG_LEN {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    let header: Header = serde_json::from_slice(&container[fixed..header_end])
        .map_err(|_| RedactifyError::InvalidRecoveryFile)?;
    // The bytes on disk must BE the canonical form: a reordered or padded
    // header is not one this writer produced, and accepting it would let two
    // byte strings authenticate as the same header.
    let canonical = serde_json::to_vec(&header).map_err(|_| RedactifyError::InvalidRecoveryFile)?;
    if canonical != container[fixed..header_end] {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    if header.format_version != FORMAT_VERSION
        || header.suite != SUITE
        || header.kdf_profile != KDF_PROFILE
        || header.manifest != allowed_manifest()
        || !a2id1_acceptable(header.kdf.into())
    {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    Ok((header, header_end))
}

/// Authenticate and decrypt a format 4 container.
///
/// The header MAC is checked (in constant time) before decryption. A wrong
/// password and a tampered container both fail as `AuthenticationFailed`,
/// indistinguishably, exactly as in the earlier envelope.
pub fn decrypt(container: &[u8], password: &str) -> Result<Zeroizing<Vec<u8>>> {
    let (header, header_end) = parse_header(container)?;
    let salt: [u8; SALT_LEN] = unhex(&header.salt)?;
    let nonce: [u8; NONCE_LEN] = unhex(&header.nonce)?;
    let keys = derive_keys(password, &salt, header.kdf.into())?;

    let tag = &container[header_end..header_end + MAC_LEN];
    header_mac(&keys.mac, &container[..header_end])
        .verify_slice(tag)
        .map_err(|_| RedactifyError::AuthenticationFailed)?;

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(keys.enc.as_ref()));
    cipher
        .decrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &container[header_end + MAC_LEN..],
                aad: &container[..header_end],
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| RedactifyError::AuthenticationFailed)
}

/// Whether this build writes format 4 (RFV-07, TRD 48.5.1): only with the
/// `recovery-v4` feature, which stays off until the independent
/// cryptographic review is recorded.
pub const fn writer_enabled() -> bool {
    cfg!(feature = "recovery-v4")
}

/// Pick `a2id-1` parameters for this machine: the minimum, with the time cost
/// raised until one derivation takes about `target` (TRD 48.5.3: calibrate upward,
/// record the result). Never returns less than [`A2ID1_MIN`].
pub fn calibrate(target: std::time::Duration) -> KdfParams {
    let mut params = A2ID1_MIN;
    let salt = [0u8; SALT_LEN];
    while params.time_cost < super::MAX_TIME_COST {
        let started = std::time::Instant::now();
        if derive_key("calibration", &salt, params).is_err() {
            break;
        }
        if started.elapsed() >= target {
            break;
        }
        params.time_cost += 1;
    }
    params
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 5869 Appendix A.1 (SHA-256): proves the `hkdf` crate is wired to
    /// SHA-256 as the key schedule assumes.
    #[test]
    fn hkdf_matches_rfc_5869_test_case_1() {
        let ikm = [0x0bu8; 22];
        let salt: Vec<u8> = (0x00u8..=0x0c).collect();
        let info: Vec<u8> = (0xf0u8..=0xf9).collect();
        let mut okm = [0u8; 42];
        Hkdf::<Sha256>::new(Some(&salt), &ikm)
            .expand(&info, &mut okm)
            .unwrap();
        assert_eq!(
            hex(&okm),
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
        );
    }

    /// RFC 4231 test case 2 (HMAC-SHA-256).
    #[test]
    fn hmac_matches_rfc_4231_test_case_2() {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(b"Jefe").unwrap();
        mac.update(b"what do ya want for nothing?");
        assert_eq!(
            hex(&mac.finalize().into_bytes()),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn a_format_four_container_round_trips() {
        let container = encrypt(b"recovery payload", "pw", A2ID1_MIN).unwrap();
        assert!(is_v4(&container));
        assert_eq!(
            decrypt(&container, "pw").unwrap().as_slice(),
            b"recovery payload"
        );
    }

    #[test]
    fn a_wrong_password_fails_authentication_without_plaintext() {
        let container = encrypt(b"secret", "right", A2ID1_MIN).unwrap();
        assert!(matches!(
            decrypt(&container, "wrong"),
            Err(RedactifyError::AuthenticationFailed)
        ));
    }

    /// TRD 48.5.3: the header MAC covers the manifest. Editing a header byte while
    /// keeping it valid canonical JSON (a different nonce) fails at the MAC.
    #[test]
    fn an_edited_header_fails_the_header_mac() {
        let mut container = encrypt(b"payload", "pw", A2ID1_MIN).unwrap();
        let start = MAGIC.len() + 1 + 4;
        let header_len =
            u32::from_le_bytes(container[MAGIC.len() + 1..start].try_into().unwrap()) as usize;
        let header = std::str::from_utf8(&container[start..start + header_len])
            .unwrap()
            .to_string();
        let at = header.find("\"nonce\":\"").unwrap() + "\"nonce\":\"".len();
        let flipped = if &header[at..=at] == "0" { "1" } else { "0" };
        container[start + at..start + at + 1].copy_from_slice(flipped.as_bytes());
        assert!(matches!(
            decrypt(&container, "pw"),
            Err(RedactifyError::AuthenticationFailed)
        ));
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let mut container = encrypt(b"payload", "pw", A2ID1_MIN).unwrap();
        let last = container.len() - 1;
        container[last] ^= 0xFF;
        assert!(matches!(
            decrypt(&container, "pw"),
            Err(RedactifyError::AuthenticationFailed)
        ));
    }

    /// Section 48.5.4: anything outside the one allowed combination fails
    /// closed, before key derivation. Each forged header is valid canonical
    /// JSON, so the refusal is the manifest check, not a parse error.
    #[test]
    fn unknown_suite_profile_manifest_or_weak_kdf_fail_closed() {
        let good = encrypt(b"payload", "pw", A2ID1_MIN).unwrap();
        let (header, _) = parse_header(&good).unwrap();
        let mut forgeries: Vec<Header> = Vec::new();
        forgeries.push(Header {
            suite: "RCS-0".into(),
            ..header.clone()
        });
        forgeries.push(Header {
            kdf_profile: "a2id-0".into(),
            ..header.clone()
        });
        forgeries.push(Header {
            format_version: 5,
            ..header.clone()
        });
        let mut manifest = header.manifest.clone();
        manifest.insert("payload".into(), "redactify.recovery.payload/9".into());
        forgeries.push(Header {
            manifest,
            ..header.clone()
        });
        // Below the a2id-1 floor: today's 19 MiB parameters.
        forgeries.push(Header {
            kdf: KdfParams::default().into(),
            ..header.clone()
        });
        for forged in forgeries {
            let json = serde_json::to_vec(&forged).unwrap();
            let mut container = Vec::new();
            container.extend_from_slice(MAGIC);
            container.push(ENVELOPE_V4);
            container.extend_from_slice(&(json.len() as u32).to_le_bytes());
            container.extend_from_slice(&json);
            container.extend_from_slice(&[0u8; MAC_LEN + TAG_LEN + 8]);
            assert!(
                matches!(
                    decrypt(&container, "pw"),
                    Err(RedactifyError::InvalidRecoveryFile)
                ),
                "{forged:?} must be refused"
            );
        }
    }

    /// The header on disk is the canonical form: sorted keys, no whitespace.
    #[test]
    fn canonical_header_is_stable() {
        let container = encrypt(b"x", "pw", A2ID1_MIN).unwrap();
        let (header, end) = parse_header(&container).unwrap();
        let text = std::str::from_utf8(&container[MAGIC.len() + 5..end]).unwrap();
        assert!(!text.contains(' ') && !text.contains('\n'), "{text}");
        let keys: Vec<&str> = [
            "format_version",
            "kdf",
            "kdf_profile",
            "manifest",
            "nonce",
            "salt",
            "suite",
        ]
        .to_vec();
        let positions: Vec<usize> = keys
            .iter()
            .map(|k| text.find(&format!("\"{k}\"")).unwrap())
            .collect();
        assert!(
            positions.windows(2).all(|w| w[0] < w[1]),
            "keys not sorted: {text}"
        );
        assert_eq!(header.manifest, allowed_manifest());
    }

    /// A padded (non-canonical) header is refused even with valid JSON.
    #[test]
    fn a_non_canonical_header_is_refused() {
        let good = encrypt(b"payload", "pw", A2ID1_MIN).unwrap();
        let (header, _) = parse_header(&good).unwrap();
        let padded = serde_json::to_vec_pretty(&header).unwrap();
        let mut container = Vec::new();
        container.extend_from_slice(MAGIC);
        container.push(ENVELOPE_V4);
        container.extend_from_slice(&(padded.len() as u32).to_le_bytes());
        container.extend_from_slice(&padded);
        container.extend_from_slice(&[0u8; MAC_LEN + TAG_LEN + 8]);
        assert!(matches!(
            decrypt(&container, "pw"),
            Err(RedactifyError::InvalidRecoveryFile)
        ));
    }

    #[test]
    fn weak_parameters_are_refused_on_write() {
        assert!(matches!(
            encrypt(b"x", "pw", KdfParams::default()),
            Err(RedactifyError::EncryptionError)
        ));
    }

    /// RFV-07: the default build does not write format 4.
    #[test]
    fn the_default_build_does_not_write_format_four() {
        assert_eq!(writer_enabled(), cfg!(feature = "recovery-v4"));
        #[cfg(not(feature = "recovery-v4"))]
        assert!(!writer_enabled());
    }

    #[test]
    fn calibration_never_goes_below_the_floor() {
        let params = calibrate(std::time::Duration::from_millis(1));
        assert!(a2id1_acceptable(params));
        assert!(params.memory_cost >= A2ID1_MIN.memory_cost);
    }
}

#[cfg(test)]
mod dev18_canonical {
    //! TRD 1.4 section 48.5 (DEV-18).
    use super::*;

    #[test]
    fn keys_are_sorted_at_every_depth_whatever_the_insertion_order() {
        let mut first = std::collections::HashMap::new();
        let mut second = std::collections::HashMap::new();
        for key in ["zeta", "alpha", "mu", "beta"] {
            first.insert(
                key.to_string(),
                serde_json::json!({"y": 1, "b": [ {"k": 2, "a": 3} ]}),
            );
        }
        for key in ["beta", "mu", "alpha", "zeta"] {
            second.insert(
                key.to_string(),
                serde_json::json!({"b": [ {"a": 3, "k": 2} ], "y": 1}),
            );
        }
        let a = canonical_json(&first).unwrap();
        assert_eq!(a, canonical_json(&second).unwrap());
        assert_eq!(
            String::from_utf8(a).unwrap(),
            r#"{"alpha":{"b":[{"a":3,"k":2}],"y":1},"beta":{"b":[{"a":3,"k":2}],"y":1},"mu":{"b":[{"a":3,"k":2}],"y":1},"zeta":{"b":[{"a":3,"k":2}],"y":1}}"#
        );
    }

    #[test]
    fn the_manifest_names_the_mapping_version_the_validator_checks() {
        assert_eq!(
            allowed_manifest().get("mapping").map(String::as_str),
            Some(
                format!(
                    "redactify.recovery.mapping/{}",
                    crate::placeholder::MAPPING_VERSION
                )
                .as_str()
            )
        );
    }
}
