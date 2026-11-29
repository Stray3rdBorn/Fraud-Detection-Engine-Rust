// the shared state, the roles, the helpers and the error type.
use crate::{
    AppState,
    accounts::{self, MAX_PASSWORD, Role, SESSION_SECONDS},
    error::ApiError,
    within,
};
// pieces for reading headers and the JSON body, and for an extractor that reads who is logged in.
use axum::{
    Json,
    extract::{FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
};
// the way request and answer bodies are read and written.
use serde::{Deserialize, Serialize};
// shared pointer to the state.
use std::sync::Arc;
// the storage contract, needed because the state is generic over the store.
use store::Store;

// the analyst behind a request, filled in by the session token in the Authorization header.
pub struct Analyst {
    // the analyst's number, stored with every verdict.
    pub id: i64,
    // the name shown on the page.
    pub username: String,
    // what the analyst may do.
    pub role: Role,
}

impl Analyst {
    // only the analyst role may give verdicts, a viewer may not.
    pub fn require_decide(&self) -> Result<(), ApiError> {
        // the role decides.
        if self.role == Role::Analyst {
            // allowed.
            Ok(())
        } else {
            // forbidden.
            Err(ApiError::Forbidden)
        }
    }
}

// reads the token from the header "Authorization: Bearer <token>".
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    // a missing header, a header that is not text or a different scheme gives nothing.
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

// an extractor runs before the handler, a handler that takes an Analyst can only run for a valid session.
impl<S: Store> FromRequestParts<Arc<AppState<S>>> for Analyst {
    // a failed check answers with this error.
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &Arc<AppState<S>>,
    ) -> Result<Self, ApiError> {
        // no token means no login.
        let token = bearer(&parts.headers).ok_or(ApiError::LoginRequired)?;
        // the sessions live in the database.
        let db = app.db.as_ref().ok_or(ApiError::Unavailable)?;
        // only the hash of the token is looked up.
        let hash = accounts::hash_token(token);
        // an unknown or ended session means no login.
        let found = within(app.settings.request_timeout, async {
            // a database error becomes the same answer as any other store failure.
            Ok::<_, ApiError>(db.session_analyst(&hash).await?)
        })
        .await?
        .ok_or(ApiError::LoginRequired)?;
        // a role the code does not know gets no access at all.
        let role = Role::parse(&found.role).ok_or(ApiError::LoginRequired)?;
        // the analyst.
        Ok(Analyst {
            id: found.analyst_id,
            username: found.username,
            role,
        })
    }
}

// the body of a login request, an unknown field is an error.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    // the name.
    username: String,
    // the password.
    password: String,
}

// the answer to a good login.
#[derive(Serialize)]
pub struct LoginResponse {
    // the session token, sent in the Authorization header from now on.
    token: String,
    // the name of the analyst.
    username: String,
    // viewer or analyst.
    role: &'static str,
    // seconds until the login ends.
    expires_in: i64,
}

// checks a username and a password and starts a session.
pub async fn login<S: Store>(
    // the shared application state.
    State(app): State<Arc<AppState<S>>>,
    // the credentials, parsed from the JSON body.
    Json(request): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    // the sessions live in the database.
    let db = app.db.as_ref().ok_or(ApiError::Unavailable)?;
    // a name or password that cannot be real gets the same answer as a wrong password.
    if !accounts::username_ok(&request.username)
        || request.password.is_empty()
        || request.password.len() > MAX_PASSWORD
    {
        // wrong login.
        return Err(ApiError::BadLogin);
    }
    // hashing uses a lot of memory, so only a few run at the same time and the rest are turned away.
    let _permit = app.hash_permits.try_acquire().map_err(|_| ApiError::Busy)?;
    // the stored analyst, if the name exists.
    let found = within(app.settings.request_timeout, async {
        // a database error becomes the same answer as any other store failure.
        Ok::<_, ApiError>(db.analyst_by_name(&request.username).await?)
    })
    .await?;
    // an unknown name is checked against a fake hash, so the answer takes as long as for a real name.
    let stored = found
        .as_ref()
        .map_or_else(|| app.dummy_hash.clone(), |analyst| analyst.password_hash.clone());
    // the password check is slow on purpose, so it runs on a thread that may block.
    let password = request.password;
    // a crashed check counts as a wrong password.
    let matches = tokio::task::spawn_blocking(move || accounts::verify_password(&password, &stored))
        .await
        .unwrap_or(false);
    // only a known analyst with the right password gets through, and a known role.
    let analyst = found
        .filter(|_| matches)
        .and_then(|analyst| Role::parse(&analyst.role).map(|role| (analyst.analyst_id, role)));
    // anything else is a failed login.
    let Some((analyst_id, role)) = analyst else {
        // the username is checked text, so it is safe to print.
        eprintln!("login failed for {}", request.username);
        // wrong login.
        return Err(ApiError::BadLogin);
    };
    // a fresh random token, only its hash is stored.
    let token = accounts::new_token().map_err(|error| {
        // the reason is for the operator.
        eprintln!("could not make a session token: {error}");
        // the caller learns only that no login was possible.
        ApiError::Unavailable
    })?;
    // store the session.
    within(app.settings.request_timeout, async {
        // a database error becomes the same answer as any other store failure.
        Ok::<_, ApiError>(
            db.create_session(analyst_id, &accounts::hash_token(&token), SESSION_SECONDS)
                .await?,
        )
    })
    .await?;
    // the token is sent once, here, and never stored in readable form.
    Ok(Json(LoginResponse {
        token,
        username: request.username,
        role: role.as_str(),
        expires_in: SESSION_SECONDS,
    }))
}

// ends the session of the token in the header, an unknown token is ignored.
pub async fn logout<S: Store>(
    // the shared application state.
    State(app): State<Arc<AppState<S>>>,
    // the headers, which carry the token.
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    // the sessions live in the database.
    let db = app.db.as_ref().ok_or(ApiError::Unavailable)?;
    // only a request that carries a token has something to end.
    if let Some(token) = bearer(&headers) {
        // the hash of the token.
        let hash = accounts::hash_token(token);
        // remove the session.
        within(app.settings.request_timeout, async {
            // a database error becomes the same answer as any other store failure.
            Ok::<_, ApiError>(db.delete_session(&hash).await?)
        })
        .await?;
    }
    // nothing to return.
    Ok(StatusCode::NO_CONTENT)
}

// the answer to the question who is logged in.
#[derive(Serialize)]
pub struct Me {
    // the name of the analyst.
    username: String,
    // viewer or analyst.
    role: &'static str,
}

// tells who is logged in, the page uses it to decide what to show and whether the session still works.
pub async fn me(analyst: Analyst) -> Json<Me> {
    // the extractor already checked the session.
    Json(Me {
        username: analyst.username,
        role: analyst.role.as_str(),
    })
}