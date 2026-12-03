//! Linux anisette wrapper around upstream's `RemoteAnisetteProviderV3`.
//!
//! Upstream's provisioning has three bugs we work around here:
//!   1. The `ProvisionInput` enum is missing `EndProvisioningError`, so a
//!      transient Apple rejection crashes serde instead of returning an error.
//!   2. The provision() loop (`let Some(Ok(data)) = ... else { continue }`)
//!      spins forever if the WebSocket stream closes.
//!   3. `get_anisette_headers` contains a bare `panic!()` for any
//!      non-`AnisetteNotProvisioned` error from `get_headers` (see
//!      `remote_anisette_v3.rs:417`). If that panic unwinds across the
//!      uniffi FFI boundary while the caller holds the shared
//!      `tokio::sync::Mutex<anisette>` (TokenProvider, CloudKitClient,
//!      KeychainClient all share it), every subsequent anisette-touching
//!      operation deadlocks — including message send.
//!
//! This wrapper catches those failures, retries, and adds a timeout. All
//! Apple-facing requests go through upstream's code unchanged.
//!
//! STATE PRESERVATION: we DO NOT automatically delete state.plist on
//! transient errors. The anisette state carries the device identity
//! (`X-Apple-I-MD-M`, `X-Apple-I-MD-LU`, etc.) that Apple uses to recognize
//! this bridge as a trusted device. Re-provisioning generates a fresh
//! identity, which Apple treats as a new device — forcing 2FA on the next
//! `login_email_pass` call. Historically this wrapper wiped state on any
//! serde error / panic / timeout, which caused identity churn whenever
//! upstream transiently flaked, and that manifested as daily NeedsDevice2FA
//! failures on every CloudKit auth cycle at the 24h PET-expiration boundary.
//!
//! If a user genuinely wants a fresh anisette identity (suspecting state
//! corruption), they can delete `state/anisette/state.plist` manually and
//! accept the one-time 2FA prompt on next auth.
//!
//! SERVER CHOICE: an anisette identity is only valid on the server that
//! provisioned it, so the server is recorded next to `state.plist` (file
//! `anisette_server`) and reused. See `choose_server`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use log::{error, info, warn};
use omnisette::remote_anisette_v3::RemoteAnisetteProviderV3;
use omnisette::{AnisetteError, AnisetteProvider, LoginClientInfo};

/// Server used to provision a NEW anisette identity.
///
/// `ani.sidestore.io` can no longer provision: Apple's `midFinishProvisioning`
/// rejects its device with error -29003 ("possible environment mismatch") and
/// upstream then panics on the missing `ptm` field. `new.ani.sidestore.io`
/// (same operator, Mac-based) provisions fine.
const ANISETTE_URL: &str = "https://new.ani.sidestore.io";
/// Server that provisioned every identity created before the server was
/// recorded. A fresh identity makes Apple demand 2FA again, so an existing
/// installation keeps using it.
const LEGACY_ANISETTE_URL: &str = "https://ani.sidestore.io";
/// Overrides the server (any anisette v3 URL). On an installation that already
/// has an identity the override re-provisions on that server.
const ANISETTE_URL_ENV: &str = "IMESSAGE_ANISETTE_URL";
/// File next to `state.plist` that records which server owns the identity.
const SERVER_MARKER: &str = "anisette_server";
const PROVISION_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RETRIES: usize = 3;

/// When to write the server marker for a choice.
#[derive(Debug, PartialEq, Eq)]
enum Record {
    /// Nothing to write (the marker already says this).
    Never,
    /// Before the attempt. Needed whenever the attempt may create
    /// `state.plist`: provisioning can outlive our timeout and finish later,
    /// and the marker must already be there when it does.
    Before,
    /// Only after the headers were fetched: the existing identity belongs to a
    /// different server and is only replaced if provisioning here succeeds.
    AfterSuccess,
}

#[derive(Debug, PartialEq, Eq)]
struct ServerChoice {
    url: String,
    why: &'static str,
    record: Record,
}

/// Pure server selection (the env value is passed in so it can be tested).
///
///   env override           -> that server
///   no state.plist yet     -> current default (fresh provisioning)
///   state + recorded       -> the recorded server
///   state, nothing recorded-> the legacy server (identity predates recording)
fn choose_server(state_path: &std::path::Path, env: Option<&str>) -> ServerChoice {
    let env = env
        .map(|v| v.trim().trim_end_matches('/'))
        .filter(|v| !v.is_empty());
    let have_state = state_path.join("state.plist").exists();
    let recorded = if have_state {
        std::fs::read_to_string(state_path.join(SERVER_MARKER))
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    } else {
        None
    };
    match (env, have_state, recorded) {
        (Some(u), false, _) => ServerChoice {
            url: u.to_string(),
            why: "IMESSAGE_ANISETTE_URL, fresh provisioning",
            record: Record::Before,
        },
        (Some(u), true, Some(m)) if m == u => ServerChoice {
            url: u.to_string(),
            why: "IMESSAGE_ANISETTE_URL, same as the recorded server",
            record: Record::Never,
        },
        (Some(u), true, _) => ServerChoice {
            url: u.to_string(),
            why: "IMESSAGE_ANISETTE_URL, existing identity will be re-provisioned here",
            record: Record::AfterSuccess,
        },
        (None, false, _) => ServerChoice {
            url: ANISETTE_URL.to_string(),
            why: "no anisette state yet, fresh provisioning",
            record: Record::Before,
        },
        (None, true, Some(m)) => ServerChoice {
            url: m,
            why: "server recorded for this identity",
            record: Record::Never,
        },
        (None, true, None) => ServerChoice {
            url: LEGACY_ANISETTE_URL.to_string(),
            why: "identity predates server recording, provisioned on the legacy server",
            record: Record::Before,
        },
    }
}

fn record_server(state_path: &std::path::Path, url: &str) {
    if let Err(e) = std::fs::create_dir_all(state_path)
        .and_then(|_| std::fs::write(state_path.join(SERVER_MARKER), url))
    {
        warn!("anisette: could not record server {}: {}", url, e);
    }
}

pub struct BridgeAnisetteProvider {
    info: LoginClientInfo,
    state_path: PathBuf,
}

impl BridgeAnisetteProvider {
    pub fn new(info: LoginClientInfo, state_path: PathBuf) -> Self {
        Self { info, state_path }
    }
}

impl AnisetteProvider for BridgeAnisetteProvider {
    fn get_anisette_headers(
        &mut self,
    ) -> impl std::future::Future<Output = Result<HashMap<String, String>, AnisetteError>> + Send
    {
        async move {
            let mut last_err = None;
            let call_start = std::time::Instant::now();

            for attempt in 0..MAX_RETRIES {
                let attempt_start = std::time::Instant::now();
                info!(
                    "anisette: starting attempt {}/{} (total elapsed {:?})",
                    attempt + 1,
                    MAX_RETRIES,
                    call_start.elapsed()
                );

                // Fresh upstream provider each attempt — it reads state from
                // disk so a cleared state.plist forces re-provisioning.
                let env_url = std::env::var(ANISETTE_URL_ENV).ok();
                let choice = choose_server(&self.state_path, env_url.as_deref());
                info!("anisette: using server {} ({})", choice.url, choice.why);
                if choice.record == Record::Before {
                    record_server(&self.state_path, &choice.url);
                }
                let mut upstream = RemoteAnisetteProviderV3::new(
                    choice.url.clone(),
                    self.info.clone(),
                    self.state_path.clone(),
                );

                // Move the upstream provider onto a blocking thread so the OS can
                // preempt its non-yielding provisioning loop (upstream bug #2).
                // We drive it with a fresh single-threaded runtime on that thread.
                // Panics from the blocking thread surface as Err(JoinError) below,
                // so AssertUnwindSafe/catch_unwind is no longer needed.
                let result = tokio::task::spawn_blocking(move || {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("failed to build anisette runtime")
                        .block_on(upstream.get_anisette_headers())
                });

                // Preserve state.plist across every failure mode — wiping it
                // mid-retry generates a fresh device identity on the next
                // attempt, which Apple sees as a brand-new device and rejects
                // the next login_email_pass with NeedsDevice2FA. The transient
                // upstream errors below don't correlate with genuine state
                // corruption, so we leave state alone and just retry.
                match tokio::time::timeout(PROVISION_TIMEOUT, result).await {
                    Ok(Ok(Ok(headers))) => {
                        if choice.record == Record::AfterSuccess {
                            record_server(&self.state_path, &choice.url);
                        }
                        info!(
                            "anisette: attempt {}/{} succeeded in {:?} (total {:?})",
                            attempt + 1,
                            MAX_RETRIES,
                            attempt_start.elapsed(),
                            call_start.elapsed()
                        );
                        return Ok(headers);
                    }
                    Ok(Ok(Err(AnisetteError::SerdeError(e)))) => {
                        warn!(
                            "anisette: serde error on attempt {}/{}: {}",
                            attempt + 1,
                            MAX_RETRIES,
                            e
                        );
                        last_err = Some(AnisetteError::SerdeError(e));
                    }
                    Ok(Ok(Err(e))) => {
                        // Non-serde error — don't retry blindly.
                        return Err(e);
                    }
                    Ok(Err(join_err)) => {
                        // Upstream `RemoteAnisetteProviderV3::get_anisette_headers`
                        // contains `panic!()` for non-`AnisetteNotProvisioned`
                        // errors. The panic is caught by spawn_blocking as a
                        // JoinError. State preserved — the panic is a
                        // control-flow bug in upstream, not a sign that our
                        // identity is invalid.
                        warn!(
                            "anisette: task panicked on attempt {}/{}: {:?}",
                            attempt + 1,
                            MAX_RETRIES,
                            join_err
                        );
                        last_err = Some(AnisetteError::InvalidArgument("anisette task panicked".to_string()));
                    }
                    Err(_timeout) => {
                        // Timeout — upstream's infinite-loop bug on WS drop.
                        // Because the future runs on a blocking thread, the OS
                        // can preempt it, so this timeout now fires reliably.
                        // Network-layer issue, not state corruption.
                        warn!(
                            "anisette: timed out on attempt {}/{}",
                            attempt + 1,
                            MAX_RETRIES,
                        );
                        last_err = Some(AnisetteError::InvalidArgument(
                            "anisette provisioning timed out".to_string(),
                        ));
                    }
                }
            }

            error!(
                "anisette: all {} attempts exhausted in {:?} — returning error to caller (lock will be released)",
                MAX_RETRIES,
                call_start.elapsed()
            );
            Err(last_err.unwrap_or_else(|| {
                AnisetteError::InvalidArgument("Anisette provisioning failed".into())
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("anisette-test-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn with_state(d: &std::path::Path) { std::fs::write(d.join("state.plist"), "x").unwrap(); }

    #[test]
    fn fresh_install_uses_new_server_and_records_first() {
        let d = tmp("fresh");
        let c = choose_server(&d, None);
        assert_eq!(c.url, ANISETTE_URL);
        assert_eq!(c.record, Record::Before);
    }

    #[test]
    fn identity_without_marker_stays_on_legacy_server() {
        let d = tmp("legacy");
        with_state(&d);
        let c = choose_server(&d, None);
        assert_eq!(c.url, LEGACY_ANISETTE_URL);
        assert_eq!(c.record, Record::Before);
    }

    #[test]
    fn recorded_server_wins_over_defaults() {
        let d = tmp("recorded");
        with_state(&d);
        record_server(&d, ANISETTE_URL);
        let c = choose_server(&d, None);
        assert_eq!(c.url, ANISETTE_URL);
        assert_eq!(c.record, Record::Never);
    }

    /// The race this design exists for: a fresh provisioning outlives our
    /// timeout and writes state.plist afterwards. Because the marker was
    /// written before the attempt, the next call must still pick the new server.
    #[test]
    fn late_state_after_timeout_keeps_the_new_server() {
        let d = tmp("late");
        let first = choose_server(&d, None);
        assert_eq!(first.record, Record::Before);
        record_server(&d, &first.url);
        with_state(&d); // provisioning finished after the timeout
        assert_eq!(choose_server(&d, None).url, ANISETTE_URL);
    }

    #[test]
    fn stale_marker_without_state_is_ignored() {
        let d = tmp("stale");
        record_server(&d, LEGACY_ANISETTE_URL); // user deleted state.plist to re-provision
        let c = choose_server(&d, None);
        assert_eq!(c.url, ANISETTE_URL);
    }

    #[test]
    fn env_override_on_existing_identity_records_only_after_success() {
        let d = tmp("env");
        with_state(&d);
        record_server(&d, LEGACY_ANISETTE_URL);
        let c = choose_server(&d, Some(" https://example.test/ "));
        assert_eq!(c.url, "https://example.test");
        assert_eq!(c.record, Record::AfterSuccess);
        // a failed attempt must not have touched the marker
        assert_eq!(choose_server(&d, None).url, LEGACY_ANISETTE_URL);
    }

    #[test]
    fn env_override_matching_the_marker_writes_nothing() {
        let d = tmp("envsame");
        with_state(&d);
        record_server(&d, "https://example.test");
        let c = choose_server(&d, Some("https://example.test"));
        assert_eq!(c.record, Record::Never);
    }

    #[test]
    fn blank_env_is_ignored() {
        let d = tmp("blank");
        assert_eq!(choose_server(&d, Some("   ")).url, ANISETTE_URL);
    }
}
