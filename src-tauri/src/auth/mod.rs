pub mod commands;
mod repository;
#[cfg(test)]
mod tests;

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use chrono::{DateTime, Utc};
use rand_core::{OsRng, RngCore};
use serde::Serialize;
use sqlx::PgPool;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, OnceCell, RwLock, RwLockReadGuard};

#[derive(Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const IDLE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Role {
    Operator,
    Leader,
    Admin,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    role: Role,
    user: Option<User>,
    session_id: Option<String>,
    reason: Option<String>,
}

impl SessionState {
    fn operator(reason: Option<&str>) -> Self {
        Self {
            role: Role::Operator,
            user: None,
            session_id: None,
            reason: reason.map(str::to_owned),
        }
    }
    fn authenticated(user: User, session: &Session) -> Self {
        Self {
            role: if user.role == "ADMIN" {
                Role::Admin
            } else {
                Role::Leader
            },
            user: Some(user),
            session_id: Some(session.id.clone()),
            reason: None,
        }
    }
}

struct Session {
    id: String,
    last_activity: std::sync::Mutex<Instant>,
    user_id: i64,
    // Detect password resets in other running instances without a session table.
    password_hash: String,
}

impl Session {
    fn new(user_id: i64, password_hash: String) -> Self {
        Self {
            user_id,
            password_hash,
            id: format!("{:016x}{:016x}", OsRng.next_u64(), OsRng.next_u64()),
            last_activity: std::sync::Mutex::new(Instant::now()),
        }
    }
    fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(*self.last_activity.lock().unwrap()) >= IDLE_TIMEOUT
    }
    fn touch(&self, id: &str, now: Instant) -> bool {
        let mut last = self.last_activity.lock().unwrap();
        if self.id != id || now.saturating_duration_since(*last) >= IDLE_TIMEOUT {
            return false;
        }
        *last = (*last).max(now);
        true
    }
}

#[derive(Default)]
struct Attempts {
    failures: u8,
    blocked_until: Option<Instant>,
}

impl Attempts {
    fn check(&mut self) -> Result<(), String> {
        if let Some(until) = self.blocked_until {
            if until > Instant::now() {
                return Err("Đã nhập sai quá nhiều lần. Vui lòng thử lại sau 60 giây.".into());
            }
            *self = Self::default();
        }
        Ok(())
    }

    fn failed(&mut self) {
        self.failures += 1;
        if self.failures >= 5 {
            self.blocked_until = Some(Instant::now() + Duration::from_secs(60));
        }
    }
}

#[derive(Default)]
pub struct Auth {
    session: RwLock<Option<Session>>,
    attempts: Mutex<Attempts>,
    initialized: OnceCell<()>,
}

// Retained through the entire command: logout cannot interrupt an authorized transfer.
pub struct Access<'a> {
    _session: Option<RwLockReadGuard<'a, Option<Session>>>,
    log_actor: Option<String>,
}

impl Access<'_> {
    /// Observation only: does not grant privileges or query the database.
    pub fn log_actor(&self) -> String {
        if let Some(actor) = &self.log_actor { return actor.clone(); }
        self._session.as_ref().and_then(|guard| guard.as_ref())
            .filter(|session| !session.expired(Instant::now()))
            .map(|session| format!("Tài khoản #{}", session.user_id))
            .unwrap_or_else(|| "Người vận hành".into())
    }
}

impl Auth {
    pub async fn initialize(&self, pool: &PgPool) -> Result<(), String> {
        self.initialized
            .get_or_try_init(|| repository::seed_admin(pool))
            .await?;
        Ok(())
    }

    async fn current(
        pool: &PgPool,
        session: &Session,
    ) -> Result<Option<repository::UserRecord>, String> {
        Ok(repository::find_id(pool, session.user_id)
            .await?
            .filter(|row| row.user.is_active && row.password_hash == session.password_hash))
    }

    pub async fn state(&self, db: &crate::db::DbPool) -> Result<SessionState, String> {
        // Ordinary polling shares the lock with in-flight commands and activity.
        // Only a demotion needs exclusive access, so active users can renew while a transfer runs.
        {
            let session = self.session.read().await;
            let Some(saved) = session.as_ref() else {
                return Ok(SessionState::operator(None));
            };
            if !saved.expired(Instant::now()) {
                if let Some(row) = Self::current(&db.get()?, saved).await? {
                    if !saved.expired(Instant::now()) {
                        return Ok(SessionState::authenticated(row.user, saved));
                    }
                }
            }
        }
        // Wait for commands holding Access to finish before publishing a demotion.
        let mut session = self.session.write().await;
        let Some(saved) = session.as_ref() else {
            return Ok(SessionState::operator(None));
        };
        if saved.expired(Instant::now()) {
            crate::logging::Entry::new("INFO", "Tài khoản", "session_expired", "Phiên đăng nhập đã hết hạn")
                .actor(format!("Tài khoản #{}", saved.user_id)).send();
            *session = None;
            return Ok(SessionState::operator(Some("idle")));
        }
        match Self::current(&db.get()?, saved).await? {
            Some(row) => Ok(SessionState::authenticated(row.user, saved)),
            None => {
                crate::logging::Entry::new("WARN", "Tài khoản", "session_revoked", "Phiên đăng nhập không còn hợp lệ")
                    .actor(format!("Tài khoản #{}", saved.user_id)).send();
                *session = None;
                Ok(SessionState::operator(Some("revoked")))
            }
        }
    }

    /// Keep session changes waiting until an Operator-permitted production write finishes.
    /// This holds the session only; it does not grant privileged access.
    pub async fn hold_session(&self) -> Access<'_> {
        Access {
            _session: Some(self.session.read().await),
            log_actor: None,
        }
    }

    pub async fn require<'a>(
        &'a self,
        db: &crate::db::DbPool,
        minimum: Role,
    ) -> Result<Access<'a>, String> {
        if minimum == Role::Operator {
            return Ok(Access { _session: None, log_actor: None });
        }
        let session = self.session.read().await;
        let saved = session
            .as_ref()
            .ok_or("Vui lòng đăng nhập Trưởng ca hoặc Quản trị viên để sử dụng chức năng này.")?;
        if saved.expired(Instant::now()) {
            return Err(
                "Phiên đã hết hạn sau 15 phút không hoạt động. Vui lòng đăng nhập lại.".into(),
            );
        }
        let row = Self::current(&db.get()?, saved)
            .await?
            .ok_or("Phiên đăng nhập không còn hợp lệ. Vui lòng đăng nhập lại.")?;
        let role = if row.user.role == "ADMIN" {
            Role::Admin
        } else {
            Role::Leader
        };
        if role < minimum {
            return Err("Chỉ Quản trị viên được sử dụng chức năng này.".into());
        }
        if saved.expired(Instant::now()) {
            return Err("Phiên đăng nhập đã hết hạn.".into());
        }
        Ok(Access {
            _session: Some(session),
            log_actor: Some(format!("{} (#{})", row.user.username, row.user.id)),
        })
    }
}

fn validate_password(password: &str) -> Result<(), String> {
    if password.len() > 1024 {
        return Err("Mật khẩu quá dài. Vui lòng chọn mật khẩu ngắn hơn.".into());
    }
    if password.chars().count() < 6 {
        return Err("Mật khẩu phải có ít nhất 6 ký tự.".into());
    }
    Ok(())
}

fn validate_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err("Tên nhân viên phải có từ 1 đến 100 ký tự.".into());
    }
    Ok(name)
}

fn normalize_username(username: &str) -> Result<String, String> {
    let username = username.trim().to_ascii_lowercase();
    if !(3..=64).contains(&username.len())
        || !username
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
    {
        return Err("Tên đăng nhập phải có 3–64 ký tự: chữ không dấu, số, dấu chấm, gạch dưới hoặc gạch ngang.".into());
    }
    Ok(username)
}

async fn hash_password(password: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
            .map_err(|_| "Không thể bảo vệ mật khẩu.".to_string())
    })
    .await
    .map_err(|_| "Không thể xử lý mật khẩu.".to_string())?
}

async fn verify_password(password: String, hash: String) -> Result<bool, String> {
    if password.len() > 1024 {
        return Ok(false);
    }
    tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash).ok().is_some_and(|parsed| {
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok()
        })
    })
    .await
    .map_err(|_| "Không thể xác thực mật khẩu.".to_string())
}
