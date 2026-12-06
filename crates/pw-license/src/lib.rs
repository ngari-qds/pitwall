//! Licences: who may use Pitwall.
//!
//! A licence is a small signed note: *this BRAIN account may use Pitwall until this date*. You
//! (the owner) hold the private key and issue licences with `pitwall license issue`; the app holds
//! only the public key, compiled in, and checks the licence after every BRAIN sign-in. A licence
//! for one account does nothing for another, and nobody can make one without the private key.
//!
//! The text form is `PITWALL1.<payload>.<signature>`, both parts base64url without padding. The
//! payload is JSON ([`License`]); the signature is Ed25519 over the payload's bytes as sent.
//!
//! What this does not do: stop someone who rebuilds the app from its source or patches the binary.
//! It keeps honest people honest and makes sharing a copy useless on its own.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair as _, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

/// The prefix of every licence's text.
pub const PREFIX: &str = "PITWALL1";

/// What a licence says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct License {
    /// The format version (1).
    pub v: u32,
    /// The BRAIN user id this licence is for (shown in the app before you have a licence).
    pub user: String,
    /// Who it was issued to, for your own records.
    pub name: String,
    /// Unix seconds.
    pub issued: u64,
    /// Unix seconds; `None` never expires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
    /// This licence's own id, so one licence can be revoked without the account's others. Licences
    /// issued before ids existed have none (they can be revoked by account).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LicenseError {
    #[error("this is not a Pitwall licence (it should start with {PREFIX}.)")]
    Malformed,
    #[error("the licence's signature does not match: it was changed, or not issued for this build")]
    BadSignature,
    #[error("this licence is for BRAIN account {licensed}, not this one")]
    WrongAccount { licensed: String },
    #[error("this licence expired")]
    Expired { at: u64 },
    #[error("the public key is not a 32-byte Ed25519 key in base64url")]
    BadPublicKey,
    #[error("the private key is not an Ed25519 key in PKCS#8 base64url")]
    BadPrivateKey,
    #[error("a licence needs a BRAIN user id")]
    NoUser,
    #[error("could not make a key: the system random source failed")]
    Random,
    #[error("this licence was revoked by the owner{}", reason_suffix(.reason))]
    Revoked { reason: String },
    #[error(
        "Pitwall could not check this licence's status with the owner recently; connect to the internet and try again"
    )]
    Unchecked,
}

fn reason_suffix(reason: &str) -> String {
    if reason.trim().is_empty() {
        String::new()
    } else {
        format!(": {}", reason.trim())
    }
}

/// A new key pair: (private key as PKCS#8 base64url, public key base64url). Keep the private key
/// to yourself; build the app with the public key in `PITWALL_LICENSE_PUBKEY`.
pub fn keygen() -> Result<(String, String), LicenseError> {
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| LicenseError::Random)?;
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|_| LicenseError::BadPrivateKey)?;
    Ok((B64.encode(pkcs8.as_ref()), B64.encode(pair.public_key().as_ref())))
}

/// The public key that belongs to a private key (both base64url).
pub fn public_key_of(private: &str) -> Result<String, LicenseError> {
    let pair = pair(private)?;
    Ok(B64.encode(pair.public_key().as_ref()))
}

fn pair(private: &str) -> Result<Ed25519KeyPair, LicenseError> {
    let der = B64
        .decode(private.trim())
        .map_err(|_| LicenseError::BadPrivateKey)?;
    Ed25519KeyPair::from_pkcs8(&der).map_err(|_| LicenseError::BadPrivateKey)
}

/// Signs a licence with your private key and returns its text.
pub fn issue(private: &str, license: &License) -> Result<String, LicenseError> {
    if license.user.trim().is_empty() {
        return Err(LicenseError::NoUser);
    }
    let pair = pair(private)?;
    let payload = serde_json::to_vec(license).map_err(|_| LicenseError::Malformed)?;
    let sig = pair.sign(&payload);
    Ok(format!(
        "{PREFIX}.{}.{}",
        B64.encode(&payload),
        B64.encode(sig.as_ref())
    ))
}

/// Decodes a public key (base64url, 32 bytes).
pub fn public_key(text: &str) -> Result<[u8; 32], LicenseError> {
    let bytes = B64.decode(text.trim()).map_err(|_| LicenseError::BadPublicKey)?;
    bytes.try_into().map_err(|_| LicenseError::BadPublicKey)
}

/// Checks the signature and returns what the licence says, without checking account or date.
/// Whitespace and line breaks inside the text are ignored, so a licence pasted from an email works.
pub fn read(public: &[u8; 32], text: &str) -> Result<License, LicenseError> {
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let mut parts = compact.split('.');
    let (Some(PREFIX), Some(payload), Some(sig), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(LicenseError::Malformed);
    };
    let payload = B64.decode(payload).map_err(|_| LicenseError::Malformed)?;
    let sig = B64.decode(sig).map_err(|_| LicenseError::Malformed)?;
    UnparsedPublicKey::new(&ED25519, public)
        .verify(&payload, &sig)
        .map_err(|_| LicenseError::BadSignature)?;
    let license: License = serde_json::from_slice(&payload).map_err(|_| LicenseError::Malformed)?;
    if license.v != 1 {
        return Err(LicenseError::Malformed);
    }
    Ok(license)
}

/// The full check: signed by `public`, for `user` (BRAIN user ids compare case-insensitively),
/// and not expired at `now` (unix seconds).
pub fn verify(public: &[u8; 32], text: &str, user: &str, now: u64) -> Result<License, LicenseError> {
    let license = read(public, text)?;
    if !license.user.trim().eq_ignore_ascii_case(user.trim()) {
        return Err(LicenseError::WrongAccount {
            licensed: license.user,
        });
    }
    if let Some(at) = license.expires
        && now >= at
    {
        return Err(LicenseError::Expired { at });
    }
    Ok(license)
}

// ── Control: revocations the owner publishes ───────────────────────────────────────────────────

/// The prefix of the owner's signed control document.
pub const CONTROL_PREFIX: &str = "PWCTL1";

/// One revocation: a licence by its id, or an account (every licence it was issued up to `at`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revoked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default)]
    pub reason: String,
    /// Unix seconds.
    pub at: u64,
}

/// What the owner publishes for every copy to read: the revocations, signed with the licence key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Control {
    pub v: u32,
    /// Unix seconds; a copy never goes back to an older document than one it has seen.
    pub issued: u64,
    #[serde(default)]
    pub revoked: Vec<Revoked>,
}

impl Control {
    /// The revocation that applies to `license`, if any. An account revocation covers the licences
    /// issued to it up to the revocation, so a licence issued afterwards works again.
    pub fn revocation_of(&self, license: &License) -> Option<&Revoked> {
        self.revoked.iter().find(|r| {
            let by_id = matches!((&r.license, &license.id), (Some(a), Some(b)) if a == b);
            let by_user = r.user.as_deref().is_some_and(|u| {
                u.trim().eq_ignore_ascii_case(license.user.trim()) && license.issued <= r.at
            });
            by_id || by_user
        })
    }
}

fn control_message(payload: &[u8]) -> Vec<u8> {
    // The prefix is signed too, so a licence's signature can never pass as a control document's.
    let mut m = format!("{CONTROL_PREFIX}.").into_bytes();
    m.extend_from_slice(payload);
    m
}

/// Signs a control document with your private key and returns its text.
pub fn sign_control(private: &str, control: &Control) -> Result<String, LicenseError> {
    let pair = pair(private)?;
    let payload = serde_json::to_vec(control).map_err(|_| LicenseError::Malformed)?;
    let sig = pair.sign(&control_message(&payload));
    Ok(format!(
        "{CONTROL_PREFIX}.{}.{}",
        B64.encode(&payload),
        B64.encode(sig.as_ref())
    ))
}

/// Checks a control document's signature and returns it.
pub fn read_control(public: &[u8; 32], text: &str) -> Result<Control, LicenseError> {
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let mut parts = compact.split('.');
    let (Some(CONTROL_PREFIX), Some(payload), Some(sig), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(LicenseError::Malformed);
    };
    let payload = B64.decode(payload).map_err(|_| LicenseError::Malformed)?;
    let sig = B64.decode(sig).map_err(|_| LicenseError::Malformed)?;
    UnparsedPublicKey::new(&ED25519, public)
        .verify(&control_message(&payload), &sig)
        .map_err(|_| LicenseError::BadSignature)?;
    let control: Control = serde_json::from_slice(&payload).map_err(|_| LicenseError::Malformed)?;
    if control.v != 1 {
        return Err(LicenseError::Malformed);
    }
    Ok(control)
}

/// A fresh random licence id (16 hex characters).
pub fn new_id() -> Result<String, LicenseError> {
    use ring::rand::SecureRandom as _;
    let mut b = [0u8; 8];
    ring::rand::SystemRandom::new()
        .fill(&mut b)
        .map_err(|_| LicenseError::Random)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn lic(user: &str, expires: Option<u64>) -> License {
        License {
            v: 1,
            user: user.into(),
            name: "Jane".into(),
            issued: 1_000,
            expires,
            id: Some("L1".into()),
        }
    }

    #[test]
    fn issued_licences_verify_for_their_account_only() {
        let (private, public) = keygen().unwrap();
        assert_eq!(public_key_of(&private).unwrap(), public);
        let key = public_key(&public).unwrap();
        let text = issue(&private, &lic("AB12345", Some(10_000))).unwrap();
        assert!(text.starts_with("PITWALL1."));
        assert_eq!(verify(&key, &text, "ab12345", 5_000).unwrap().name, "Jane");
        assert_eq!(
            verify(&key, &text, "ZZ00000", 5_000),
            Err(LicenseError::WrongAccount {
                licensed: "AB12345".into()
            })
        );
        assert_eq!(
            verify(&key, &text, "AB12345", 10_000),
            Err(LicenseError::Expired { at: 10_000 })
        );
        // Pasted with line breaks and spaces.
        let wrapped = format!("  {}\n{}  ", &text[..20], &text[20..]);
        assert!(verify(&key, &wrapped, "AB12345", 5_000).is_ok());
        // Never expires.
        let forever = issue(&private, &lic("AB12345", None)).unwrap();
        assert!(verify(&key, &forever, "AB12345", u64::MAX - 1).is_ok());
    }

    #[test]
    fn tampering_and_other_keys_are_refused() {
        let (private, _) = keygen().unwrap();
        let (_, other) = keygen().unwrap();
        let text = issue(&private, &lic("AB12345", Some(10_000))).unwrap();
        assert_eq!(
            read(&public_key(&other).unwrap(), &text),
            Err(LicenseError::BadSignature)
        );

        // Swap in a payload for another account, keeping the old signature.
        let key = public_key(&public_key_of(&private).unwrap()).unwrap();
        let forged_payload = B64.encode(serde_json::to_vec(&lic("ZZ00000", None)).unwrap());
        let sig = text.rsplit('.').next().unwrap();
        let forged = format!("{PREFIX}.{forged_payload}.{sig}");
        assert_eq!(read(&key, &forged), Err(LicenseError::BadSignature));

        assert_eq!(read(&key, "hello"), Err(LicenseError::Malformed));
        assert_eq!(read(&key, "PITWALL1.a.b.c"), Err(LicenseError::Malformed));
        assert_eq!(public_key("short"), Err(LicenseError::BadPublicKey));
        assert_eq!(issue("nope", &lic("A", None)), Err(LicenseError::BadPrivateKey));
        assert_eq!(issue(&private, &lic(" ", None)), Err(LicenseError::NoUser));
    }

    #[test]
    fn control_documents_revoke_by_licence_or_account() {
        let (private, public) = keygen().unwrap();
        let key = public_key(&public).unwrap();
        let control = Control {
            v: 1,
            issued: 50,
            revoked: vec![
                Revoked {
                    license: Some("L9".into()),
                    user: None,
                    reason: "shared".into(),
                    at: 40,
                },
                Revoked {
                    license: None,
                    user: Some("cd777".into()),
                    reason: String::new(),
                    at: 2_000,
                },
            ],
        };
        let text = sign_control(&private, &control).unwrap();
        let back = read_control(&key, &text).unwrap();
        assert_eq!(back, control);
        let mut l = lic("AB12345", None);
        assert!(back.revocation_of(&l).is_none());
        l.id = Some("L9".into());
        assert_eq!(back.revocation_of(&l).unwrap().reason, "shared");
        // By account: licences issued up to the revocation, not one issued after it.
        let mut c = lic("CD777", None);
        c.id = None;
        assert!(back.revocation_of(&c).is_some());
        c.issued = 3_000;
        assert!(back.revocation_of(&c).is_none());
        // A licence's text is never a control document, nor the other way round, nor another key's.
        let licence = issue(&private, &lic("AB12345", None)).unwrap();
        let as_control = licence.replacen(PREFIX, CONTROL_PREFIX, 1);
        assert_eq!(read_control(&key, &as_control), Err(LicenseError::BadSignature));
        let (stranger, _) = keygen().unwrap();
        let forged = sign_control(&stranger, &control).unwrap();
        assert_eq!(read_control(&key, &forged), Err(LicenseError::BadSignature));
        assert_eq!(new_id().unwrap().len(), 16);
    }
}
