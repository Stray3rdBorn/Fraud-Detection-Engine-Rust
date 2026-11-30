// the password hashing function and the check that compares a password with a stored hash.
use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier},
};
// the hash that turns a session token into the value stored in the database.
use sha2::{Digest, Sha256};
// the database, needed to create analysts.
use store::Postgres;

// seconds a login lasts, 8 hours.
pub const SESSION_SECONDS: i64 = 28_800;
// shortest password accepted, a short password is easy to guess.
const MIN_PASSWORD: usize = 12;
// longest password accepted, hashing a huge password would waste time and memory.
pub const MAX_PASSWORD: usize = 128;

// what an analyst may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    // may read the cases.
    Viewer,
    // may read the cases and give verdicts.
    Analyst,
}

impl Role {
    // reads the word stored in the database, an unknown word gives nothing.
    pub fn parse(word: &str) -> Option<Self> {
        // the two known words.
        match word {
            "viewer" => Some(Role::Viewer),
            "analyst" => Some(Role::Analyst),
            _ => None,
        }
    }

    // the word stored in the database and sent in answers.
    pub fn as_str(self) -> &'static str {
        // one word per role.
        match self {
            Role::Viewer => "viewer",
            Role::Analyst => "analyst",
        }
    }
}

// a username is 3 to 32 characters of lower case letters, digits, dot, dash and underscore.
pub fn username_ok(name: &str) -> bool {
    // length first, then every character.
    (3..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_'))
}

// turns a password into a salted hash that is safe to store, the salt is random and part of the text.
pub fn hash_password(password: &str) -> Result<String, String> {
    // Argon2 with its default settings, the result is one text like $argon2id$v=19$m=...
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|error| error.to_string())
}

// true when the password matches the stored hash, a damaged hash never matches.
pub fn verify_password(password: &str, stored: &str) -> bool {
    // the check also parses the stored text.
    Argon2::default()
        .verify_password(password.as_bytes(), stored)
        .is_ok()
}

// makes a random session token, 32 bytes from the system's secure random source as 64 hex characters.
pub fn new_token() -> Result<String, String> {
    // fill 32 bytes with random data.
    let mut bytes = [0u8; 32];
    // the system source can fail in rare cases.
    getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
    // write each byte as two hex characters.
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

// the value stored for a token, a leaked table cannot be turned back into a working token.
pub fn hash_token(token: &str) -> Vec<u8> {
    // SHA-256 of the token text.
    Sha256::digest(token.as_bytes()).to_vec()
}

// creates an analyst from the command line: server add-analyst <username> <viewer or analyst>.
pub async fn add_analyst(args: &[String]) -> Result<(), String> {
    // exactly a username and a role.
    let [username, role] = args else {
        // show the usage.
        return Err("usage: server add-analyst <username> <viewer|analyst>".to_string());
    };
    // the username must be a simple name.
    if !username_ok(username) {
        // say what is allowed.
        return Err("username must be 3 to 32 characters: a to z, 0 to 9, dot, dash, underscore".to_string());
    }
    // the role must be a known word.
    let role = Role::parse(role).ok_or("role must be viewer or analyst")?;
    // the database address comes from the environment, like when the server runs.
    let url = crate::settings::env_var("DATABASE_URL").ok_or("DATABASE_URL must be set")?;
    // the password is typed without showing it on the screen.
    let password = rpassword::prompt_password("Password: ").map_err(|error| error.to_string())?;
    // length check.
    if !(MIN_PASSWORD..=MAX_PASSWORD).contains(&password.len()) {
        // say what is allowed.
        return Err(format!("password must have {MIN_PASSWORD} to {MAX_PASSWORD} characters"));
    }
    // typing it twice catches typing mistakes.
    let again = rpassword::prompt_password("Repeat the password: ").map_err(|error| error.to_string())?;
    // both must match.
    if again != password {
        // the passwords differ.
        return Err("the two passwords differ".to_string());
    }
    // hash it, only the hash is stored.
    let hash = hash_password(&password)?;
    // connect, which also creates the tables.
    let db = Postgres::connect(&url)
        .await
        .map_err(|error| format!("could not connect to Postgres: {error}"))?;
    // store the analyst, false means the name is taken.
    if !db
        .create_analyst(username, &hash, role.as_str())
        .await
        .map_err(|error| error.to_string())?
    {
        // the name exists.
        return Err("that username already exists".to_string());
    }
    // done.
    println!("analyst {username} created with role {}", role.as_str());
    Ok(())
}