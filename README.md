# Streaming Events from BMW's CarData API

This repo contains a proof-of-concept CLI application that connects to and streams
events from BMW's CarData API. Via this API you can receive notifications whenever
your car's telemetry data changes (e.g. a window is opened, the state-of-charge changes,
the doors are unlocked etc.)

You can see all available events at BMW's
[Telematic Catalogue](https://www.bmw.dk/da-dk/mybmw/public/cardata-telematic-catalogue).
Not all events are available for all models, so some degree of trial and error / discovery is
needed. Whenever an event occurs (e.g. doors unlocked), the CarData API streams
"last known state" events for _all_ event types enabled for the VIN. In other words;
unlocking the doors will also send you events about e.g. current state-of-charge. Each MQTT
message carries exactly one data point, so a single event in the car results in a burst of
messages.

Use the `--capture` option to have the event data points written to disk so you can see
the format and understand how to add new event enum variants.

Events are sent over an MQTT stream and the app uses [Tokio](https://tokio.rs) and
[rumqttc](https://crates.io/crates/rumqttc) to receive the events and handle token refresh.

The API authentication process is modelled by a state machine which handles token
refresh, PKCE-based device authorization flow, and token requests (see
[Authentication flow](#authentication-flow) below).

## Setting up a local dev environment

### 1. Install Rust

Install Rust via [rustup](https://rustup.rs) and use the stable toolchain. The crate uses
the 2024 edition, which requires Rust 1.85 or newer.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup update stable
rustup component add rustfmt clippy
```

### 2. Create a CarData client in the BMW portal

The app needs a CarData **client ID** and a car that has streaming enabled. Both are set
up in the BMW CarData section of the MyBMW customer portal (see BMW's
[CarData documentation](https://bmw-cardata.bmwgroup.com/customer/public/api-documentation/Id-Introduction)).

- Create a CarData client and note its client ID. The app requests the scopes
  `authenticate_user openid cardata:streaming:read cardata:api:read`, so the client must
  have access to both the CarData API and CarData Streaming.
- Configure the data stream for your car (select which data points to stream). **If no
  data points are enabled, the connection succeeds but no messages ever arrive.**
- Note your car's VIN; you pass it on the command line.

### 3. Configure the environment

The client ID is read from the `BMW_CLIENT_ID` environment variable. The app loads a
`.env` file from the current directory on startup (via
[dotenvy](https://crates.io/crates/dotenvy)), so the simplest option is:

```sh
echo 'BMW_CLIENT_ID=<your-client-id>' > .env
```

`.env` is gitignored.

### 4. Build, test, and format

```sh
cargo build                  # compile
cargo test                   # run unit tests
cargo fmt                    # format, using rustfmt.toml (max_width = 120)
cargo clippy                 # lint
```

### 5. Authorize the app and start streaming

```sh
cargo run -- --vin <YOUR_VIN> --verbose stream
```

On the first run, the app has no token, so it requests a device code. It prints a URL, a
user code, and the time the code expires, then waits. Open the URL, enter the code, and
approve access. The app notices the approval within a few seconds, saves the token, and
starts streaming. You don't need to restart it. From then on the token is refreshed
automatically. See [Authentication flow](#authentication-flow) for the details.

## Command line options

```text
Usage: bmw-telemetry [OPTIONS] --vin <VIN> [COMMAND]

Commands:
  stream  Stream data from the CarData API
  help    Print this message or the help of the given subcommand(s)

Options:
  -c, --capture    Write received events to JSON files in the current working directory
  -v, --verbose    Print additional tracing messages
      --vin <VIN>  The VIN number of the connected car
  -h, --help       Print help
  -V, --version    Print version
```

| Option / command  | Description                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `stream`          | Authenticates (see below), connects to the MQTT broker, and prints every received event to stdout. It reconnects automatically when the connection drops or the token expires. Without a command, the app prints `No command, exiting` and exits.                                                                                                                                                                                                                |
| `--vin <VIN>`     | **Required.** The VIN of the car to stream. Used for the MQTT topic `<gcid>/<vin>`.                                                                                                                                                                                                                                                                                                                                                                              |
| `-v`, `--verbose` | Prints progress messages (`Authenticating...`, `Subscribing...`, `Waiting for events...`, and the reconnect back-off).                                                                                                                                                                                                                                                                                                                                           |
| `-c`, `--capture` | For every received message, writes the data point to `<data-point-name>.json` in the current directory, with the dots in the name replaced by dashes (e.g. `vehicle-drivetrain-lastRemainingRange.json`). The file contains the data point's `timestamp`, `value`, and `unit`. Files are overwritten by the next message for the same data point. Use this to find the shape of a data point before you add a new `Signal` variant in `src/ingest/bmw/event.rs`. |

Gotchas:

- **`--vin` and `--capture` must come before the command.** `bmw-telemetry --vin X stream`
  works, but `bmw-telemetry stream --vin X` fails with `unexpected argument '--vin' found`.
  Only `--verbose` is global, so it can go either before or after `stream`.

### Files in the working directory

The app reads and writes these files in the current directory:

| File                     | Contents                                                                                           |
| ------------------------ | -------------------------------------------------------------------------------------------------- |
| `.env`                   | `BMW_CLIENT_ID=...` (you create this)                                                              |
| `token.json`             | The current access, refresh, and ID tokens, their expiry, and your GCID. **Treat it as a secret.** |
| `<data-point-name>.json` | Captured data points (only with `--capture`)                                                       |

`token.json` is gitignored. Delete it to force a new device authorization.

## Authentication flow

CarData uses OAuth 2.0 with the **device authorization grant** and **PKCE**. For each
device code request, the app generates a new random code verifier and sends its SHA-256
hash (the challenge). Later, it proves it is the same client by sending the verifier
itself when it requests the token. The verifier and the device code are kept in memory
only; the only thing written to disk is the final token.

The flow is implemented in `src/ingest/bmw/authentication.rs`. It's a state machine with
three parts:

- `state_action()` performs the I/O for the current state (files and HTTP calls) and
  returns an `Outcome`.
- `next_state()` decides what happens next. It returns a `Transition`: the next state,
  plus how long to wait before acting on it.
- The loop in `authenticate()` drives the machine. It's the only place that sleeps.

`next_state()` describes waits but never performs them. That keeps all the decisions in
one function that's easy to test, and all the waiting in one place. The tests call
`next_state()` directly with a state and an outcome (or a simulated error), so they need
no network and never wait.

The diagram mirrors the `State` enum and the transitions in `next_state()`:

```mermaid
stateDiagram-v2
    [*] --> Start

    Start --> TokenAvailable : token.json loaded
    Start --> TokenMissing : no token.json, or unreadable

    TokenAvailable --> Authorized : still valid, or refreshed, and saved to token.json
    TokenAvailable --> TokenAvailable : slow_down, retry after 5 s
    TokenAvailable --> TokenMissing : expired_token, or any other refresh error
    TokenAvailable --> AuthorizationDenied : access_denied
    TokenAvailable --> Invalid : invalid_client

    TokenMissing --> DeviceAuthenticationReady : new PKCE pair, device code obtained
    TokenMissing --> Invalid : device code request failed

    DeviceAuthenticationReady --> DeviceAuthenticationPending : URL and user code printed, wait one interval

    DeviceAuthenticationPending --> DeviceAuthenticationPending : not approved yet, slow_down, or other error, wait one interval
    DeviceAuthenticationPending --> TokenAvailable : approved, token obtained
    DeviceAuthenticationPending --> TokenMissing : device code expired, or expired_token
    DeviceAuthenticationPending --> AuthorizationDenied : access_denied
    DeviceAuthenticationPending --> Invalid : invalid_client

    Authorized --> [*] : return token and start streaming
    AuthorizationDenied --> [*] : exit with error
    Invalid --> [*] : exit with error
```

| State                         | Action                                                                                                                                | HTTP call                                                                                                         |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| `Start`                       | Load `token.json`                                                                                                                     | none                                                                                                              |
| `TokenAvailable`              | Refresh the token if it expires within 5 minutes, then save it to `token.json`                                                        | `POST https://customer.bmwgroup.com/gcdm/oauth/token` (`grant_type=refresh_token`), only if a refresh is needed   |
| `TokenMissing`                | Generate a new PKCE pair and request a device code, sending the challenge                                                             | `POST https://customer.bmwgroup.com/gcdm/oauth/device/code`                                                       |
| `DeviceAuthenticationReady`   | Print the verification URL, the user code, and when the code expires                                                                  | none                                                                                                              |
| `DeviceAuthenticationPending` | If the code has expired, give up on it. Otherwise ask for a token, sending the device code and the PKCE verifier                      | `POST https://customer.bmwgroup.com/gcdm/oauth/token` (`grant_type=urn:ietf:params:oauth:grant-type:device_code`) |
| `Authorized`                  | Terminal: `authenticate()` returns the token                                                                                          | none                                                                                                              |
| `AuthorizationDenied`         | Terminal: `authenticate()` returns an error                                                                                           | none                                                                                                              |
| `Invalid`                     | Terminal: `authenticate()` returns an error with BMW's message (`invalid_client`), or one describing the unexpected state and outcome | none                                                                                                              |

`interval` comes from the device code response. It's the number of seconds BMW wants
between polls.

### Token endpoint responses

Both token calls (refresh and device code exchange) share `handle_response()` in
`src/ingest/bmw/device_access_token.rs`. It turns the HTTP response into a
`DeviceAccessTokenResult`. The state machine then reacts to each result depending on
which state made the call:

| Response                                                                  | Result                 | While refreshing (`TokenAvailable`)                     | While waiting for approval (`DeviceAuthenticationPending`) |
| ------------------------------------------------------------------------- | ---------------------- | ------------------------------------------------------- | ---------------------------------------------------------- |
| `200 OK`                                                                  | `TokenAvailable`       | Save the token, then `Authorized`                       | Go to `TokenAvailable`, which saves it                     |
| `400` `slow_down`                                                         | `SlowDown`             | Wait 5 seconds, then refresh again                      | Add 5 seconds to `interval`, wait, then poll again         |
| `403` `authorization_pending`                                             | `AuthorizationPending` | `Invalid`, exit with an error (not expected on refresh) | Wait `interval`, then poll again                           |
| `401` `expired_token`                                                     | `TokenExpired`         | Start a new device authorization                        | Request a new device code                                  |
| `403` `access_denied`                                                     | `AuthorizationDenied`  | Exit with an error                                      | Exit with an error                                         |
| `401` `invalid_client`                                                    | `InvalidClient`        | Start a new device authorization                        | `Invalid`, exit with an error                              |
| Anything else (other errors, other status codes, network or parse errors) | error                  | Start a new device authorization                        | Wait `interval`, then poll again                           |

Things worth knowing:

- **A new token goes through `TokenAvailable`.** After the device code is approved,
  the new token isn't returned directly. It goes to `TokenAvailable`, which saves it to
  `token.json`. A brand-new token doesn't need refreshing, so no extra HTTP call is made.
- **`slow_down` makes polling slower for good.** As RFC 8628 requires, each `slow_down`
  while waiting for approval adds 5 seconds to `interval`. The longer interval applies to
  every later poll for that device code.
- **An expired code is replaced.** The device code is given up when its `expires_at` has
  passed, or when the token endpoint answers `expired_token`. The app then requests a new
  device code and prints new instructions.
- **A failed refresh usually means a new device authorization.** Apart from `slow_down`,
  `authorization_pending`, and `access_denied`, every refresh failure goes to
  `TokenMissing`. That includes `invalid_grant` (OAuth's usual answer when a refresh token
  is no longer valid), and also network errors.
- **The device code request has no fine-grained error handling.** If it fails for any
  reason, the state machine goes to `Invalid` and the app exits.
- **`invalid_client` stops the app while waiting for approval.** Polling again can't fix a
  rejected client ID, so the app exits with BMW's error message. Other errors, such as
  network errors, are still retried.
- **`AuthorizationDenied` and `Invalid` end the app.** `stream()` returns the error from
  `authenticate()` and doesn't retry.

### After authentication: streaming

Once `authenticate()` returns a token, the `stream` command:

1. Connects to `customer.streaming-cardata.bmwgroup.com:9000` over MQTT with TLS. The
   username is the token's `gcid` and the password is its `id_token`. Keep-alive is set to
   30 seconds, because the broker drops connections that are idle for about 60 seconds.
2. Subscribes to the topic `<gcid>/<vin>` and parses each message into a `BmwEvent`.
3. Disconnects when the token expires and runs `authenticate()` again, which refreshes the
   token, then reconnects. If the refresh fails, it prints new device authorization
   instructions and waits for you to approve.
4. If the connection fails, it waits and retries with exponential back-off, starting at
   1 second, doubling each time, and capped at 5 minutes.
