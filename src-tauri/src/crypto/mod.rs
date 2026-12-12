//! Cryptography for the recovery container (TRD sections 39-42).
//!
//! Every primitive comes from a maintained crate. The container is a versioned
//! binary envelope followed by an AES-256-GCM ciphertext whose key is derived
//! from the user's password with Argon2id.
//!
//! ```text
//! +---------------------------+
//! | magic            "REDACTIFY" (9 bytes)   |
//! | version          u8                       |
//! | kdf params       u32 * 3  (t, m, p)       |
//! | salt             16 bytes                 |
//! | nonce            12 bytes                 |
//! | payload length   u32                      |
//! | ciphertext       ..                       |
//! | GCM tag          16 bytes                 |
//! +---------------------------+
//! ```

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::Rng;
use zeroize::Zeroizing;

use crate::error::{RedactifyError, Result};

/// Recovery container format 4, suite RCS-1 (TRD 1.4 section 48.5; D-69,
/// D-70, D-73). Always readable; written only with the `recovery-v4` feature.
pub mod v4;

/// Container magic bytes (TRD section 39).
pub const MAGIC: &[u8; 9] = b"REDACTIFY";
/// Container format version.
pub const FORMAT_VERSION: u8 = 1;
/// Salt length in bytes.
pub const SALT_LEN: usize = 16;
/// Nonce length in bytes; 96 bits is the value AES-GCM is defined for.
pub const NONCE_LEN: usize = 12;
/// Key length in bytes; 32 bytes is AES-256.
pub const KEY_LEN: usize = 32;
/// Authentication tag length in bytes.
pub const TAG_LEN: usize = 16;

/// Argon2id parameters, stored in the header so a future release can raise
/// them without breaking files written by an older one (TRD section 41).
#[derive(Debug, Clone, Copy)]
pub struct KdfParams {
    pub time_cost: u32,
    pub memory_cost: u32,
    pub parallelism: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            time_cost: 3,
            memory_cost: 19_456,
            parallelism: 1,
        }
    }
}

/// A password held in memory (TRD 1.4 section 53, D-72).
///
/// Its buffer is overwritten when the value is dropped, so every copy -- the
/// IPC request, a cloned job option -- is wiped when it goes out of scope.
/// `Debug` prints no characters of it. This minimises the password's lifetime
/// in this process's memory; it does not promise the OS, the IPC layer or the
/// WebView never held a copy (section 53 forbids promising erasure).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// The password text.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl std::ops::Deref for Secret {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<&str> for Secret {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for Secret {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl serde::Serialize for Secret {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self)
    }
}

/// The largest Argon2id memory cost a container may declare, in KiB (1 GiB).
///
/// The parameters are read from the container header BEFORE the header is
/// authenticated -- the key they derive is what authenticates it -- so they
/// are attacker-controlled input. Without a ceiling, a crafted file declaring
/// `memory_cost = u32::MAX` makes Argon2 try to allocate 4 TiB and takes the
/// app down before the password is even checked (owner decision D-72). The
/// ceiling is far above anything this app writes, including a calibrated
/// format 4 profile (minimum 46 MiB, D-70).
pub const MAX_MEMORY_COST_KIB: u32 = 1_048_576;
/// The largest Argon2id time cost a container may declare.
pub const MAX_TIME_COST: u32 = 16;
/// The largest Argon2id parallelism a container may declare.
pub const MAX_PARALLELISM: u32 = 16;

impl KdfParams {
    /// Whether these parameters are within the bounds a reader accepts.
    ///
    /// Zero is refused for every field (Argon2 rejects it anyway, but the
    /// reason should be "invalid container", not an encryption error), and so
    /// is anything above the ceilings.
    pub fn within_bounds(&self) -> bool {
        (1..=MAX_TIME_COST).contains(&self.time_cost)
            && (1..=MAX_PARALLELISM).contains(&self.parallelism)
            && (8 * self.parallelism..=MAX_MEMORY_COST_KIB).contains(&self.memory_cost)
    }
}

/// Derive a 256-bit key from a password.
///
/// The password is not stored or logged. The key is returned in a
/// [`Zeroizing`] wrapper, so its buffer is overwritten when the wrapper is
/// dropped on EVERY path, including an early `?` return (TRD 1.4 section 53).
/// That is a best-effort reduction of the key's lifetime in memory, not a
/// guarantee that no copy ever existed: the optimiser, the OS and swap are
/// outside the program's control (section 53 says not to promise erasure).
pub fn derive_key(
    password: &str,
    salt: &[u8],
    params: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>> {
    let argon_params = Params::new(
        params.memory_cost,
        params.time_cost,
        params.parallelism,
        Some(KEY_LEN),
    )
    .map_err(|_| RedactifyError::EncryptionError)?;

    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);

    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|_| RedactifyError::EncryptionError)?;
    Ok(key)
}

/// SHA-256 of a byte slice, as lowercase hex (TRD section 42).
#[cfg(test)] // housekeeping 2026-11-29: only tests call this
pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// A parsed container header.
#[derive(Debug, Clone)]
pub struct Header {
    pub version: u8,
    pub kdf: KdfParams,
    pub salt: [u8; SALT_LEN],
    pub nonce: [u8; NONCE_LEN],
    pub payload_len: u32,
}

/// Encrypt a payload and return the complete container bytes.
pub fn encrypt(payload: &[u8], password: &str, params: KdfParams) -> Result<Vec<u8>> {
    if password.is_empty() {
        return Err(RedactifyError::EncryptionError);
    }

    // Fresh, cryptographically random salt and nonce for every encryption.
    // Neither is ever derived from the password, the plaintext or a counter
    // (PRD SEC-009, SEC-011). Both come from `rand::thread_rng`, a
    // cryptographically secure generator (ChaCha) seeded from the operating
    // system's entropy source, rather than from a zero-initialised buffer.
    let mut rng = rand::thread_rng();
    let salt: [u8; SALT_LEN] = rng.gen();
    let nonce_bytes: [u8; NONCE_LEN] = rng.gen();

    // Wiped on drop, on every return path below (TRD 1.4 section 53).
    let key = derive_key(password, &salt, params)?;

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key.as_ref()));
    let nonce = Nonce::from_slice(&nonce_bytes);

    // A u32 length field cannot represent a payload above 4 GiB. Silently
    // truncating the stored length would write a container that could never
    // authenticate again, so the caller is refused instead.
    let payload_len = u32::try_from(payload.len()).map_err(|_| RedactifyError::EncryptionError)?;

    let mut header = Vec::with_capacity(64);
    header.extend_from_slice(MAGIC);
    header.push(FORMAT_VERSION);
    header.extend_from_slice(&params.time_cost.to_le_bytes());
    header.extend_from_slice(&params.memory_cost.to_le_bytes());
    header.extend_from_slice(&params.parallelism.to_le_bytes());
    header.extend_from_slice(&salt);
    header.extend_from_slice(&nonce_bytes);
    header.extend_from_slice(&payload_len.to_le_bytes());

    // The header is authenticated as additional data, so editing the salt,
    // nonce or parameters invalidates the tag rather than silently changing
    // what the ciphertext decrypts to.
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: payload,
                aad: &header,
            },
        )
        .map_err(|_| RedactifyError::EncryptionError)?;

    let mut container = header;
    container.extend_from_slice(&ciphertext);
    Ok(container)
}

/// Parse a container header without decrypting.
pub fn parse_header(container: &[u8]) -> Result<Header> {
    let fixed = MAGIC.len() + 1 + 12 + SALT_LEN + NONCE_LEN + 4;
    if container.len() < fixed + TAG_LEN {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    if &container[..MAGIC.len()] != MAGIC {
        return Err(RedactifyError::InvalidRecoveryFile);
    }

    let mut cursor = MAGIC.len();
    let version = container[cursor];
    cursor += 1;
    if version != FORMAT_VERSION {
        return Err(RedactifyError::InvalidRecoveryFile);
    }

    let read_u32 = |offset: usize| -> u32 {
        u32::from_le_bytes([
            container[offset],
            container[offset + 1],
            container[offset + 2],
            container[offset + 3],
        ])
    };

    let kdf = KdfParams {
        time_cost: read_u32(cursor),
        memory_cost: read_u32(cursor + 4),
        parallelism: read_u32(cursor + 8),
    };
    // Unauthenticated input (see MAX_MEMORY_COST_KIB): refused before any key
    // derivation can be asked to allocate it.
    if !kdf.within_bounds() {
        return Err(RedactifyError::InvalidRecoveryFile);
    }
    cursor += 12;

    // The salt and nonce are read out of the container, not chosen here. They
    // are sliced directly rather than copied into a zeroed array, so there is
    // no constant-looking initialiser in this function.
    let salt_slice = &container[cursor..cursor + SALT_LEN];
    cursor += SALT_LEN;

    let nonce_slice = &container[cursor..cursor + NONCE_LEN];
    cursor += NONCE_LEN;

    let payload_len = read_u32(cursor);

    Ok(Header {
        version,
        kdf,
        salt: salt_slice
            .try_into()
            .map_err(|_| RedactifyError::InvalidRecoveryFile)?,
        nonce: nonce_slice
            .try_into()
            .map_err(|_| RedactifyError::InvalidRecoveryFile)?,
        payload_len,
    })
}

/// Authenticate and decrypt a container.
///
/// Every failure path returns an error. There is no branch that yields partial
/// plaintext, which is what makes a wrong password non-disclosing.
///
/// The plaintext holds original values, so it is returned in a [`Zeroizing`]
/// buffer that is overwritten when the caller drops it (TRD 1.4 section 53).
pub fn decrypt(container: &[u8], password: &str) -> Result<Zeroizing<Vec<u8>>> {
    let header = parse_header(container)?;
    // The declared length is attacker-controlled input. A value that exceeds
    // the file's actual size would make this subtraction underflow (panic in
    // debug, wrap in release, then slice out of bounds). Refuse it instead.
    let header_len = container
        .len()
        .checked_sub(header.payload_len as usize + TAG_LEN)
        .ok_or(RedactifyError::InvalidRecoveryFile)?;

    let key = derive_key(password, &header.salt, header.kdf)?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key.as_ref()));
    let nonce = Nonce::from_slice(&header.nonce);

    let result = cipher.decrypt(
        nonce,
        Payload {
            msg: &container[header_len..],
            aad: &container[..header_len],
        },
    );
    drop(key);

    // A tag failure is reported as an authentication failure, which is
    // indistinguishable from a wrong password. Saying which it was would leak
    // information about the file.
    result
        .map(Zeroizing::new)
        .map_err(|_| RedactifyError::AuthenticationFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_succeeds() {
        let payload = b"recovery mapping";
        let container = encrypt(payload, "correct horse", KdfParams::default()).unwrap();
        let plain = decrypt(&container, "correct horse").unwrap();
        assert_eq!(plain.as_slice(), payload.as_slice());
    }

    #[test]
    fn wrong_password_is_rejected_without_plaintext() {
        let container = encrypt(b"secret", "right", KdfParams::default()).unwrap();
        let result = decrypt(&container, "wrong");
        assert!(matches!(result, Err(RedactifyError::AuthenticationFailed)));
    }

    #[test]
    fn nonces_and_salts_are_unique() {
        let mut nonces = std::collections::HashSet::new();
        let mut salts = std::collections::HashSet::new();
        for _ in 0..8 {
            let container = encrypt(b"x", "pw", KdfParams::default()).unwrap();
            let header = parse_header(&container).unwrap();
            assert!(nonces.insert(header.nonce), "nonce reuse");
            assert!(salts.insert(header.salt), "salt reuse");
        }
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let mut container = encrypt(b"payload", "pw", KdfParams::default()).unwrap();
        let last = container.len() - 1;
        container[last] ^= 0xFF;
        assert!(decrypt(&container, "pw").is_err());
    }

    /// WP3: a container that is not a Redactify container at all must be
    /// refused as malformed, never mistaken for an authentication failure on
    /// a file a user may not even own.
    #[test]
    fn garbage_bytes_are_malformed_not_auth_failures() {
        // Wrong magic, right size.
        let mut container = encrypt(b"payload", "pw", KdfParams::default()).unwrap();
        container[0] = b'X';
        assert!(matches!(
            decrypt(&container, "pw"),
            Err(RedactifyError::InvalidRecoveryFile)
        ));
    }

    /// WP3: every truncation of a valid container is refused, and none of
    /// them yields plaintext.
    #[test]
    fn a_truncated_container_is_refused() {
        let container = encrypt(b"payload", "pw", KdfParams::default()).unwrap();
        for cut in 1..container.len() {
            let truncated = &container[..cut];
            let result = decrypt(truncated, "pw");
            assert!(
                result.is_err(),
                "a container cut to {cut} bytes must be refused"
            );
        }
    }

    /// WP3: a declared payload length longer than the file must not be able
    /// to make the slice arithmetic underflow or read out of bounds.
    #[test]
    fn an_invalid_declared_length_is_refused() {
        let mut container = encrypt(b"payload", "pw", KdfParams::default()).unwrap();
        // The payload length is the last 4 bytes of the fixed header. Set it
        // far beyond the file's actual size.
        let len_offset = MAGIC.len() + 1 + 12 + SALT_LEN + NONCE_LEN;
        let declared = (container.len() as u32) * 16 + 4096;
        container[len_offset..len_offset + 4].copy_from_slice(&declared.to_le_bytes());
        let result = decrypt(&container, "pw");
        assert!(
            matches!(result, Err(RedactifyError::InvalidRecoveryFile)),
            "an impossible length must be refused as malformed, got {result:?}"
        );
    }

    /// D-72: a password travels as a plain JSON string, so the IPC contract
    /// with the frontend is unchanged, and `Debug` (which ends up in panics
    /// and error reports) never prints any of it.
    #[test]
    fn a_secret_keeps_the_ipc_shape_and_never_prints() {
        let secret: Secret = serde_json::from_str("\"correct-horse-battery\"").unwrap();
        assert_eq!(secret.expose(), "correct-horse-battery");
        assert_eq!(
            serde_json::to_string(&secret).unwrap(),
            "\"correct-horse-battery\""
        );
        let shown = format!("{secret:?} {:?}", Some(secret.clone()));
        assert!(
            !shown.contains("horse"),
            "Debug leaked the password: {shown}"
        );
    }

    /// D-72: the KDF parameters are read before the header is authenticated,
    /// so a crafted container must not be able to make key derivation allocate
    /// unbounded memory. Every out-of-range field is refused as a malformed
    /// container, and the refusal happens before any derivation (it returns
    /// immediately instead of trying to allocate 4 TiB).
    #[test]
    fn out_of_range_kdf_parameters_are_refused_before_derivation() {
        let base = encrypt(b"payload", "pw", KdfParams::default()).unwrap();
        let kdf_offset = MAGIC.len() + 1;
        // (field index, value): 0 = time, 1 = memory, 2 = parallelism.
        let cases: [(usize, u32); 7] = [
            (1, u32::MAX),
            (1, MAX_MEMORY_COST_KIB + 1),
            (1, 0),
            (0, MAX_TIME_COST + 1),
            (0, 0),
            (2, MAX_PARALLELISM + 1),
            (2, 0),
        ];
        for (field, value) in cases {
            let mut container = base.clone();
            let at = kdf_offset + field * 4;
            container[at..at + 4].copy_from_slice(&value.to_le_bytes());
            let started = std::time::Instant::now();
            let result = decrypt(&container, "pw");
            assert!(
                matches!(result, Err(RedactifyError::InvalidRecoveryFile)),
                "field {field} = {value} must be refused as malformed, got {result:?}"
            );
            assert!(
                started.elapsed() < std::time::Duration::from_secs(2),
                "field {field} = {value} must be refused before key derivation"
            );
        }
        // The parameters this app writes are within bounds.
        assert!(KdfParams::default().within_bounds());
    }

    /// WP3: tampering with the HEADER (AAD) must fail authentication, not
    /// decrypt to plausible-looking plaintext with a wrong KDF.
    #[test]
    fn a_tampered_header_is_rejected() {
        let mut container = encrypt(b"payload", "pw", KdfParams::default()).unwrap();
        // Flip a salt byte: the derived key changes, so authentication fails.
        let salt_offset = MAGIC.len() + 1 + 12;
        container[salt_offset] ^= 0xFF;
        assert!(matches!(
            decrypt(&container, "pw"),
            Err(RedactifyError::AuthenticationFailed)
        ));
    }

    #[test]
    fn empty_password_is_refused() {
        assert!(encrypt(b"x", "", KdfParams::default()).is_err());
    }

    #[test]
    fn sha256_matches_known_vector() {
        // NIST: SHA-256("abc")
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
