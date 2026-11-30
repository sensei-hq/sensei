//! Release toggle manifest (#549): which modules a release exposes.
//!
//! The manifest is signed (ed25519) at release time; the daemon and the dojo
//! verify before honoring it. Verification failure fails closed to the last
//! good manifest, loudly — never to an all-open default.

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One module's release state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModuleState {
    /// "on" or "off". Anything else is treated as off by readers.
    pub state: String,
}

/// Which modules a release exposes. `BTreeMap` keeps the serialized key
/// order canonical, so signing is deterministic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ToggleManifest {
    pub release: String,
    pub modules: BTreeMap<String, ModuleState>,
}

/// A manifest plus its detached signature (base64) and the signing key id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignedManifest {
    pub manifest: ToggleManifest,
    pub signature: String,
    pub key_id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToggleError {
    BadSignature,
    BadEncoding(String),
}

impl std::fmt::Display for ToggleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToggleError::BadSignature => write!(f, "toggle manifest signature invalid"),
            ToggleError::BadEncoding(e) => write!(f, "toggle manifest encoding invalid: {e}"),
        }
    }
}

impl std::error::Error for ToggleError {}

fn canonical_bytes(manifest: &ToggleManifest) -> Vec<u8> {
    serde_json::to_vec(manifest).unwrap_or_default()
}

/// Sign a manifest. Used by the release tooling only — never by the daemon.
pub fn sign_manifest(
    manifest: &ToggleManifest,
    key: &SigningKey,
    key_id: &str,
) -> SignedManifest {
    use base64::Engine;
    let sig: Signature = key.sign(&canonical_bytes(manifest));
    SignedManifest {
        manifest: manifest.clone(),
        signature: base64::engine::general_purpose::STANDARD.encode(sig.to_bytes()),
        key_id: key_id.to_string(),
    }
}

/// Verify a signed manifest against the release public key. Returns the
/// manifest on success; any failure (bad base64, bad length, bad
/// signature) is an error the caller must fail closed on.
pub fn verify_manifest<'a>(
    signed: &'a SignedManifest,
    key: &VerifyingKey,
) -> Result<&'a ToggleManifest, ToggleError> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(signed.signature.as_bytes())
        .map_err(|e| ToggleError::BadEncoding(e.to_string()))?;
    let sig = Signature::from_slice(&bytes).map_err(|e| ToggleError::BadEncoding(e.to_string()))?;
    key.verify(&canonical_bytes(&signed.manifest), &sig)
        .map_err(|_| ToggleError::BadSignature)?;
    Ok(&signed.manifest)
}

/// Whether a module is on in a manifest. Unknown modules and unknown
/// states read as off — fail closed.
pub fn module_on(manifest: &ToggleManifest, module: &str) -> bool {
    manifest.modules.get(module).map(|m| m.state == "on").unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ToggleManifest {
        ToggleManifest {
            release: "v1.0.0".to_string(),
            modules: [
                ("relay-crews".to_string(), ModuleState { state: "on".to_string() }),
                ("trackers".to_string(), ModuleState { state: "off".to_string() }),
            ]
            .into_iter()
            .collect(),
        }
    }

    #[test]
    fn sign_then_verify_round_trips() {
        let (sk, vk) = test_keypair();
        let signed = sign_manifest(&sample(), &sk, "test-key-1");
        let back = verify_manifest(&signed, &vk).expect("valid signature verifies");
        assert_eq!(back.modules["relay-crews"].state, "on");
    }

    #[test]
    fn tampered_manifest_fails_verification() {
        let (sk, vk) = test_keypair();
        let mut signed = sign_manifest(&sample(), &sk, "test-key-1");
        signed.manifest.modules.get_mut("trackers").unwrap().state = "on".to_string();
        assert!(verify_manifest(&signed, &vk).is_err());
    }

    #[test]
    fn wrong_key_fails_verification() {
        let (sk, _) = test_keypair();
        let (_, other) = test_keypair();
        let signed = sign_manifest(&sample(), &sk, "test-key-1");
        assert!(verify_manifest(&signed, &other).is_err());
    }

    fn test_keypair() -> (ed25519_dalek::SigningKey, ed25519_dalek::VerifyingKey) {
        static NEXT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
        // Deterministic distinct keys (no RNG): each call mints the next one.
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut bytes = [0u8; 32];
        bytes[0] = n;
        bytes[31] = n.wrapping_mul(7).max(1);
        let sk = ed25519_dalek::SigningKey::from_bytes(&bytes);
        let vk = sk.verifying_key();
        (sk, vk)
    }
}
