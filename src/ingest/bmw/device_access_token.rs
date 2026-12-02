use std::time::Duration;

use crate::config::Config;
use crate::ingest::bmw::device_code::DeviceCode;
use jiff::{SignedDuration, Timestamp};
use reqwest::{Response, StatusCode};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Debug)]
struct DeviceAccessTokenRequestParams<'a> {
    client_id: &'a str,
    device_code: &'a str,
    grant_type: &'static str,
    code_verifier: &'a str,
}

impl<'a> DeviceAccessTokenRequestParams<'a> {
    pub fn new(cfg: &'a Config, device_code: &'a DeviceCode) -> Self {
        DeviceAccessTokenRequestParams {
            client_id: &cfg.client_id,
            device_code: &device_code.device_code,
            grant_type: "urn:ietf:params:oauth:grant-type:device_code",
            code_verifier: &device_code.proof_key.verifier,
        }
    }
}

#[derive(Serialize, Debug)]
struct DeviceAccessTokenRefreshParams<'a> {
    grant_type: &'static str,
    refresh_token: &'a str,
    client_id: &'a str,
}

impl<'a> DeviceAccessTokenRefreshParams<'a> {
    fn new(token: &'a DeviceAccessToken) -> Self {
        DeviceAccessTokenRefreshParams {
            grant_type: "refresh_token",
            refresh_token: &token.refresh_token,
            client_id: &token.client_id,
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
struct DeviceAccessTokenResponseBody {
    access_token: String,
    token_type: String,
    expires_in: u32,
    refresh_token: String,
    id_token: String,
    scope: String,
    gcid: String,
}

impl DeviceAccessTokenResponseBody {
    fn into_token(self, client_id: String, now: Timestamp) -> DeviceAccessToken {
        DeviceAccessToken {
            access_token: self.access_token,
            token_type: self.token_type,
            expires_at: now + Duration::from_secs(self.expires_in.into()),
            refresh_token: self.refresh_token,
            id_token: self.id_token,
            scope: self.scope,
            gcid: self.gcid,
            client_id,
        }
    }
}

pub enum DeviceAccessTokenResult {
    TokenAvailable(DeviceAccessToken),
    SlowDown,
    TokenExpired,
    InvalidClient(String),
    AuthorizationPending,
    AuthorizationDenied,
}

#[derive(Deserialize, Debug)]
struct ErrorResponseBody {
    error: String,
    error_description: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct DeviceAccessToken {
    pub access_token: String,
    pub token_type: String,
    pub expires_at: Timestamp,
    pub refresh_token: String,
    pub id_token: String,
    pub scope: String,
    pub gcid: String,
    pub client_id: String,
}

impl DeviceAccessToken {
    pub async fn request(cfg: &Config, device_code: &DeviceCode) -> anyhow::Result<DeviceAccessTokenResult> {
        let client = reqwest::Client::new();
        let params = DeviceAccessTokenRequestParams::new(cfg, device_code);

        let response_body_raw = client
            .post("https://customer.bmwgroup.com/gcdm/oauth/token")
            .header("Accept", "application/json")
            .form(&params)
            .send()
            .await?;

        handle_response(cfg.client_id.clone(), response_body_raw).await
    }

    pub async fn refresh(&self) -> anyhow::Result<DeviceAccessTokenResult> {
        let params = DeviceAccessTokenRefreshParams::new(self);
        let client = reqwest::Client::new();

        let response_body_raw = client
            .post("https://customer.bmwgroup.com/gcdm/oauth/token")
            .header("Accept", "application/json")
            .form(&params)
            .send()
            .await?;

        handle_response(self.client_id.clone(), response_body_raw).await
    }

    pub async fn refresh_if_needed(&self) -> anyhow::Result<DeviceAccessTokenResult> {
        if self.expires_at < (Timestamp::now() + SignedDuration::from_secs(300)) {
            self.refresh().await
        } else {
            Ok(DeviceAccessTokenResult::TokenAvailable(self.clone()))
        }
    }
}

async fn handle_response(client_id: String, response_body_raw: Response) -> anyhow::Result<DeviceAccessTokenResult> {
    match response_body_raw.status() {
        StatusCode::BAD_REQUEST => {
            // BMW API doc: malformed or polling faster than allowed. API schema is a little
            // vague on the error code for anything but slow_down, so we match on that and
            // fail everyuthing else:

            let error_response = response_body_raw.json::<ErrorResponseBody>().await?;

            if error_response.error == "slow_down" {
                Ok(DeviceAccessTokenResult::SlowDown)
            } else {
                anyhow::bail!(
                    "Error during token refresh: {:?}: {:?}",
                    error_response.error,
                    error_response.error_description
                )
            }
        }
        StatusCode::UNAUTHORIZED => {
            let error_response = response_body_raw.json::<ErrorResponseBody>().await?;

            match error_response.error.as_str() {
                "expired_token" => Ok(DeviceAccessTokenResult::TokenExpired),
                "invalid_client" => Ok(DeviceAccessTokenResult::InvalidClient(error_response.error_description)),
                unexpected => anyhow::bail!(
                    "Unexpected error: 401 - {:?}: {:?}",
                    unexpected,
                    error_response.error_description
                ),
            }
        }
        StatusCode::FORBIDDEN => {
            let error_response = response_body_raw.json::<ErrorResponseBody>().await?;

            match error_response.error.as_str() {
                "authorization_pending" => Ok(DeviceAccessTokenResult::AuthorizationPending),
                "access_denied" => Ok(DeviceAccessTokenResult::AuthorizationDenied),
                unexpected => anyhow::bail!(
                    "Unexpected error: 403 - {:?}: {:?}",
                    unexpected,
                    error_response.error_description
                ),
            }
        }
        StatusCode::OK => {
            let response_body = response_body_raw.json::<DeviceAccessTokenResponseBody>().await?;

            Ok(DeviceAccessTokenResult::TokenAvailable(
                response_body.into_token(client_id, Timestamp::now()),
            ))
        }
        unexpected => anyhow::bail!("Unexpected status code: {:?}", unexpected.as_str()),
    }
}
