use std::time::Duration;

use jiff::Timestamp;

use crate::config::Config;
use crate::ingest::bmw::device_access_token::{DeviceAccessToken, DeviceAccessTokenResult};
use crate::ingest::bmw::device_code::DeviceCode;
use crate::ingest::bmw::proof_key::ProofKey;
use crate::storage::{load_from_file_as_json, save_to_file_as_json};

pub async fn authenticate(cfg: &Config) -> anyhow::Result<DeviceAccessToken> {
    let mut state = State::Start;

    loop {
        state = match state {
            State::Invalid(msg) => {
                anyhow::bail!(msg);
            }
            State::Authorized(token) => {
                return Ok(token);
            }
            State::AuthorizationDenied => {
                anyhow::bail!("Device authentication denied by user");
            }
            other => {
                let outcome = state_action(cfg, &other).await;
                let Transition { next, wait } = next_state(other, outcome);
                tokio::time::sleep(wait).await;
                next
            }
        };
    }
}

const DEVICE_ACCESS_TOKEN_FILENAME: &str = "token.json";

#[derive(Debug, Clone, PartialEq)]
enum State {
    Start,
    TokenAvailable(DeviceAccessToken),
    TokenMissing,
    DeviceAuthenticationReady(DeviceCode),
    DeviceAuthenticationPending(DeviceCode),
    Authorized(DeviceAccessToken),
    AuthorizationDenied,
    Invalid(String),
}

#[derive(Debug, Clone)]
enum Outcome {
    DeviceCodeObtained(DeviceCode),
    DeviceCodeExpired,
    TokenLoaded(Option<DeviceAccessToken>),
    TokenRefreshed(DeviceAccessToken),
    TokenObtained(DeviceAccessToken),
    DeviceAuthenticationNeedAnnounced(DeviceCode),
    SlowDown,
    TokenExpired,
    AuthorizationDenied,
    AuthorizationPending,
    InvalidClient(String),
}

struct Transition {
    next: State,
    wait: Duration,
}

impl Transition {
    fn to(next: State) -> Self {
        Self {
            next,
            wait: Duration::ZERO,
        }
    }

    fn after(wait: Duration, next: State) -> Self {
        Self { next, wait }
    }
}

const SLOW_DOWN: Duration = Duration::from_secs(5);

fn next_state(from_state: State, with_outcome: anyhow::Result<Outcome>) -> Transition {
    match (from_state, with_outcome) {
        (State::Start, Ok(Outcome::TokenLoaded(Some(existing)))) => Transition::to(State::TokenAvailable(existing)),

        (State::Start, Ok(Outcome::TokenLoaded(None)) | Err(_)) => Transition::to(State::TokenMissing),

        (State::TokenAvailable(_), Ok(Outcome::TokenRefreshed(token))) => Transition::to(State::Authorized(token)),

        (State::TokenAvailable(_), Err(_)) => Transition::to(State::TokenMissing),

        (State::TokenAvailable(token), Ok(Outcome::SlowDown)) => {
            Transition::after(SLOW_DOWN, State::TokenAvailable(token))
        }

        (State::TokenAvailable(_), Ok(Outcome::InvalidClient(message))) => Transition::to(State::Invalid(message)),

        (State::TokenMissing, Ok(Outcome::DeviceCodeObtained(code))) => {
            Transition::to(State::DeviceAuthenticationReady(code))
        }

        (State::DeviceAuthenticationReady(_), Ok(Outcome::DeviceAuthenticationNeedAnnounced(code))) => {
            Transition::after(code.interval, State::DeviceAuthenticationPending(code))
        }

        (State::DeviceAuthenticationPending(_), Ok(Outcome::TokenObtained(token))) => {
            Transition::to(State::TokenAvailable(token))
        }

        (State::DeviceAuthenticationPending(_), Ok(Outcome::DeviceCodeExpired)) => Transition::to(State::TokenMissing),

        (State::DeviceAuthenticationPending(code), Err(_)) => {
            Transition::after(code.interval, State::DeviceAuthenticationPending(code))
        }

        (State::DeviceAuthenticationPending(code), Ok(Outcome::AuthorizationPending)) => {
            Transition::after(code.interval, State::DeviceAuthenticationPending(code))
        }

        (State::DeviceAuthenticationPending(_), Ok(Outcome::InvalidClient(message))) => {
            Transition::to(State::Invalid(message))
        }

        // RFC 8628: on slow_down, the interval should be increase by 5 seconds for later polls
        (State::DeviceAuthenticationPending(mut code), Ok(Outcome::SlowDown)) => {
            code.interval += SLOW_DOWN;
            Transition::after(code.interval, State::DeviceAuthenticationPending(code))
        }

        (_, Ok(Outcome::TokenExpired)) => Transition::to(State::TokenMissing),

        (_, Ok(Outcome::AuthorizationDenied)) => Transition::to(State::AuthorizationDenied),

        (state, outcome) => Transition::to(State::Invalid(format!(
            "Invalid authorization state: {state:?}, {outcome:?}"
        ))),
    }
}

async fn state_action(cfg: &Config, state: &State) -> anyhow::Result<Outcome> {
    match state {
        State::Start => load_from_file_as_json(DEVICE_ACCESS_TOKEN_FILENAME).map(Outcome::TokenLoaded),

        State::TokenAvailable(token) => match token.refresh_if_needed().await? {
            DeviceAccessTokenResult::TokenAvailable(refreshed) => {
                let _ignored_best_effort = save_to_file_as_json(&refreshed, DEVICE_ACCESS_TOKEN_FILENAME);
                Ok(Outcome::TokenRefreshed(refreshed))
            }
            DeviceAccessTokenResult::SlowDown => Ok(Outcome::SlowDown),
            DeviceAccessTokenResult::TokenExpired => Ok(Outcome::TokenExpired),
            DeviceAccessTokenResult::AuthorizationDenied => Ok(Outcome::AuthorizationDenied),
            DeviceAccessTokenResult::AuthorizationPending => Ok(Outcome::AuthorizationPending),
            DeviceAccessTokenResult::InvalidClient(message) => Ok(Outcome::InvalidClient(message)),
        },

        State::TokenMissing => DeviceCode::request(cfg, ProofKey::new())
            .await
            .map(Outcome::DeviceCodeObtained),

        State::DeviceAuthenticationReady(code) => {
            println!("You need to renew your device authentication for the CarData API.");
            println!("Go to {}", code.verification_uri);
            println!("and enter user code {} before {:?}.", code.user_code, code.expires_at);

            Ok(Outcome::DeviceAuthenticationNeedAnnounced(code.clone()))
        }

        State::DeviceAuthenticationPending(code) => {
            if Timestamp::now() > code.expires_at {
                Ok(Outcome::DeviceCodeExpired)
            } else {
                match DeviceAccessToken::request(cfg, code).await? {
                    DeviceAccessTokenResult::TokenAvailable(token) => Ok(Outcome::TokenObtained(token)),
                    DeviceAccessTokenResult::SlowDown => Ok(Outcome::SlowDown),
                    DeviceAccessTokenResult::TokenExpired => Ok(Outcome::TokenExpired),
                    DeviceAccessTokenResult::AuthorizationDenied => Ok(Outcome::AuthorizationDenied),
                    DeviceAccessTokenResult::AuthorizationPending => Ok(Outcome::AuthorizationPending),
                    DeviceAccessTokenResult::InvalidClient(message) => Ok(Outcome::InvalidClient(message)),
                }
            }
        }

        State::Authorized(_) | State::Invalid(_) | State::AuthorizationDenied => {
            unreachable!("action() should never be called with a terminal state")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod next_state {
        use super::*;

        fn device_code() -> DeviceCode {
            DeviceCode {
                user_code: "user_code".to_string(),
                device_code: "device_code".to_string(),
                interval: Duration::from_secs(5),
                expires_at: Timestamp::now(),
                verification_uri: "verification_uri".to_string(),
                proof_key: ProofKey::new(),
            }
        }

        #[test]
        fn slow_down_while_waiting_for_device_auth_extends_interval_according_to_rfc_8628() {
            let code = device_code();
            let state = State::DeviceAuthenticationPending(code.clone());
            let outcome = Ok(Outcome::SlowDown);

            let transition = next_state(state, outcome);

            assert_eq!(transition.wait, Duration::from_secs(10));
            assert_eq!(
                transition.next,
                State::DeviceAuthenticationPending(DeviceCode {
                    interval: Duration::from_secs(10),
                    ..code
                })
            );
        }

        #[test]
        fn waits_one_interval_between_retries_when_authentication_is_pending() {
            let code = device_code();
            let state = State::DeviceAuthenticationPending(code.clone());
            let outcome = Ok(Outcome::AuthorizationPending);

            let transition = next_state(state, outcome);

            assert_eq!(transition.wait, Duration::from_secs(5));
            assert_eq!(transition.next, State::DeviceAuthenticationPending(code));
        }

        #[test]
        fn waits_one_interval_on_err_when_authentication_is_pending() {
            let code = device_code();
            let state = State::DeviceAuthenticationPending(code.clone());
            let outcome = Err(anyhow::anyhow!("some error"));

            let transition = next_state(state, outcome);

            assert_eq!(transition.wait, code.interval);
            assert_eq!(transition.next, State::DeviceAuthenticationPending(code));
        }

        #[test]
        fn waits_standard_interval_after_slow_down_when_token_available() {
            let token = DeviceAccessToken {
                access_token: "access_token".to_string(),
                token_type: "token_type".to_string(),
                expires_at: Timestamp::now(),
                refresh_token: "refresh_token".to_string(),
                id_token: "id_token".to_string(),
                scope: "scope".to_string(),
                gcid: "gcid".to_string(),
                client_id: "client_id".to_string(),
            };
            let state = State::TokenAvailable(token.clone());
            let outcome = Ok(Outcome::SlowDown);

            let transition = next_state(state, outcome);

            assert_eq!(transition.wait, SLOW_DOWN);
            assert_eq!(transition.next, State::TokenAvailable(token));
        }
    }
}
