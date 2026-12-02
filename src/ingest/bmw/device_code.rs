use crate::{config::Config, ingest::bmw::proof_key::ProofKey};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Serialize, Debug)]
struct DeviceCodeRequestParams<'a> {
    client_id: &'a str,
    response_type: &'static str,
    scope: &'static str,
    code_challenge: &'a str,
    code_challenge_method: &'static str,
}

impl<'a> DeviceCodeRequestParams<'a> {
    fn new(cfg: &'a Config, codes: &'a ProofKey) -> Self {
        DeviceCodeRequestParams {
            client_id: &cfg.client_id,
            response_type: "device_code",
            scope: "authenticate_user openid cardata:streaming:read cardata:api:read",
            code_challenge: &codes.challenge,
            code_challenge_method: "S256",
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
struct DeviceCodeResponseBody {
    pub user_code: String,
    pub device_code: String,
    pub interval: u32,
    pub expires_in: u32,
    pub verification_uri: String,
}

impl DeviceCodeResponseBody {
    fn into_device_code(self, proof_key: ProofKey, now: Timestamp) -> DeviceCode {
        let Self {
            user_code,
            device_code,
            interval,
            expires_in,
            verification_uri,
        } = self;

        DeviceCode {
            user_code,
            device_code,
            interval: Duration::from_secs(interval.into()),
            expires_at: now + Duration::from_secs(expires_in.into()),
            verification_uri,
            proof_key,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceCode {
    pub user_code: String,
    pub device_code: String,

    pub interval: Duration,
    pub expires_at: Timestamp,
    pub verification_uri: String,
    pub proof_key: ProofKey,
}

impl DeviceCode {
    pub async fn request(cfg: &Config, proof_key: ProofKey) -> anyhow::Result<Self> {
        let params = DeviceCodeRequestParams::new(cfg, &proof_key);

        let client = reqwest::Client::new();
        let response_body = client
            .post("https://customer.bmwgroup.com/gcdm/oauth/device/code")
            .header("Accept", "application/json")
            .form(&params)
            .send()
            .await?
            .json::<DeviceCodeResponseBody>()
            .await?;

        Ok(response_body.into_device_code(proof_key, Timestamp::now()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_a_response_boody_and_a_proof_key_into_device_code() -> anyhow::Result<()> {
        let response_body = DeviceCodeResponseBody {
            user_code: "user_code".to_string(),
            device_code: "device_code".to_string(),
            interval: 10,
            expires_in: 300,
            verification_uri: "verification_uri".to_string(),
        };

        let proof_key = ProofKey {
            verifier: "verifier".to_string(),
            challenge: "challenge".to_string(),
        };

        let now: Timestamp = "2026-11-30T12:00:00Z".parse()?;
        let code = response_body.into_device_code(proof_key.clone(), now);

        assert_eq!(code.user_code, "user_code".to_string());
        assert_eq!(code.device_code, "device_code".to_string());
        assert_eq!(code.interval, Duration::from_secs(10));
        assert_eq!(code.expires_at, "2026-11-30T12:05:00Z".parse::<Timestamp>()?);
        assert_eq!(code.verification_uri, "verification_uri".to_string());
        assert_eq!(code.proof_key, proof_key);

        Ok(())
    }
}
