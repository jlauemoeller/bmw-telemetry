use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::Digest;
use sha2::Sha256;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ProofKey {
    pub verifier: String,
    pub challenge: String,
}

impl ProofKey {
    pub fn new() -> Self {
        let (verifier, challenge) = Self::pkce_pair();

        ProofKey { verifier, challenge }
    }

    fn pkce_pair() -> (String, String) {
        let mut bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut bytes);
        Self::build_verifier_and_challenge(&bytes)
    }

    fn build_verifier_and_challenge(bytes: &[u8; 32]) -> (String, String) {
        let verifier = URL_SAFE_NO_PAD.encode(bytes);
        let challenge = Self::challenge_for(&verifier);
        (verifier, challenge)
    }

    fn challenge_for(verifier: &String) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_matching_verifier_and_challenge() {
        // RFC 7636 Appendix B
        let bytes: [u8; 32] = [
            116, 24, 223, 180, 151, 153, 224, 37, 79, 250, 96, 125, 216, 173, 187, 186, 22, 212, 37, 77, 105, 214, 191,
            240, 91, 88, 5, 88, 83, 132, 141, 121,
        ];

        let (verifier, challenge) = ProofKey::build_verifier_and_challenge(&bytes);
        assert_eq!("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk", verifier);
        assert_eq!("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM", challenge);
    }
}
