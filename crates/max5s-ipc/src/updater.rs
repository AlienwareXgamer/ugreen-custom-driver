use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

pub fn verify_release_artifact(
    public_key: &[u8; 32],
    manifest_bytes: &[u8],
    signature: &[u8; 64],
    artifact_bytes: &[u8],
    expected_sha256_hex: &str,
    current_version: (u32, u32, u32),
    candidate_version: (u32, u32, u32),
) -> Result<(), String> {
    if candidate_version <= current_version {
        return Err(format!(
            "Version downgrade rejected: candidate {candidate_version:?} <= current {current_version:?}"
        ));
    }

    let vk =
        VerifyingKey::from_bytes(public_key).map_err(|e| format!("Invalid Ed25519 key: {e}"))?;
    let sig = Signature::from_bytes(signature);
    vk.verify(manifest_bytes, &sig)
        .map_err(|e| format!("Ed25519 signature verification failed: {e}"))?;

    let mut hasher = Sha256::new();
    hasher.update(artifact_bytes);
    let digest = hasher.finalize();
    let actual_hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    if !actual_hex.eq_ignore_ascii_case(expected_sha256_hex.trim()) {
        return Err(format!(
            "SHA-256 mismatch: expected {expected_sha256_hex}, got {actual_hex}"
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn updater_accepts_valid_and_rejects_tamper_or_downgrade() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let pk = sk.verifying_key().to_bytes();
        let artifact = b"ugreen-max5s-studio-release-binary";
        let mut hasher = Sha256::new();
        hasher.update(artifact);
        let hex: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let manifest = format!("{hex}  max5s-svc.exe\n");
        let sig = sk.sign(manifest.as_bytes()).to_bytes();

        // Valid
        verify_release_artifact(
            &pk,
            manifest.as_bytes(),
            &sig,
            artifact,
            &hex,
            (3, 0, 0),
            (3, 5, 0),
        )
        .expect("valid signed artifact");

        // Tampered artifact
        assert!(
            verify_release_artifact(
                &pk,
                manifest.as_bytes(),
                &sig,
                b"tampered",
                &hex,
                (3, 0, 0),
                (3, 5, 0)
            )
            .is_err()
        );

        // Wrong signature
        let mut bad_sig = sig;
        bad_sig[0] ^= 0xFF;
        assert!(
            verify_release_artifact(
                &pk,
                manifest.as_bytes(),
                &bad_sig,
                artifact,
                &hex,
                (3, 0, 0),
                (3, 5, 0)
            )
            .is_err()
        );

        // Downgrade
        assert!(
            verify_release_artifact(
                &pk,
                manifest.as_bytes(),
                &sig,
                artifact,
                &hex,
                (3, 5, 0),
                (3, 0, 0)
            )
            .is_err()
        );
    }
}
