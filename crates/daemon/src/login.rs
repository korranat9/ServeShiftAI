//! Password and WebAuthn ceremonies for short-lived console sessions.
use crate::api::{App, Problem};
use anyhow::{Result, bail, ensure};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use passkey_auth::{PasskeyCredential, Webauthn};
use registry::accounts::{Accounts, Identity};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use totp_rs::{Algorithm, TOTP};
use uuid::Uuid;

fn hash(password: &str) -> Result<String> {
    ensure!((12..=256).contains(&password.len()), "password length");
    let salt = SaltString::encode_b64(Uuid::new_v4().as_bytes()).unwrap();
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| anyhow::anyhow!("hash failed"))
}
fn verify(config: &Value, password: &str) -> Result<()> {
    let encoded = PasswordHash::new(config["password"].as_str().unwrap_or(""))
        .map_err(|_| anyhow::anyhow!("missing hash"))?;
    ensure!(
        Argon2::default()
            .verify_password(password.as_bytes(), &encoded)
            .is_ok(),
        "bad password"
    );
    Ok(())
}
pub fn reset(db: &Accounts, name: &str, password: &str) -> Result<()> {
    let (uid, old) = db.security(name)?;
    let settings = json!({"password":hash(password)?});
    db.commit_security(&uid, &old, &settings.to_string(), true, None)
}
fn otp(name: &str, secret: &str) -> Result<TOTP> {
    Ok(TOTP::new(
        Algorithm::SHA1,
        6,
        0,
        30,
        secret.as_bytes().to_vec(),
        Some("ServeShiftAI".into()),
        name.into(),
    )?)
}
fn check_code(name: &str, config: &mut Value, code: &str) -> Result<()> {
    if let Some(secret) = config["totp"].as_str() {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let checker = otp(name, secret)?;
        // Allow five seconds to submit a code across a time-step boundary.
        let accepted = [now, now.saturating_sub(5)]
            .into_iter()
            .find(|t| t / 30 > config["last"].as_u64().unwrap_or(0) && checker.check(code, *t))
            .ok_or_else(|| anyhow::anyhow!("invalid code"))?;
        config["last"] = json!(accepted / 30);
    }
    Ok(())
}
fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn random() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

#[derive(Clone)]
pub struct Login {
    port: u16,
    db: Accounts,
    wa: Arc<Webauthn>,
    workers: Arc<tokio::sync::Semaphore>,
    attempts: Arc<Mutex<VecDeque<Instant>>>,
    handoff: Arc<Mutex<Option<Handoff>>>,
    pending: Arc<Mutex<VecDeque<Challenge>>>,
}
struct Handoff {
    digest: [u8; 32],
    issued: Instant,
}
struct Challenge {
    uid: String,
    nonce: String,
    action: String,
    state: Value,
    issued: Instant,
    version: Vec<u8>,
}
impl Login {
    pub fn new(db: Accounts, port: u16) -> Self {
        Self {
            db,
            port,
            wa: Arc::new(
                Webauthn::new(
                    "localhost",
                    "ServeShiftAI",
                    &format!("http://localhost:{port}"),
                )
                .require_user_verification(true)
                .require_user_handle(true),
            ),
            workers: Arc::new(tokio::sync::Semaphore::new(2)),
            attempts: Default::default(),
            handoff: Default::default(),
            pending: Default::default(),
        }
    }
    pub fn private(&self) -> Router<App> {
        Router::new()
            .route("/admin/me", post(me))
            .route("/admin/setup/invite", post(invite))
            .route(
                "/admin/setup",
                axum::routing::get(|State(l): State<Login>| async move {
                    Json(json!({"available":!l.db.has_owner().unwrap_or(true)}))
                })
                .post(upgrade),
            )
            .with_state(self.clone())
    }
    pub fn public(self) -> Router<App> {
        Router::new()
            .route("/auth/login", post(login))
            .route("/auth/setup", axum::routing::get(setup_status).post(setup))
            .layer(axum::extract::DefaultBodyLimit::max(65536))
            .with_state(self)
    }
    fn begin(&self, uid: &str, old: &str, action: &str, state: Value, options: Value) -> Value {
        let nonce = random();
        let mut pending = self.pending.lock().unwrap();
        if pending.len() >= 128 {
            pending.pop_front();
        }
        pending.push_back(Challenge {
            uid: uid.into(),
            nonce: nonce.clone(),
            action: action.into(),
            state,
            issued: Instant::now(),
            version: Sha256::digest(old).to_vec(),
        });
        json!({"nonce":nonce,"options":options})
    }
    fn take(&self, uid: &str, old: &str, action: &str, v: &Value) -> Result<Value> {
        let mut p = self.pending.lock().unwrap();
        let i = p
            .iter()
            .position(|c| c.uid == uid && c.action == action && c.nonce == text(v, "nonce"))
            .ok_or_else(|| anyhow::anyhow!("expired"))?;
        let c = p.remove(i).unwrap();
        ensure!(
            c.issued.elapsed().as_secs() < 120 && c.version == Sha256::digest(old).to_vec(),
            "expired"
        );
        Ok(c.state)
    }
    fn run(&self, v: Value, auth: Option<(Identity, String)>) -> Result<Value> {
        let name = auth
            .as_ref()
            .map_or_else(|| text(&v, "name"), |(w, _)| w.name.as_str());
        let (uid, old) = self.db.security(name)?;
        let mut config: Value = serde_json::from_str(&old)?;
        let action = text(&v, "action");
        let password = text(&v, "password");
        let code = text(&v, "code");
        let invalidate;
        if let Some((who, token)) = &auth {
            ensure!(who.scope == "session" && uid == who.uid, "session required");
            match action {
                "logout" => {
                    self.db.logout(&Sha256::digest(token))?;
                    return Ok(json!({}));
                }
                "info" => {
                    let mut data = self.db.list()?;
                    let keys = data["keys"].as_array_mut().unwrap();
                    keys.retain(|k| k["owner"] == name && k["scope"] == "api");
                    return Ok(
                        json!({"keys":keys,"totp":config["totp"].is_string(),"passkey":config["passkey"].is_object()}),
                    );
                }
                "issue" => {
                    let id = Uuid::new_v4().simple().to_string();
                    let key = format!("ssa_{}", random());
                    self.db.issue(name, &id, "api", &Sha256::digest(&key))?;
                    return Ok(json!({"secret":key,"id":id}));
                }
                "revoke" => {
                    self.db.revoke_own(&uid, text(&v, "id"))?;
                    return Ok(json!({}));
                }
                "register-start" => {
                    ensure!(
                        config["passkey"].is_null(),
                        "remove existing credential first"
                    );
                    verify(&config, password)?;
                    let (options, state) =
                        self.wa.start_registration(uid.as_bytes(), name, name, &[]);
                    return Ok(self.begin(&uid, &old, "register", json!(state), json!(options)));
                }
                "register-finish" => {
                    let state = self.take(&uid, &old, "register", &v)?;
                    let credential = self.wa.finish_registration(
                        &serde_json::from_value(state)?,
                        &serde_json::from_value(v["credential"].clone())?,
                    )?;
                    config["passkey"] = json!(credential);
                    invalidate = true;
                }
                "totp-start" => {
                    verify(&config, password)?;
                    ensure!(config["totp"].is_null(), "already configured");
                    let seed = random();
                    let totp = otp(name, &seed)?;
                    let svg = qrcode::QrCode::new(totp.get_url())?
                        .render::<qrcode::render::svg::Color>()
                        .build();
                    return Ok(self.begin(
                        &uid,
                        &old,
                        "totp",
                        json!(seed),
                        json!({"svg":svg,"seed":totp.get_secret_base32()}),
                    ));
                }
                "totp-confirm" => {
                    config["totp"] = self.take(&uid, &old, "totp", &v)?;
                    config["last"] = Value::Null;
                    check_code(name, &mut config, code)?;
                    invalidate = true;
                }
                "password" | "remove-passkey" | "remove-totp" => {
                    verify(&config, password)?;
                    check_code(name, &mut config, code)?;
                    if action == "password" {
                        config["password"] = json!(hash(text(&v, "new_password"))?)
                    } else if action == "remove-passkey" {
                        config["passkey"] = Value::Null
                    } else {
                        config["totp"] = Value::Null
                    }
                    invalidate = true;
                }
                _ => bail!("invalid action"),
            }
        } else {
            match action {
                "login" => verify(&config, password)?,
                "passkey-start" => {
                    let cred: PasskeyCredential =
                        serde_json::from_value(config["passkey"].clone())?;
                    let (opts, state) = self
                        .wa
                        .start_authentication_with_creds_for_user(uid.as_bytes(), &[cred]);
                    return Ok(self.begin(&uid, &old, "signin", json!(state), json!(opts)));
                }
                "passkey-finish" => {
                    let state = self.take(&uid, &old, "signin", &v)?;
                    let mut cred: PasskeyCredential =
                        serde_json::from_value(config["passkey"].clone())?;
                    let result = self.wa.finish_authentication(
                        &serde_json::from_value(state)?,
                        &serde_json::from_value(v["credential"].clone())?,
                        &cred,
                    )?;
                    cred.counter = result.new_counter;
                    cred.backup_state = Some(result.backup_state);
                    cred.backup_eligible = Some(result.backup_eligible);
                    config["passkey"] = json!(cred);
                }
                _ => bail!("invalid login"),
            }
            check_code(name, &mut config, code)?;
            let session = format!("ssa_{}", random());
            self.db.commit_security(
                &uid,
                &old,
                &config.to_string(),
                false,
                Some(&Sha256::digest(&session)),
            )?;
            return Ok(json!({"session":session}));
        }
        self.db
            .commit_security(&uid, &old, &config.to_string(), invalidate, None)?;
        Ok(json!({"signed_out":invalidate}))
    }
    async fn execute(
        self,
        v: Value,
        auth: Option<(Identity, String)>,
    ) -> Result<Json<Value>, Problem> {
        if !matches!(text(&v, "action"), "info" | "logout" | "revoke") {
            let mut attempts = self.attempts.lock().unwrap();
            attempts.retain(|t| t.elapsed().as_secs() < 60);
            if attempts.len() >= 30 {
                return Err(Problem(StatusCode::TOO_MANY_REQUESTS, "rate_limited"));
            }
            attempts.push_back(Instant::now());
        }
        let permit = self
            .workers
            .clone()
            .try_acquire_owned()
            .map_err(|_| Problem(StatusCode::TOO_MANY_REQUESTS, "busy"))?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            self.run(v, auth)
        })
        .await
        .ok()
        .and_then(Result::ok)
        .map(Json)
        .ok_or(Problem(StatusCode::UNAUTHORIZED, "authentication_failed"))
    }
}
async fn login(State(l): State<Login>, Json(v): Json<Value>) -> Result<Json<Value>, Problem> {
    l.execute(v, None).await
}
async fn me(
    State(l): State<Login>,
    Extension(who): Extension<Identity>,
    h: HeaderMap,
    Json(v): Json<Value>,
) -> Result<Json<Value>, Problem> {
    let token = h["authorization"]
        .to_str()
        .unwrap_or("")
        .trim_start_matches("Bearer ")
        .to_string();
    l.execute(v, Some((who, token))).await
}

const HANDOFF_SECONDS: u64 = 900;

async fn invite(
    State(l): State<Login>,
    Extension(who): Extension<Identity>,
) -> Result<([(axum::http::HeaderName, &'static str); 1], Json<Value>), Problem> {
    if who.scope != "legacy" || who.role != "owner" {
        return Err(Problem(StatusCode::FORBIDDEN, "recovery_only"));
    }
    if l.db.has_owner().unwrap_or(true) {
        return Err(Problem(StatusCode::CONFLICT, "setup_closed"));
    }
    let ticket = random();
    *l.handoff.lock().unwrap() = Some(Handoff {
        digest: Sha256::digest(&ticket).into(),
        issued: Instant::now(),
    });
    Ok((
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(json!({"ticket":ticket,"expires_in":HANDOFF_SECONDS})),
    ))
}

impl Login {
    fn invited(&self, headers: &HeaderMap) -> Result<bool, Problem> {
        let Some(ticket) = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Setup "))
        else {
            return Ok(false);
        };
        let digest: [u8; 32] = Sha256::digest(ticket).into();
        let valid =
            self.handoff.lock().unwrap().as_ref().is_some_and(|h| {
                h.issued.elapsed().as_secs() < HANDOFF_SECONDS && h.digest == digest
            });
        if !valid || self.db.has_owner().unwrap_or(true) {
            return Err(Problem(StatusCode::FORBIDDEN, "invalid_invitation"));
        }
        Ok(true)
    }
}

async fn setup_status(State(l): State<Login>, headers: HeaderMap) -> Result<Json<Value>, Problem> {
    if l.invited(&headers)? {
        return Ok(Json(json!({"required":true})));
    }
    let pending =
        l.db.pending()
            .map_err(|_| Problem(StatusCode::INTERNAL_SERVER_ERROR, "storage"))?;
    Ok(Json(json!({"required":pending})))
}

async fn setup(
    State(l): State<Login>,
    headers: HeaderMap,
    Json(v): Json<Value>,
) -> Result<Json<Value>, Problem> {
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let origin = headers
        .get("origin")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ![
        format!("localhost:{}", l.port),
        format!("127.0.0.1:{}", l.port),
    ]
    .contains(&host.to_string())
        || origin != format!("http://{host}")
    {
        return Err(Problem(StatusCode::FORBIDDEN, "local_setup_only"));
    }
    let invited = l.invited(&headers)?;
    l.create_owner(v, invited).await
}

async fn upgrade(
    State(l): State<Login>,
    Extension(who): Extension<Identity>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, Problem> {
    if who.scope != "legacy" || who.role != "owner" {
        return Err(Problem(StatusCode::FORBIDDEN, "recovery_only"));
    }
    l.create_owner(v, true).await
}
impl Login {
    async fn create_owner(self, v: Value, legacy: bool) -> Result<Json<Value>, Problem> {
        let busy = Problem(StatusCode::CONFLICT, "setup_closed");
        if (legacy && self.db.has_owner().unwrap_or(true))
            || (!legacy && !self.db.pending().unwrap_or(false))
        {
            return Err(busy);
        }
        let permit = self
            .workers
            .clone()
            .try_acquire_owned()
            .map_err(|_| Problem(StatusCode::TOO_MANY_REQUESTS, "busy"))?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let session = format!("ssa_{}", random());
            let hash = hash(text(&v, "password"))
                .map_err(|_| Problem(StatusCode::UNPROCESSABLE_ENTITY, "password_length"))?;
            self.db
                .bootstrap(text(&v, "name"), &hash, &Sha256::digest(&session), legacy)
                .map_err(|_| Problem(StatusCode::CONFLICT, "setup_unavailable"))?;
            self.handoff.lock().unwrap().take();
            Ok(Json(json!({"session":session})))
        })
        .await
        .map_err(|_| Problem(StatusCode::INTERNAL_SERVER_ERROR, "storage"))?
    }
}
