# Security log

This is the list of security problems I thought about while building the engine, what I did about each one, and what is still open. I kept it step by step while building and cleaned it up into one file at the end.

**Scope.** This is a learning and portfolio project, not a product running real payments. So for every open item I say whether it is needed before real use or only nice to have.

**Status words.**

- **Covered**: done and tested where a test makes sense.
- **Open (needed before deploy)**: must be fixed before this faces the internet.
- **Open (optional)**: good to have, fine to skip for a learning build.
- **Note**: not a bug, just something to know.

## Before this goes anywhere near the internet

These are the open items that matter. Everything else open is optional.

1. **HTTPS.** The API and the analyst page speak plain HTTP. Put a TLS proxy in front of both, and the session cookie already switches to `Secure` in production.
2. **Rate limiting and login lockout.** There is a global limit on requests in flight (1024) and on password checks at once (4), but no per client limit and no lockout after many wrong passwords.
3. **A database user with fewer rights.** The engine connects to Postgres as the owner of the database. A runtime user that can only read and write its own tables is safer.
4. **Garnet that survives a restart.** Blocks live in Garnet, which keeps data in memory unless persistence is switched on. After a restart the blocklist would be empty. Either turn persistence on or rebuild blocks from the verdicts in Postgres at startup.
5. **Secrets from the host.** `.env` holds the API key and database password as plain text, which is fine on a laptop. A real deployment should use the host's secret store.
6. **Never run with `CLOCK_SKEW_SECONDS=off`.** That setting exists only so the generated 2023 test data can be replayed.

## Engine (`crates/engine`)

- Covered: the engine crate does no network or disk work, so rules cannot reach outside and can be tested directly.
- Covered: user ids are hashed to 64 bit numbers inside the engine, so raw ids are not kept in rule state.
- Covered: counters are bucketed and capped, so memory per user, device and IP stays bounded. Every rule weight has a maximum, so one signal cannot push the score without limit.
- Covered: a bad rule settings file (misspelled name, bad value) stops the server at startup instead of silently using defaults.
- Note: the amount rule needs 5 earlier payments, before that it adds a small fixed cold start weight so new users are not completely invisible.
- Covered: the new device rule ignores users who already know more than 2 devices (`new_device_max_known`, checked at startup, 0 is refused), because people who change devices all the time give no signal. The takeover rule shares the same check.
- Note: that cutoff can be gamed. An attacker who first adds 3 devices to an account turns the new device signal off for it. The other rules (amount, velocity, linked accounts, travel) still apply.
- Note: the amount rule starts at 5 spreads above the user's average (it was 3). That was chosen with the generator's honest users, which I also wrote, so it is partly tuned to my own data. It is one number in `config/engine.toml`.
- Open (optional): the engine does not weigh recent history differently from old history, so a patient attacker could slowly move a user's baseline ("baseline poisoning"). The design listed this, it was not built.

## Storage (`crates/store`)

- Covered: stored values start with a format version. Wrong versions, empty values and garbage are rejected, never read as an empty record.
- Covered: each request locks the user, device and IP it touches and writes once, so parallel requests cannot lose updates.
- Covered: a retried event id returns the stored decision (kept 10 minutes in Garnet) and counts nothing twice.
- Covered: SQL uses bound parameters only (sqlx), no query is built by joining strings.
- Covered: the Postgres writer uses a bounded queue (10,000). A slow database never blocks a decision, and dropped writes are counted and logged.
- Covered: tables are created under an advisory lock, so two servers starting together cannot clash.
- Covered: if Garnet is unreachable the API answers 503, so the payment system decides what to do and the engine never guesses.
- Open (optional): the in process locks only work for one engine process. Running several engines would need locks in the store.
- Open (optional): a retention policy for decisions and verdicts. Nothing is deleted today.

## API (`crates/server`)

- Covered: every route except `/health` needs the `x-api-key` header, compared in constant time, and the check runs before the body is read.
- Covered: bodies over 4096 bytes get 413, input is validated with fixed 422 messages, each request has a 2 second limit, and at most 1024 run at once.
- Covered: the API key and addresses come from environment variables or `.env`, never from code. Real environment variables win over `.env`. `.env` is in `.gitignore`, only `.env.example` is committed. The `.env` loader reads the start folder only, no parent folders.
- Covered: startup refuses a missing or short API key. A database address with a password is never printed to the log.
- Open (needed before deploy): rate limiting per client, see the list at the top.

## Analyst login and verdicts

- Covered: passwords are hashed with Argon2id, 12 to 128 characters allowed.
- Covered: a session token is 32 random bytes. Only its SHA-256 is stored, sessions last 8 hours, logout deletes the session.
- Covered: an unknown username is checked against a dummy hash, so response time does not reveal which usernames exist.
- Covered: at most 4 password checks run at once and the rest get 503, so logins cannot eat all the memory.
- Covered: roles `viewer` and `analyst` are checked on every request. Only an analyst can give a verdict, and the verdict stores who gave it. The case routes need the API key and the analyst token.
- Covered: analysts are created from the command line with a hidden password prompt. There is no sign up route.
- Covered: a verdict is applied in Garnet before the case closes in Postgres, so a failure leaves the case open and sending it again is safe.
- Covered: a fraud verdict never shortens a block that already exists. A false alarm only lowers the score by 30 and is ignored while any block is active. Both expire. An analyst cannot make the engine more lenient than a block.
- Covered: verdict notes are limited to 500 characters and unknown fields are rejected.
- Covered: a blocked case has a third button, Unblock. It needs the analyst role like the other verdicts, goes through the same locks, changes the records before the case closes, and stores who gave it and when. The database check only accepts the three known verdict words, and an older database gets the new check automatically at startup under the same advisory lock.
- Note: Unblock lifts the account, device and IP blocks together. If another account that shares the device or IP was confirmed as fraud, that block is lifted too, so the analyst should look before pressing it. The "linked to a blocked account" marker on the device and IP also stays for up to 7 days, which adds 30 points but never blocks alone.
- Open (optional): unblocking only one of the three records, and a page that lists active blocks.
- Open (needed before deploy): login lockout, see the list at the top.

## Analyst page (`web`)

- Covered: the engine key stays in server only environment variables (`web/.env.local`, no `NEXT_PUBLIC_` prefix) and the build fails if a browser file imports the engine module.
- Covered: the session token sits in an `httpOnly`, `SameSite=Strict` cookie, `Secure` in production. JavaScript in the browser cannot read it.
- Covered: forged requests from another site are refused (Server Action origin check plus `SameSite=Strict`). A browser test replays a real request with a foreign origin to prove it.
- Covered: cross site scripting. React escapes everything, there is no raw HTML, and messages shown to the analyst come from fixed lists. The browser test pushes script payloads through transaction fields and checks nothing runs.
- Covered: response headers `X-Frame-Options: DENY`, `nosniff`, `no-referrer`, and a CSP with `frame-ancestors`, `base-uri` and `form-action`. The framework header is hidden.
- Open (optional): a CSP that also restricts scripts needs per request nonces in Next.js. Not done.
- Open (needed before deploy): HTTPS.

## Test data and tools (`crates/tools`)

- Covered: everything the generator makes is fake. No real personal data enters the project.
- Covered: the generator uses a fixed seed, so any result can be recreated. Its random numbers come from a small own function because the output is test data, never secrets or tokens.
- Covered: the dataset converters treat the downloaded CSV files as untrusted. Each row is checked with the same limits as the server (ids 1 to 128 characters, no control characters, amount 0 to 1,000,000,000, valid IP and date). Refused rows are counted by reason, never passed on. Dates go through a strict own parser. The CSV is read with the `csv` crate.
- Covered: raw datasets stay in the git ignored `data/` folder. Only the converters are in the repo.
- Covered: the replay never reads a label while deciding. Labels are only used to score afterwards, so the answer key cannot leak into the engine.
- Covered: a replay uses fresh state and writes nothing to Garnet or Postgres.
- Covered: a malformed line stops the replay with its line number instead of being skipped.
- Covered: the report prints, for each rule, how many flagged payments it took part in and how many of those were attacks. A test fails if any rule points at honest payments more often than at attacks on the generator file, so a later change cannot quietly make a rule noisy.
- Covered: the report compares the engine with two single threshold rules (amount above a limit, payments per hour above a limit) set to flag the same share of honest payments, so the claim that nine rules beat one dumb rule is measured.
- Covered: the load client reads the API key from the `API_KEY` environment variable only. It refuses any address that is not `127.0.0.1` or `localhost` unless `--allow-remote` is given, and it has no TLS code, so the key cannot be sent to a remote host by accident. The first request is sent alone so a wrong key stops the run with a clear message.
- Note: the load test writes millions of keys. Run it against a throwaway Garnet with the database off (`DATABASE_URL=off`).
- Note: replay passes in the load test reuse the same IP addresses with new users, which makes shared IP counters bigger than normal. That is a heavier than normal load on purpose.
- Open (optional): the converters read the whole file into memory. Fine for 16 MB, a much bigger file would need streaming.

## Datasets and licenses

- Covered: dataset 1 is listed as Apache 2.0 on its page. The README names it and no data is redistributed.
- Open (needed before the repo is public): I could not read a license on the page of dataset 2. Check it on the Kaggle page and write it in the README before publishing. No raw data is in the repo either way.

## Dev setup, Docker and CI

- Covered: `docker-compose.yml` needs passwords from the shell (it stops with a message when they are missing) and binds ports to `127.0.0.1` only.
- Covered: the `Dockerfile` builds in one stage and runs in a small image as a user without a password or shell, never as root. `.dockerignore` keeps `.env`, `data` and `target` out of the image.
- Covered: the CI workflow only has read access to the repository and uses no secrets. The web build uses a dummy key.
- Note: the browser test (`web/tests/e2e.js`) refuses to run when the database has open cases and has no credentials inside. It writes test cases and test blocks, so only run it against a throwaway database and Garnet.
- Note: the dev Garnet and Postgres run on localhost with passwords. That is fine for a laptop.

## Dependency checks

- `npm audit --omit=dev` in `web`: 0 known vulnerabilities (checked 2026-12-01).
- `cargo audit`: 0 known vulnerabilities (checked 2026-12-01, 206 crates). The first run showed 10 warnings, all from one old library (`heapless` 0.7 and `atomic-polyfill`) that the storage format crate `postcard` pulled in through a default option the project never used. Switching that option off removed the library from the build, and the audit is now clean. Run `cargo audit` again before any release, new advisories appear over time.
- Open (optional): add `cargo audit` and `npm audit` to the CI workflow so this check repeats by itself.

## What the original design listed that is not done

Checked against section 12 of `design.md`.

| Planned                                                                        | Status                                                      |
| ------------------------------------------------------------------------------ | ----------------------------------------------------------- |
| API key on every request                                                       | Done                                                        |
| Login and roles on verdicts                                                    | Done                                                        |
| Size limits, validation                                                        | Done                                                        |
| Rate limiting                                                                  | Not done, open                                              |
| Escape fields, forgery protection on the page                                  | Done                                                        |
| Authentication on Garnet and Postgres, localhost only, least privilege DB user | Passwords and localhost done, least privilege user not done |
| Log every decision and verdict                                                 | Done in Postgres when the database is on                    |
| Hashed ids, expiring links                                                     | Done                                                        |
| Allowlist never overrides blocklist                                            | Done                                                        |
| Baseline poisoning protection                                                  | Not done                                                    |
| Model file checked at startup                                                  | Not applicable yet, the ML scorer is not built              |
| `cargo audit`, secrets in environment variables                                | Done, audit is clean, running it in CI is still open        |
| HTTPS on the analyst page                                                      | Not done, open                                              |
| Respect dataset licenses                                                       | Dataset 1 done, dataset 2 to check                          |
