//! Release tooling (#549): sign toggle manifests. Used by the release
//! pipeline (and humans cutting a local signed manifest for e2e) — never
//! by the daemon, which only verifies.

use sensei_foundation::toggles::{SignedManifest, ToggleManifest, sign_manifest};

/// Sign unsigned manifest JSON with a hex-encoded ed25519 secret key,
/// returning the signed-manifest JSON. Errors name the failure; nothing
/// is written — the caller owns the output path.
pub fn sign_text(unsigned_json: &str, key_hex: &str, key_id: &str) -> Result<String, String> {
    let manifest: ToggleManifest = serde_json::from_str(unsigned_json)
        .map_err(|e| format!("manifest is not valid JSON: {e}"))?;
    let key_hex = key_hex.trim();
    if key_hex.len() != 64 {
        return Err("key must be 64 hex chars (32 bytes)".to_string());
    }
    let mut bytes = [0u8; 32];
    for (i, chunk) in key_hex.as_bytes().chunks(2).enumerate() {
        let s = std::str::from_utf8(chunk).map_err(|_| "key is not hex".to_string())?;
        bytes[i] = u8::from_str_radix(s, 16).map_err(|_| "key is not hex".to_string())?;
    }
    let sk = ed25519_dalek::SigningKey::from_bytes(&bytes);
    let signed: SignedManifest = sign_manifest(&manifest, &sk, key_id);
    serde_json::to_string_pretty(&signed).map_err(|e| format!("serialize failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNSIGNED: &str = r#"{"release":"v1","modules":{"relay-runs-autonomy":{"state":"on"}}}"#;
    // Ephemeral test secret — generated for these tests, used nowhere else.
    const SECRET: &str = "9d61b19f9d61b19f9d61b19f9d61b19f9d61b19f9d61b19f9d61b19f9d61b19f";

    #[test]
    fn signed_output_verifies_under_the_matching_pubkey() {
        let out = sign_text(UNSIGNED, SECRET, "test-1").unwrap();
        let signed: SignedManifest = serde_json::from_str(&out).unwrap();
        assert_eq!(signed.key_id, "test-1");
        let mut bytes = [0u8; 32];
        for (i, chunk) in SECRET.as_bytes().chunks(2).enumerate() {
            bytes[i] = u8::from_str_radix(std::str::from_utf8(chunk).unwrap(), 16).unwrap();
        }
        let vk = ed25519_dalek::SigningKey::from_bytes(&bytes).verifying_key();
        let back = sensei_foundation::toggles::verify_manifest(&signed, &vk).unwrap();
        assert_eq!(back.modules["relay-runs-autonomy"].state, "on");
    }

    #[test]
    fn bad_inputs_error_loudly() {
        assert!(sign_text("not json", SECRET, "k").is_err());
        assert!(sign_text(UNSIGNED, "short", "k").is_err());
        assert!(sign_text(UNSIGNED, &"zz".repeat(32), "k").is_err());
    }
}
