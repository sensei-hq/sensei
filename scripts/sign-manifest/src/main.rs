//! `sign-manifest` — sign an unsigned toggle manifest (#549).
//!
//! Formerly `sensei release sign-manifest` in the shipped CLI; moved to
//! repo tooling by the #86 CLI audit — signing keys must never be handled
//! by the product binary users run. The daemon only verifies; this tool
//! is for the release pipeline (and humans cutting a local signed
//! manifest for e2e):
//!
//! ```sh
//! cargo run -p sensei-sign-manifest -- \
//!   --key-file <64-hex-secret-key-file> \
//!   --unsigned <unsigned-manifest.json> \
//!   --out <signed-manifest.json> \
//!   --key-id <key-id>
//! ```

use clap::Parser;
use sensei_foundation::toggles::{SignedManifest, ToggleManifest, sign_manifest};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "sign-manifest", about = "Sign an unsigned toggle manifest")]
struct Args {
    /// Path to the file holding the 64-hex-char secret key.
    #[arg(long)]
    key_file: String,
    /// Unsigned manifest JSON (`{release, modules}`). Required unless
    /// `--embedded-v1` is given.
    #[arg(long, required_unless_present = "embedded_v1")]
    unsigned: Option<String>,
    /// Sign the embedded v1 payload (foundation's compiled-in defaults)
    /// instead of a file — what the release pipeline ships (#135), so the
    /// signed states can never drift from the embedded fallback.
    #[arg(long)]
    embedded_v1: bool,
    /// Where to write the signed manifest JSON.
    #[arg(long)]
    out: String,
    /// Key id recorded on the signature.
    #[arg(long)]
    key_id: String,
}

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

fn main() -> ExitCode {
    let args = Args::parse();
    let key = match std::fs::read_to_string(&args.key_file) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("sign-manifest: cannot read key file: {e}");
            return ExitCode::from(2);
        }
    };
    let (manifest, source) = if args.embedded_v1 {
        let embedded = sensei_foundation::toggles::embedded_v1_manifest();
        let json = serde_json::to_string(&embedded).expect("embedded v1 serializes");
        (json, "embedded v1".to_string())
    } else {
        let path = args.unsigned.as_deref().expect("--unsigned required unless --embedded-v1");
        match std::fs::read_to_string(path) {
            Ok(m) => (m, path.to_string()),
            Err(e) => {
                eprintln!("sign-manifest: cannot read manifest: {e}");
                return ExitCode::from(2);
            }
        }
    };
    let signed = match sign_text(&manifest, &key, &args.key_id) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sign-manifest: {e}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = std::fs::write(&args.out, signed) {
        eprintln!("sign-manifest: cannot write output: {e}");
        return ExitCode::from(2);
    }
    println!("signed {} -> {} (key {})", source, args.out, args.key_id);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNSIGNED: &str = r#"{"release":"v1","modules":{"runs-planning":{"state":"on"}}}"#;
    // Ephemeral test secret — generated for these tests, used nowhere else.
    const SECRET: &str = "9d61b19f9d61b19f9d61b19f9d61b19f9d61b19f9d61b19f9d61b19f9d61b19f";

    #[test]
    fn embedded_v1_signs_and_verifies_to_the_embedded_states() {
        let embedded = sensei_foundation::toggles::embedded_v1_manifest();
        let out =
            sign_text(&serde_json::to_string(&embedded).unwrap(), SECRET, "release-v1").unwrap();
        let signed: SignedManifest = serde_json::from_str(&out).unwrap();
        let mut bytes = [0u8; 32];
        for (i, chunk) in SECRET.as_bytes().chunks(2).enumerate() {
            bytes[i] = u8::from_str_radix(std::str::from_utf8(chunk).unwrap(), 16).unwrap();
        }
        let vk = ed25519_dalek::SigningKey::from_bytes(&bytes).verifying_key();
        let back = sensei_foundation::toggles::verify_manifest(&signed, &vk).unwrap();
        assert_eq!(back, &embedded, "signed embedded v1 round-trips exactly");
    }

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
        assert_eq!(back.modules["runs-planning"].state, "on");
    }

    #[test]
    fn bad_inputs_error_loudly() {
        assert!(sign_text("not json", SECRET, "k").is_err());
        assert!(sign_text(UNSIGNED, "short", "k").is_err());
        assert!(sign_text(UNSIGNED, &"zz".repeat(32), "k").is_err());
    }
}
