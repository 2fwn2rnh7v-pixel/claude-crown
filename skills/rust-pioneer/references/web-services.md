# Web services: axum 0.8, sqlx 0.9, Postgres

Contents: [Layout](#layout) · [Complete service](#complete-service) · [Database](#database) · [Checklist](#checklist)

Versions checked 2027-01-01: axum 0.8.9, sqlx 0.9.1 (needs Rust 1.94), tower-http 0.7.1, reqwest 0.13.6, tokio 1.55.1. Read
`Cargo.lock` for the real ones. For tables, grants and row level security use the skills `sql-king`, `sql-security`, `rls-security`.

What older knowledge gets wrong:

- axum 0.8: paths are `/orders/{id}` and `/files/{*path}`. `/:id` panics at start. Own extractors use plain `async fn`, no `#[async_trait]`.
- sqlx 0.9: `query*()` takes `impl SqlSafeStr`. A `&'static str` passes, a `format!` string does not compile. Dynamic SQL: `QueryBuilder`
  with `push_bind`. `AssertSqlSafe(..)` switches the protection off: only for text built from constants.
- tower-http 0.7: `TimeoutLayer::with_status_code(status, duration)`.

## Layout

```text
src/main.rs        reads config, builds state, starts, shuts down. No logic.
src/lib.rs         pub fn router(state) so tests can call it without a port
src/config.rs      typed config from the environment, fails at start
src/error.rs       one ApiError, one place that turns errors into answers
src/auth.rs        extractor CurrentUser
src/orders/        one folder per feature: http.rs, service.rs, db.rs
```

## Complete service

Shows extractor, validated input, error type, limits, graceful stop, and a test without a network.

```rust
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Path, State, rejection::JsonRejection},
    http::{StatusCode, header::AUTHORIZATION, request::Parts},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::{Arc, Mutex}, time::Duration};
use tower_http::{timeout::TimeoutLayer, trace::TraceLayer};
use uuid::Uuid;

// --- errors: the caller gets a code, the log gets the cause ---
#[derive(Debug, thiserror::Error)]
enum ApiError {
    #[error("not signed in")]
    Unauthorized,
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    BadRequest(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = match &self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::BadRequest(_) => (StatusCode::BAD_REQUEST, "bad_request"),
            Self::Internal(error) => {
                tracing::error!(error = format!("{error:#}"), "request failed");
                let body = Json(serde_json::json!({ "code": "internal" }));
                return (StatusCode::INTERNAL_SERVER_ERROR, body).into_response();
            }
        };
        (status, Json(serde_json::json!({ "code": code, "message": self.to_string() }))).into_response()
    }
}

// --- state: cheap to clone ---
type Orders = HashMap<Uuid, (Uuid, Order)>; // order id -> (owner, order)

#[derive(Clone, Default)]
struct AppState {
    sessions: Arc<HashMap<String, Uuid>>,
    orders: Arc<Mutex<Orders>>,
}

// --- a handler that asks for CurrentUser cannot forget the check ---
#[derive(Clone, Copy)]
struct CurrentUser(Uuid);

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "))
            .and_then(|token| state.sessions.get(token))
            .map(|user| Self(*user))
            .ok_or(ApiError::Unauthorized)
    }
}

// --- input becomes valid types before the handler runs ---
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "u32")]
struct Quantity(u32);

impl TryFrom<u32> for Quantity {
    type Error = &'static str;
    fn try_from(n: u32) -> Result<Self, Self::Error> {
        if (1..=1000).contains(&n) { Ok(Self(n)) } else { Err("quantity must be 1 to 1000") }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewOrder { article: String, quantity: Quantity }

#[derive(Clone, Serialize)]
struct Order { id: Uuid, article: String, quantity: Quantity }

async fn create(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    body: Result<Json<NewOrder>, JsonRejection>, // the body extractor comes last
) -> Result<(StatusCode, Json<Order>), ApiError> {
    let Json(new) = body.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let order = Order { id: Uuid::new_v4(), article: new.article, quantity: new.quantity };
    state.orders.lock().expect("no panic while locked").insert(order.id, (user, order.clone()));
    Ok((StatusCode::CREATED, Json(order)))
}

async fn read(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Order>, ApiError> {
    let orders = state.orders.lock().expect("no panic while locked");
    match orders.get(&id) {
        Some((owner, order)) if *owner == user => Ok(Json(order.clone())),
        _ => Err(ApiError::NotFound), // somebody else's order looks the same as none
    }
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/orders", post(create))
        .route("/orders/{id}", get(read))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(TimeoutLayer::with_status_code(StatusCode::GATEWAY_TIMEOUT, Duration::from_secs(10)))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Ctrl+C everywhere, SIGTERM in containers.
async fn stop_signal() {
    let ctrl_c = async { tokio::signal::ctrl_c().await.expect("signal handler") };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        signal(SignalKind::terminate()).expect("signal handler").recv().await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { () = ctrl_c => {}, () = terminate => {} }
}

async fn serve(state: AppState) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 8081)).await?;
    axum::serve(listener, router(state)).with_graceful_shutdown(stop_signal()).await?;
    // Then stop background tasks (async-tokio.md) and close the pool.
    Ok(())
}

// --- test: the whole router, no port ---
# #[tokio::main]
# async fn main() {
use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use tower::ServiceExt;

let (alice, bob) = (Uuid::new_v4(), Uuid::new_v4());
let sessions = HashMap::from([("a".to_owned(), alice), ("b".to_owned(), bob)]);
let app = router(AppState { sessions: Arc::new(sessions), ..AppState::default() });

let send = async |method: &str, path: &str, token: &str, body: &str| {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice::<serde_json::Value>(&bytes).unwrap())
};

let (status, order) = send("POST", "/orders", "a", r#"{"article":"bolt","quantity":3}"#).await;
assert_eq!(status, 201);
let path = format!("/orders/{}", order["id"].as_str().unwrap());
assert_eq!(send("GET", &path, "a", "").await.0, 200);
assert_eq!(send("GET", &path, "b", "").await.0, 404); // other user
assert_eq!(send("GET", &path, "?", "").await.0, 401); // nobody
assert_eq!(send("POST", "/orders", "a", r#"{"article":"bolt","quantity":0}"#).await.0, 400);
# }
```

## Database

sqlx features used here: `runtime-tokio`, `postgres`, `uuid`, `derive` (for `FromRow`), plus one `tls-*` feature for a remote database.

```rust,no_run
use sqlx::{PgPool, Postgres, QueryBuilder, Transaction, postgres::PgPoolOptions};
use std::time::Duration;
use uuid::Uuid;

#[derive(sqlx::FromRow)]
struct InvoiceRow { id: Uuid, number: String, cents: i64 }

async fn connect(url: &str) -> sqlx::Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(3)) // fail instead of queueing forever
        .connect(url)
        .await
}

/// Row level security sees this user until the transaction ends. `true` = local to the transaction,
/// so the pooled connection does not carry the identity to the next request.
async fn begin_as(pool: &PgPool, user: Uuid) -> sqlx::Result<Transaction<'static, Postgres>> {
    let mut tx = pool.begin().await?;
    sqlx::query("select set_config('request.jwt.claims', $1, true), set_config('role', 'authenticated', true)")
        .bind(serde_json::json!({ "sub": user }).to_string())
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

/// Optional filters without gluing strings together.
async fn search(
    tx: &mut Transaction<'_, Postgres>,
    text: Option<&str>,
    min_cents: Option<i64>,
) -> sqlx::Result<Vec<InvoiceRow>> {
    let mut sql = QueryBuilder::new("select id, number, cents from invoices where true");
    if let Some(text) = text {
        sql.push(" and strpos(lower(number), lower(").push_bind(text).push(")) > 0");
    }
    if let Some(min) = min_cents {
        sql.push(" and cents >= ").push_bind(min);
    }
    sql.push(" order by number, id limit 101"); // one more than a page: tells if there is a next one
    sql.build_query_as().fetch_all(&mut **tx).await
}

/// Many rows, one statement.
async fn mark_sent(tx: &mut Transaction<'_, Postgres>, ids: &[Uuid]) -> sqlx::Result<u64> {
    let done = sqlx::query("update invoices set sent_at = now() where id = any($1) and sent_at is null")
        .bind(ids)
        .execute(&mut **tx)
        .await?;
    Ok(done.rows_affected())
}
# fn main() {}
```

- A `Transaction` that is dropped rolls back. Forgetting `commit()` loses the write without an error: test that the row exists afterwards.
- No HTTP call inside a transaction; it holds the connection.
- `query!` checks SQL against the database at compile time. In CI use `cargo sqlx prepare` and commit `.sqlx/`.
- Unique violation as a normal case: `error.as_database_error().is_some_and(|e| e.is_unique_violation())`.
- Tests against a real Postgres: `#[sqlx::test]` or `testcontainers`. A mock proves nothing about SQL.

## Checklist

- [ ] every handler with data takes the user extractor; ownership is checked in the query or by RLS, and a test with a second user proves it
- [ ] limits: body size, time, page size, connections, parallel jobs
- [ ] outgoing HTTP: one shared `reqwest::Client` with `timeout` and `connect_timeout`; a URL from a user needs an allow list (SSRF)
- [ ] secrets in `secrecy::SecretString`; no `Debug` on the config struct without it
- [ ] compare tokens in constant time (`subtle`), hash passwords with `argon2` inside `spawn_blocking`
- [ ] internal errors only in the log, with a request id
- [ ] logs: `#[tracing::instrument(skip_all, fields(tenant = %id))]`; without `skip_all` every argument ends up in the log
- [ ] stop: server first, then tasks, then pool
