use super::*;

#[test]
fn activity_extends_only_the_matching_unexpired_session() {
    let session = Session::new(1, "hash".into());
    let start = *session.last_activity.lock().unwrap();
    let id = session.id.clone();
    assert!(!session.expired(start + IDLE_TIMEOUT - Duration::from_nanos(1)));
    assert!(session.expired(start + IDLE_TIMEOUT));
    assert!(!session.touch("old-session", start + Duration::from_secs(30)));
    assert_eq!(*session.last_activity.lock().unwrap(), start);
    assert!(session.touch(&id, start + Duration::from_secs(60)));
    assert!(!session.expired(start + IDLE_TIMEOUT));
    assert!(!session.touch(&id, start + IDLE_TIMEOUT + Duration::from_secs(60)));
    assert_ne!(id, Session::new(1, "hash".into()).id);
}

#[tokio::test]
async fn operator_access_needs_no_login_but_privileged_access_fails_closed() {
    let auth = Auth::default();
    let db = crate::db::DbPool::default();
    assert_eq!(auth.state(&db).await.unwrap().role, Role::Operator);
    assert!(auth.require(&db, Role::Operator).await.is_ok());
    assert!(auth.require(&db, Role::Leader).await.is_err());
    assert!(auth.require(&db, Role::Admin).await.is_err());
    *auth.session.write().await = Some(Session::new(1, "hash".into()));
    assert!(auth.require(&db, Role::Leader).await.is_err());
}

#[tokio::test]
async fn expiry_waits_for_inflight_access_and_then_demotes() {
    let auth = std::sync::Arc::new(Auth::default());
    let saved = Session::new(1, "hash".into());
    *saved.last_activity.lock().unwrap() = Instant::now() - IDLE_TIMEOUT;
    *auth.session.write().await = Some(saved);
    let access = auth.hold_session().await;
    let other = auth.clone();
    let pending = tokio::spawn(async move { other.state(&crate::db::DbPool::default()).await });
    tokio::task::yield_now().await;
    assert!(!pending.is_finished());
    drop(access);
    let state = pending.await.unwrap().unwrap();
    assert_eq!(state.role, Role::Operator);
    assert_eq!(state.reason.as_deref(), Some("idle"));
    assert!(
        auth.require(&crate::db::DbPool::default(), Role::Leader)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn operator_production_guard_blocks_session_changes_but_not_reads() {
    let auth = Auth::default();
    let db = crate::db::DbPool::default();
    let access = auth.hold_session().await;
    assert!(auth.session.try_write().is_err());
    assert_eq!(auth.state(&db).await.unwrap().role, Role::Operator);
    assert!(auth.require(&db, Role::Operator).await.is_ok());
    assert!(auth.require(&db, Role::Leader).await.is_err());
    assert!(auth.require(&db, Role::Admin).await.is_err());
    drop(access);
    assert!(auth.session.try_write().is_ok());
    // Ordinary Operator reads must not pin a session.
    let _read = auth.require(&db, Role::Operator).await.unwrap();
    assert!(auth.session.try_write().is_ok());
}

#[tokio::test]
#[ignore = "requires local PostgreSQL; creates and drops an isolated auth_test_* schema"]
async fn postgres_migration_permissions_and_revocation() {
    use sqlx::{
        AssertSqlSafe, Connection, Executor, PgConnection,
        postgres::{PgConnectOptions, PgPoolOptions},
    };
    let cfg = crate::config::AppConfig::load().database;
    assert!(["localhost", "127.0.0.1", "::1"].contains(&cfg.host.as_str()));
    let options = PgConnectOptions::new()
        .host(&cfg.host)
        .port(cfg.port)
        .username(&cfg.user)
        .password(&cfg.password)
        .database("postgres");
    let mut connection = PgConnection::connect_with(&options).await.unwrap();
    let schema = format!("auth_test_{}_{}", std::process::id(), OsRng.next_u64());
    connection
        .execute(AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(options.options([("search_path", schema.as_str())]))
        .await
        .unwrap();
    let test_pool = pool.clone();
    let result = tokio::spawn(async move { verify_database(test_pool).await }).await;
    pool.close().await;
    connection
        .execute(AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .await
        .unwrap();
    result.unwrap();
}

async fn verify_database(pool: PgPool) {
    sqlx::raw_sql(include_str!("../../migrations/0004_users.sql"))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!(
        "../../migrations/0005_remove_forced_password_change.sql"
    ))
    .execute(&pool)
    .await
    .unwrap();
    let hash = hash_password("test-password".into()).await.unwrap();
    sqlx::query("INSERT INTO users (username, display_name, password_hash, role, is_active) VALUES ('olduser', 'Old User', $1, 'OPERATOR', false)")
        .bind(&hash).execute(&pool).await.unwrap();
    let old = repository::find_username(&pool, "olduser")
        .await
        .unwrap()
        .unwrap();
    sqlx::raw_sql(include_str!("../../migrations/0006_leader_sessions.sql"))
        .execute(&pool)
        .await
        .unwrap();
    let migrated = repository::find_username(&pool, "olduser")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(migrated.user.id, old.user.id);
    assert_eq!(migrated.user.display_name, old.user.display_name);
    assert_eq!(migrated.password_hash, hash);
    assert!(!migrated.user.is_active);
    assert_eq!(migrated.user.role, "LEADER");
    assert_eq!(migrated.user.created_at, old.user.created_at);

    let auth = Auth::default();
    auth.initialize(&pool).await.unwrap();
    let db = crate::db::DbPool::for_test(pool.clone());
    repository::create(&pool, "leader", "Leader", &hash)
        .await
        .unwrap();
    let leader = repository::find_username(&pool, "leader")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(leader.user.role, "LEADER");
    *auth.session.write().await = Some(Session::new(leader.user.id, hash.clone()));
    assert!(auth.require(&db, Role::Leader).await.is_ok());
    assert!(auth.require(&db, Role::Admin).await.is_err());
    // Polling does not renew the inactivity clock.
    let before = *auth
        .session
        .read()
        .await
        .as_ref()
        .unwrap()
        .last_activity
        .lock()
        .unwrap();
    assert_eq!(auth.state(&db).await.unwrap().role, Role::Leader);
    assert_eq!(
        *auth
            .session
            .read()
            .await
            .as_ref()
            .unwrap()
            .last_activity
            .lock()
            .unwrap(),
        before
    );
    // Polling and trusted activity must remain possible while an authorized transfer holds Access.
    let access = auth.hold_session().await;
    let state = tokio::time::timeout(Duration::from_secs(1), auth.state(&db))
        .await
        .unwrap()
        .unwrap();
    let read = auth.session.read().await;
    assert!(
        read.as_ref()
            .unwrap()
            .touch(state.session_id.as_ref().unwrap(), Instant::now())
    );
    drop(read);
    drop(access);
    repository::update_name(&pool, leader.user.id, "New Name")
        .await
        .unwrap();
    repository::set_active(&pool, leader.user.id, false)
        .await
        .unwrap();
    assert!(auth.require(&db, Role::Leader).await.is_err());
    assert_eq!(
        auth.state(&db).await.unwrap().reason.as_deref(),
        Some("revoked")
    );
    repository::set_active(&pool, leader.user.id, true)
        .await
        .unwrap();
    *auth.session.write().await = Some(Session::new(leader.user.id, hash));
    repository::reset_password(
        &pool,
        leader.user.id,
        &hash_password("replacement".into()).await.unwrap(),
    )
    .await
    .unwrap();
    assert!(auth.require(&db, Role::Leader).await.is_err());
    assert_eq!(auth.state(&db).await.unwrap().role, Role::Operator);

    let admin = repository::find_username(&pool, "admin")
        .await
        .unwrap()
        .unwrap();
    *auth.session.write().await = Some(Session::new(admin.user.id, admin.password_hash));
    assert!(auth.require(&db, Role::Admin).await.is_ok());
    assert!(auth.require(&db, Role::Leader).await.is_ok());
    assert!(
        repository::set_active(&pool, admin.user.id, false)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM users WHERE role = 'ADMIN'")
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE users SET role = 'ADMIN' WHERE username = 'leader'")
            .execute(&pool)
            .await
            .is_err()
    );
}
